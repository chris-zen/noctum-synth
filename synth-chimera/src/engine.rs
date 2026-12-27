//! The instrument: notes and parameters in, audio out.

use core::fmt;

use synth_core::{
    ControlMessage, KeyMode,
    arp::{ArpEngine, ArpEvent, ArpParams},
    control::ModulationRoute,
    dsp::{SOFT_LIMIT_CEILING, parameter_smoother::ParameterSmoother},
    midi::clock::{MidiClockFollower, MidiClockMode, MidiRealtimeEvent},
    pressed_keys::PressedKeys,
    tempo::ClockDivision,
    voice::{KeyGlide, NotePlayer, PlayerSettings, UnisonSettings, UnisonVoicing, VoicePool},
};
use synth_placement::audio_rate;

use crate::{
    effects::{self, Effects},
    global_param::GlobalParam,
    macros::{
        DELAY_SECONDS, delay_feedback, delay_time_seconds, delay_tone_hz, reverb_decay_seconds,
        reverb_tone_hz,
    },
    midi::ALL_SOUND_OFF,
    param::{MOD_SLOT_PARAMS, ParamId},
    patch::{DelayPatch, ModDestination, ModSlot, ModSource, Patch, PlayPatch, ReverbPatch},
    voice::{Voice, VoiceBlock},
};

/// Samples between updates of the macros, which are smoothed in between.
pub const CONTROL_PERIOD: usize = 32;
/// The lowest sample rate [`SynthEngine::new`] takes, in hertz.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;

/// Voices that play a note: the instrument is mono.
const VOICES: usize = 1;
/// Blocks in the pool. The lanes beyond [`VOICES`] never play.
const PACKS: usize = 1;
/// How far the pitch wheel bends, either way.
const BEND_SEMITONES: f32 = 2.0;
const VOLUME_SMOOTHING_SECONDS: f32 = 0.005;
/// Brings the loudest voice just below full scale.
const OUTPUT_GAIN: f32 = 0.96 / SOFT_LIMIT_CEILING;
/// What voice and effects together stay under, so that the output does too.
const EFFECTS_CEILING: f32 = 0.999 / OUTPUT_GAIN;

/// Samples of delay memory that [`SynthEngine::new`] needs at `sample_rate`:
/// 514 kB of `f32` at 48 kHz, of which the voice's 53 kB come first and the
/// delay and the reverb after it.
pub const fn delay_memory_len(sample_rate: f32) -> usize {
    VOICES * Voice::memory_len(sample_rate) + effects::memory_len(sample_rate)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineInitError {
    /// Not a finite number of at least [`MIN_SAMPLE_RATE`].
    InvalidSampleRate(f32),
    /// Less than [`delay_memory_len`].
    ShortDelayMemory { needed: usize, given: usize },
}

impl fmt::Display for EngineInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate(rate) => write!(f, "invalid sample rate {rate} Hz"),
            Self::ShortDelayMemory { needed, given } => {
                write!(f, "delay memory of {given} samples, {needed} needed")
            }
        }
    }
}

impl core::error::Error for EngineInitError {}

/// The mono synth, on delay memory that the host provides.
///
/// Nothing in it allocates. Control and rendering take `&mut self`, so they run
/// on one thread: a host sends its messages through a queue of its own and
/// applies them on the audio thread between calls of
/// [`Self::process_interleaved`].
pub struct SynthEngine<Memory> {
    memory: Memory,
    memory_per_voice: usize,
    pool: VoicePool<VoiceBlock, PACKS>,
    player: NotePlayer<PACKS, 0>,
    patch: Patch,
    volume: ParameterSmoother,
    effects: Effects,
    /// The keys that are down while the arpeggiator has them. At other times
    /// the player keeps them.
    arp_keys: PressedKeys,
    pedal: bool,
    arp: ArpEngine,
    /// The arpeggiator's settings, as last given to it.
    arp_params: ArpParams,
    arp_divide: ClockDivision,
    /// The note that the arpeggiator plays.
    arp_note: Option<u8>,
    /// Samples until the arpeggiator plays what falls due in the control period
    /// after them.
    until_arp: usize,
    clock: MidiClockFollower,
    /// Beats per minute in use: the patch's, or MIDI clock's.
    tempo_bpm: f32,
    /// What the effects were last set from: their settings and the tempo.
    effects_from: Option<(DelayPatch, ReverbPatch, f32)>,
}

impl<Memory: AsMut<[f32]>> SynthEngine<Memory> {
    /// An engine with the default patch. `memory` may hold anything, and more
    /// than [`delay_memory_len`] samples of it are not used.
    pub fn new(sample_rate: f32, mut memory: Memory) -> Result<Self, EngineInitError> {
        if !(sample_rate.is_finite() && sample_rate >= MIN_SAMPLE_RATE) {
            return Err(EngineInitError::InvalidSampleRate(sample_rate));
        }
        let (needed, given) = (delay_memory_len(sample_rate), memory.as_mut().len());
        if given < needed {
            return Err(EngineInitError::ShortDelayMemory { needed, given });
        }
        let mut pool = VoicePool::new(sample_rate);
        pool.set_control_divisor(CONTROL_PERIOD as u32);
        let mut player = NotePlayer::new();
        player.settings = PlayerSettings {
            key_mode: KeyMode::LastRetrigger,
            unison: UnisonSettings {
                enabled: true,
                voicing: UnisonVoicing::Stack(VOICES),
                detune_cents: 0.0,
            },
            ..PlayerSettings::default()
        };
        let patch = Patch::default();
        let mut arp = ArpEngine::new(sample_rate);
        arp.set_clock_division(patch.clock.divide);
        arp.set_tempo_bpm(patch.clock.bpm);
        let mut engine = Self {
            memory,
            memory_per_voice: Voice::memory_len(sample_rate),
            pool,
            player,
            patch,
            volume: ParameterSmoother::new(1.0, sample_rate, VOLUME_SMOOTHING_SECONDS),
            effects: Effects::new(sample_rate),
            arp_keys: PressedKeys::default(),
            pedal: false,
            arp,
            arp_params: ArpParams::default(),
            arp_divide: patch.clock.divide,
            arp_note: None,
            until_arp: 0,
            clock: MidiClockFollower::new(sample_rate),
            tempo_bpm: patch.clock.bpm,
            effects_from: None,
        };
        engine.send_effects();
        Ok(engine)
    }

    /// Applies a message at once. Numbers the instrument does not have, NaN
    /// values, and messages for parts it does not have (patterns) are ignored.
    /// There is one layer, so any target means it.
    pub fn handle_control(&mut self, message: impl Into<ControlMessage>) {
        let message = message.into();
        if message.carries_nan() {
            return;
        }
        match message {
            ControlMessage::SetParam { param, value, .. } => {
                if let Some(id) = ParamId::from_index(param) {
                    self.set_param(id, value);
                }
            }
            ControlMessage::SetGlobalParam { param, value } => {
                match GlobalParam::from_index(param, value) {
                    Some(GlobalParam::MasterVolume(volume)) => self.volume.set_target(volume),
                    Some(GlobalParam::MidiClockMode(mode)) => self.set_midi_clock_mode(mode),
                    None => {}
                }
            }
            ControlMessage::NoteOn { note, velocity } => self.note_on(note, velocity),
            ControlMessage::NoteOff { note } => self.note_off(note),
            ControlMessage::AllNotesOff => self.all_notes_off(),
            ControlMessage::ControlChange {
                controller: ALL_SOUND_OFF,
                ..
            } => self.all_sound_off(),
            ControlMessage::SustainPedal { pressed } => self.sustain_pedal(pressed),
            ControlMessage::MidiRealtime(event) => self.midi_realtime(event),
            ControlMessage::PitchBend { value } => self.pitch_bend(value),
            ControlMessage::ModWheel { value } => self.mod_wheel(value),
            ControlMessage::Pressure { value } => self.pressure(value),
            ControlMessage::SetModulation { slot, route, .. } => self.set_route(slot, route),
            ControlMessage::SetModulationSource { slot, source, .. } => {
                if usize::from(source.0) < ModSource::ALL.len() {
                    self.set_slot_param(slot, 0, f32::from(source.0));
                }
            }
            ControlMessage::SetModulationDestination {
                slot, destination, ..
            } => {
                if usize::from(destination.0) < ModDestination::ALL.len() {
                    self.set_slot_param(slot, 1, f32::from(destination.0));
                }
            }
            ControlMessage::SetModulationAmount { slot, amount, .. } => {
                self.set_slot_param(slot, 2, amount);
            }
            ControlMessage::SetUnisonChord { .. }
            | ControlMessage::SetEditLayer(_)
            | ControlMessage::ControlChange { .. }
            | ControlMessage::EditPattern { .. }
            | ControlMessage::RunSequencer { .. }
            | ControlMessage::RecordPattern { .. } => {}
        }
    }

    /// Presses a key. With the arpeggiator on, the key joins what it plays.
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if self.arp_params.enabled {
            // With Relatch, the first key of a chord takes the place of the
            // notes that Hold or the pedal keeps.
            if self.patch.arp.relatch && self.arp_keys.is_empty() {
                self.arp.relatch_note_on(note, velocity);
            } else {
                self.arp.note_on(note, velocity);
            }
            self.arp_keys.press(note, velocity);
        } else {
            self.player.note_on(&mut self.pool, note, velocity);
        }
    }

    pub fn note_off(&mut self, note: u8) {
        if self.arp_params.enabled {
            self.arp_keys.release(note);
            self.arp.note_off(note);
            // Of a key that went down and up between two buffers, the first step.
            // Many such keys would have the next one play them all at once.
            self.arp.drop_missed_steps();
        } else {
            self.player.note_off(&mut self.pool, note);
        }
    }

    /// Releases every key, and what the pedal and the arpeggiator hold. Notes,
    /// echoes and reverberation die away as they do.
    pub fn all_notes_off(&mut self) {
        self.arp_keys.clear();
        self.arp.all_notes_off();
        self.arp_note = None;
        self.player.all_notes_off(&mut self.pool);
    }

    /// Does what [`Self::all_notes_off`] does and cuts off at once all that
    /// still sounds: the voice, the echoes and the reverb. For a panic, as it
    /// clicks.
    pub fn all_sound_off(&mut self) {
        self.all_notes_off();
        for block in self.pool.blocks_mut() {
            block.cut();
        }
        self.effects.clear();
    }

    /// Presses or lifts the sustain pedal. With the arpeggiator on, it holds
    /// what that plays, as its Hold does.
    pub fn sustain_pedal(&mut self, pressed: bool) {
        self.pedal = pressed;
        if self.arp_params.enabled {
            self.send_arp();
        } else {
            self.player.set_sustain_pedal(&mut self.pool, pressed);
        }
    }

    /// Selects where the tempo comes from. Only the slave modes follow MIDI
    /// clock; MIDI Start and Stop do nothing here.
    pub fn set_midi_clock_mode(&mut self, mode: MidiClockMode) {
        if self.clock.set_mode(mode) {
            self.arp.set_external_clock(mode.receives_clock());
            self.send_tempo();
        }
    }

    /// Where the tempo comes from.
    pub const fn midi_clock_mode(&self) -> MidiClockMode {
        self.clock.mode()
    }

    /// The voices that are playing a note.
    pub fn active_voice_count(&self) -> usize {
        self.player.active_voice_count(&self.pool)
    }

    /// Takes a MIDI clock message.
    pub fn midi_realtime(&mut self, event: MidiRealtimeEvent) {
        if matches!(event, MidiRealtimeEvent::TimingClock { .. })
            && self.clock.mode().receives_clock()
        {
            self.arp.midi_clock_tick();
            self.arp.drop_missed_steps();
        }
        if self.clock.handle(event).is_some() {
            self.send_tempo();
        }
    }

    /// Beats per minute that the arpeggiator, a synced LFO and a synced delay run
    /// at.
    pub fn tempo_bpm(&self) -> f32 {
        self.tempo_bpm
    }

    /// Bends the pitch by up to two semitones, from -1 to 1.
    pub fn pitch_bend(&mut self, amount: f32) {
        let semitones = BEND_SEMITONES * amount.clamp(-1.0, 1.0);
        for block in self.pool.blocks_mut() {
            block.set_pitch_bend(semitones);
        }
    }

    /// Moves the modulation wheel, from 0 to 1.
    pub fn mod_wheel(&mut self, amount: f32) {
        let amount = amount.clamp(0.0, 1.0);
        for block in self.pool.blocks_mut() {
            block.set_mod_wheel(amount);
        }
    }

    /// Presses the keys harder, from 0 to 1. The instrument is mono, so the
    /// pressure of any key is that of the note.
    pub fn pressure(&mut self, amount: f32) {
        let amount = amount.clamp(0.0, 1.0);
        for block in self.pool.blocks_mut() {
            block.set_pressure(amount);
        }
    }

    /// Replaces a route of the matrix; a disabled one has no source.
    fn set_route(&mut self, slot: u8, route: ModulationRoute) {
        let source = ModSource::ALL.get(usize::from(route.source.0));
        let destination = ModDestination::ALL.get(usize::from(route.destination.0));
        let (Some(&source), Some(&destination)) = (source, destination) else {
            return;
        };
        let slot = usize::from(slot);
        if let Some(found) = self.patch.modulation.get_mut(slot) {
            *found = ModSlot {
                source: if route.enabled {
                    source
                } else {
                    ModSource::Off
                },
                destination,
                amount: route.amount.clamp(-1.0, 1.0),
            };
            self.send_voice();
        }
    }

    /// Sets the source, destination or amount of a route, if there is one.
    fn set_slot_param(&mut self, slot: u8, field: usize, value: f32) {
        if let Some(params) = MOD_SLOT_PARAMS.get(usize::from(slot)) {
            self.set_param(params[field], value);
        }
    }

    /// Sets one parameter; a note that sounds glides to it.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        self.patch.set_param(id, value);
        self.send_voice();
        // The voice's knobs, which move most, leave the rest alone.
        let after_the_voice = ParamId::ArpEnabled as u16..=ParamId::ReverbTone as u16;
        if after_the_voice.contains(&(id as u16)) {
            self.send_arp();
            self.send_tempo();
        }
    }

    /// Changes the whole sound; a note that sounds fades to it.
    pub fn apply_patch(&mut self, patch: &Patch) {
        self.patch = patch.validated();
        self.send_patch();
    }

    /// The sound as edited so far.
    pub const fn patch(&self) -> &Patch {
        &self.patch
    }

    /// Whether a note, an echo or the reverb still sounds. If not, the output
    /// is exactly silent.
    pub fn is_sounding(&self) -> bool {
        self.player.active_voice_count(&self.pool) > 0 || self.effects.is_ringing()
    }

    /// Fills `buffer` with frames of `channels` samples, within ±1. The samples
    /// of a frame are equal, except with the reverb on, which is stereo: then
    /// the first two are left and right, and any others, a single one too, take
    /// their mean. Samples after the last whole frame are set to silence.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        if channels == 0 {
            buffer.fill(0.0);
            return;
        }
        self.clock.advance(buffer.len() / channels);
        let whole_frames = buffer.len() / channels * channels;
        let (mut frames, remainder) = buffer.split_at_mut(whole_frames);
        remainder.fill(0.0);
        while self.arp_params.enabled && !frames.is_empty() {
            if self.until_arp == 0 {
                self.until_arp = CONTROL_PERIOD;
                self.advance_arp();
            }
            let samples = self.until_arp.min(frames.len() / channels);
            let (due, rest) = frames.split_at_mut(samples * channels);
            self.until_arp -= samples;
            self.render(due, channels);
            frames = rest;
        }
        self.render(frames, channels);
    }

    /// Plays the notes that start and end within a control period, all at its start:
    /// less than a millisecond early. Within one, each would have the voice compute
    /// all its coefficients again, which takes a block on the Daisy over its limit
    /// while engines change.
    #[audio_rate]
    fn advance_arp(&mut self) {
        for _ in 0..CONTROL_PERIOD {
            if let Some(event) = self.arp.advance(1) {
                self.play_arp(event);
            }
        }
    }

    /// Fills whole frames, for which no note starts or ends.
    fn render(&mut self, buffer: &mut [f32], channels: usize) {
        for frames in buffer.chunks_mut(CONTROL_PERIOD * channels) {
            let frames = frames.chunks_exact_mut(channels);
            let (voice_memory, effect_memory) = self
                .memory
                .as_mut()
                .split_at_mut(VOICES * self.memory_per_voice);
            let [block] = self.pool.blocks_mut();
            let mut sides = [[0.0; CONTROL_PERIOD]; 2];
            let [left, right] = &mut sides;
            let (left, right) = (&mut left[..frames.len()], &mut right[..frames.len()]);
            block.render(left, voice_memory, self.memory_per_voice);
            self.effects
                .process(left, right, effect_memory, EFFECTS_CEILING);
            for (frame, (left, right)) in frames.zip(left.iter().zip(right)) {
                let gain = OUTPUT_GAIN * self.volume.render_audio();
                write_stereo(frame, gain * left, gain * *right);
            }
        }
    }

    fn play_arp(&mut self, event: ArpEvent) {
        match event {
            ArpEvent::Step(note) => {
                if let Some(last) = self.arp_note.replace(note) {
                    self.player.note_off(&mut self.pool, last);
                }
                let velocity = self.arp.current_velocity();
                self.player.note_on(&mut self.pool, note, velocity);
            }
            ArpEvent::Release(_) => {
                if let Some(last) = self.arp_note.take() {
                    self.player.note_off(&mut self.pool, last);
                }
            }
        }
    }

    fn send_patch(&mut self) {
        self.send_voice();
        self.send_arp();
        self.send_tempo();
    }

    /// Gives the voice and the player of notes the patch's settings.
    fn send_voice(&mut self) {
        let PlayPatch { glide, legato, .. } = self.patch.play;
        let settings = &mut self.player.settings;
        (settings.key_mode, settings.glide) = match (legato, glide > 0.0) {
            (false, false) => (KeyMode::LastRetrigger, KeyGlide::Off),
            (false, true) => (KeyMode::LastRetrigger, KeyGlide::Always),
            (true, false) => (KeyMode::Last, KeyGlide::Off),
            (true, true) => (KeyMode::Last, KeyGlide::Legato),
        };
        for block in self.pool.blocks_mut() {
            block.set_patch(&self.patch);
        }
    }

    /// Gives the arpeggiator the patch's settings and the pedal, if they have
    /// changed. The pedal reaches it as Hold, so that either of the two keeps
    /// the notes whatever the other does; Relatch is [`Self::note_on`]'s.
    fn send_arp(&mut self) {
        if self.arp_divide != self.patch.clock.divide {
            self.arp_divide = self.patch.clock.divide;
            self.arp.set_clock_division(self.arp_divide);
        }
        let patch = self.patch.arp;
        let params = ArpParams {
            enabled: patch.enabled,
            mode: patch.mode,
            range: patch.range,
            repeats: patch.repeats,
            hold: patch.hold || self.pedal,
            ..ArpParams::default()
        };
        if params == self.arp_params {
            return;
        }
        let was_on = self.arp_params.enabled;
        self.arp_params = params;
        match (was_on, self.arp_params.enabled) {
            (false, true) => {
                // It takes over the keys that are down.
                self.arp_keys.clear();
                for (note, velocity) in self.player.keys_down() {
                    self.arp_keys.press(note, velocity);
                }
                self.player.set_sustain_pedal(&mut self.pool, false);
                self.player.all_notes_off(&mut self.pool);
                self.arp.set_params(&self.arp_params);
                for (note, velocity) in self.arp_keys.iter() {
                    self.arp.note_on(note, velocity);
                }
            }
            (true, false) => {
                // It gives them back.
                self.arp.set_params(&self.arp_params);
                if let Some(last) = self.arp_note.take() {
                    self.player.note_off(&mut self.pool, last);
                }
                for (note, velocity) in self.arp_keys.iter() {
                    self.player.note_on(&mut self.pool, note, velocity);
                }
                self.arp_keys.clear();
                self.player.set_sustain_pedal(&mut self.pool, self.pedal);
            }
            _ => {
                self.arp.set_params(&self.arp_params);
                // As in `note_off`: this may have let the last notes go.
                self.arp.drop_missed_steps();
            }
        }
    }

    /// Takes the tempo from MIDI clock or the patch, and gives it to what runs
    /// at it.
    fn send_tempo(&mut self) {
        let tempo = self
            .clock
            .learned_bpm()
            .filter(|_| self.clock.mode().receives_clock())
            .unwrap_or(self.patch.clock.bpm);
        if tempo != self.tempo_bpm {
            self.tempo_bpm = tempo;
            self.arp.set_tempo_bpm(tempo);
            for block in self.pool.blocks_mut() {
                block.set_tempo(tempo);
            }
        }
        self.send_effects();
    }

    /// Works out the effects' settings, if what they follow from has changed:
    /// every knob of the patch comes this way.
    fn send_effects(&mut self) {
        let (delay, reverb) = (self.patch.delay, self.patch.reverb);
        let from = Some((delay, reverb, self.tempo_bpm));
        if from == self.effects_from {
            return;
        }
        self.effects_from = from;
        let seconds = match delay.sync.beats() {
            None => delay_time_seconds(delay.time),
            Some(beats) => {
                let mut seconds = beats * 60.0 / self.tempo_bpm;
                // Halving keeps it straight, dotted or triplet, and on the beat.
                while seconds > DELAY_SECONDS.1 {
                    seconds *= 0.5;
                }
                seconds
            }
        };
        self.effects.set_delay(
            delay.mix,
            seconds,
            delay_feedback(delay.feedback),
            delay_tone_hz(delay.tone),
        );
        self.effects.set_reverb(
            reverb.mix,
            reverb_decay_seconds(reverb.decay),
            reverb_tone_hz(reverb.tone),
        );
    }
}

/// Writes left and right to a frame of any number of channels.
#[inline]
fn write_stereo(frame: &mut [f32], left: f32, right: f32) {
    match frame {
        [first, second, rest @ ..] => {
            *first = left;
            *second = right;
            rest.fill(0.5 * (left + right));
        }
        rest => rest.fill(0.5 * (left + right)),
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::patch::{ExciterEngine, ResonatorEngine};

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;

    /// On the Daisy a block has time for one set of coefficients while engines
    /// change, not for another one at each step that starts or ends in it.
    #[test]
    fn arpeggiator_steps_cost_no_coefficients_of_their_own() {
        let mut patches = [Patch::default(); 2];
        for patch in &mut patches {
            patch.arp.enabled = true;
            // The steps drift through the blocks.
            patch.clock.bpm = 247.0;
            patch.clock.divide = ClockDivision::ALL[ClockDivision::ALL.len() - 1];
        }
        patches[1].exciter.engine = ExciterEngine::Additive;
        patches[1].resonator.engine = ResonatorEngine::Modal;

        let memory: Vec<f32> = vec![0.0; delay_memory_len(SAMPLE_RATE)];
        let mut engine = SynthEngine::new(SAMPLE_RATE, memory).unwrap();
        engine.apply_patch(&patches[0]);
        for key in [40, 47, 52] {
            engine.note_on(key, 1.0);
        }
        let mut buffer = [0.0; CONTROL_PERIOD];
        let mut notes = Vec::new();
        for block in 0..3_000 {
            let is_change = block % 60 == 0;
            if is_change {
                engine.apply_patch(&patches[block / 60 % 2]);
            }
            let before = applies(&mut engine);
            engine.process_interleaved(&mut buffer, 1);
            // A note that starts as the engines change settles the old ones first.
            let most = if is_change { 2 } else { 1 };
            let count = applies(&mut engine) - before;
            assert!(count <= most, "{count} times in block {block}");
            notes.extend(engine.arp_note);
            notes.dedup();
        }
        assert!(notes.len() > 100, "{} notes", notes.len());
    }

    fn applies(engine: &mut SynthEngine<Vec<f32>>) -> u32 {
        engine.pool.blocks_mut()[0].applies()
    }
}
