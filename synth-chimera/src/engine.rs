//! The instrument: notes and parameters in, audio out.

mod pattern;
mod voices;

use core::{borrow::BorrowMut, fmt};

use synth_core::{
    ControlMessage, KeyMode, VOICE_COUNT, VOICE_PACKS, VOICES_PER_BLOCK,
    arp::{ArpEngine, ArpEvent, ArpParams},
    control::{ModulationRoute, TransportCommand},
    dsp::{SOFT_LIMIT_CEILING, parameter_smoother::ParameterSmoother},
    handover::Handover,
    jobs::{JobRunner, PhasedEngine, SerialJobs},
    midi::clock::{MidiClockFollower, MidiClockMode, MidiRealtimeEvent},
    pressed_keys::PressedKeys,
    sequencer::{KeyEvent, MAX_ROWS, PatternBank, PatternPlayer},
    tempo::ClockDivision,
    voice::{
        KeyGlide, KeyStack, NotePlayer, PlayerSettings, PoolBlock, UnisonSettings, UnisonVoicing,
        VoiceLanes, VoicePool, block_layout::voice_index, voice_pan_position,
    },
};
use synth_placement::audio_rate;

use crate::{
    effects::{self, Effects, limit},
    engine::pattern::{PatternRoutes, RECORDED_KEYS},
    global_param::GlobalParam,
    macros::{
        DELAY_SECONDS, delay_feedback, delay_time_seconds, delay_tone_hz, glide_seconds,
        reverb_decay_seconds, reverb_tone_hz, unison_width_cents,
    },
    midi::ALL_SOUND_OFF,
    param::{MOD_SLOT_PARAMS, ParamId},
    patch::{
        DelayPatch, ModDestination, ModSlot, ModSource, Patch, PlayMode, PlayPatch, ReverbPatch,
    },
    voice::{Voice, VoiceBlock},
};

/// Samples between updates of the macros, which are smoothed in between.
pub const CONTROL_PERIOD: usize = 32;
/// The lowest sample rate [`SynthEngine::new`] takes, in hertz.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;

/// Voices of the build: one on the Daisy, which is mono.
pub const VOICES: usize = VOICE_COUNT;
const PACKS: usize = VOICE_PACKS;
/// Level of the voices in Poly, so that a chord has room: 6 dB down.
const POLY_GAIN: f32 = 0.5;
/// Samples the voices render before the threads that render them meet again.
/// A multiple of [`CONTROL_PERIOD`], which the output does not depend on.
const SEGMENT: usize = if VOICES > 1 {
    8 * CONTROL_PERIOD
} else {
    CONTROL_PERIOD
};
/// How far the pitch wheel bends, either way.
const BEND_SEMITONES: f32 = 2.0;
const VOLUME_SMOOTHING_SECONDS: f32 = 0.005;
/// Brings the loudest voice just below full scale.
const OUTPUT_GAIN: f32 = 0.96 / SOFT_LIMIT_CEILING;
/// What voice and effects together stay under, so that the output does too.
const EFFECTS_CEILING: f32 = 0.999 / OUTPUT_GAIN;

/// Samples of delay memory that [`SynthEngine::new`] needs at `sample_rate`:
/// at 48 kHz, 53 kB of `f32` for each of the [`VOICES`] first and 461 kB for
/// the delay and the reverb after them.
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

/// The synth, on delay memory that the host provides.
///
/// Nothing in it allocates. Control and rendering take `&mut self`, so they run
/// on one thread: a host sends its messages through a queue of its own and
/// applies them on the audio thread between calls of
/// [`Self::process_interleaved`].
///
/// `Patterns` is how the host hands over the patterns of the sequencer, which are large:
/// a reference to memory of its own, or a `Box`. [`Self::with_patterns`] makes an engine
/// for another type than the default one.
pub struct SynthEngine<Memory, Patterns = &'static mut PatternBank> {
    memory: Memory,
    memory_per_voice: usize,
    pool: VoicePool<VoiceBlock, PACKS>,
    player: NotePlayer<PACKS, MAX_ROWS>,
    patch: Patch,
    /// The unison of Poly, as last given to the player.
    stack: KeyStack,
    volume: ParameterSmoother,
    /// Level of the sum of the voices, for Poly and unison.
    voice_gain: ParameterSmoother,
    effects: Effects,
    /// The keys that are down while the arpeggiator has them. At other times
    /// the player keeps them.
    arp_keys: PressedKeys,
    pedal: bool,
    arp: ArpEngine,
    /// The arpeggiator's settings, as last given to it.
    arp_params: ArpParams,
    arp_divide: ClockDivision,
    /// The arpeggiator is on and no pattern that runs free makes it wait.
    arp_has_keys: bool,
    /// The note that the arpeggiator plays.
    arp_note: Option<u8>,
    pattern: PatternPlayer,
    patterns: Handover<Patterns>,
    /// What the pattern that plays moves.
    routes: PatternRoutes,
    /// Keys that only transpose the pattern, one bit each.
    silent_keys: u128,
    recorded_keys: heapless::Deque<KeyEvent, RECORDED_KEYS>,
    /// Those of them whose release is still to come.
    recorded_down: u128,
    /// Samples until the arpeggiator and the pattern play what falls due in the control
    /// period after them.
    until_period: usize,
    clock: MidiClockFollower,
    /// Beats per minute in use: the patch's, or MIDI clock's.
    tempo_bpm: f32,
    /// What the effects were last set from: their settings and the tempo.
    effects_from: Option<(DelayPatch, ReverbPatch, f32)>,
}

impl<Memory: AsMut<[f32]>> SynthEngine<Memory> {
    /// An engine with the default patch and no patterns. `memory` may hold anything, and
    /// more than [`delay_memory_len`] samples of it are not used.
    pub fn new(sample_rate: f32, memory: Memory) -> Result<Self, EngineInitError> {
        Self::with_patterns(sample_rate, memory)
    }
}

impl<Memory, Patterns> SynthEngine<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    /// As [`SynthEngine::new`], for any type of patterns.
    pub fn with_patterns(sample_rate: f32, mut memory: Memory) -> Result<Self, EngineInitError> {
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
                voicing: UnisonVoicing::Stack(1),
                detune_cents: 0.0,
            },
            ..PlayerSettings::default()
        };
        let patch = Patch::default();
        let mut arp = ArpEngine::new(sample_rate);
        arp.set_clock_division(patch.clock.divide);
        arp.set_tempo_bpm(patch.clock.bpm);
        let mut pattern = PatternPlayer::new(sample_rate, glide_seconds);
        pattern.set_tempo_bpm(patch.clock.bpm);
        let mut engine = Self {
            memory,
            memory_per_voice: Voice::memory_len(sample_rate),
            pool,
            player,
            patch,
            stack: KeyStack::default(),
            volume: ParameterSmoother::new(1.0, sample_rate, VOLUME_SMOOTHING_SECONDS),
            voice_gain: ParameterSmoother::new(1.0, sample_rate, VOLUME_SMOOTHING_SECONDS),
            effects: Effects::new(sample_rate),
            arp_keys: PressedKeys::default(),
            pedal: false,
            arp,
            arp_params: ArpParams::default(),
            arp_divide: patch.clock.divide,
            arp_has_keys: false,
            arp_note: None,
            pattern,
            patterns: Handover::default(),
            routes: PatternRoutes::new(),
            silent_keys: 0,
            recorded_keys: heapless::Deque::new(),
            recorded_down: 0,
            until_period: 0,
            clock: MidiClockFollower::new(sample_rate),
            tempo_bpm: patch.clock.bpm,
            effects_from: None,
        };
        engine.send_effects();
        Ok(engine)
    }

    /// Applies a message at once. Numbers the instrument does not have, NaN
    /// values, and messages for parts it does not have are ignored.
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
            | ControlMessage::ControlChange { .. } => {}
            ControlMessage::EditPattern { edit, .. } => self.edit_pattern(edit),
            ControlMessage::RunSequencer { command, .. } => self.run_pattern(command),
            ControlMessage::RecordPattern { recording, .. } => self.record_pattern(recording),
        }
    }

    /// Presses a key. With the arpeggiator on, the key joins what it plays, unless a
    /// pattern makes it wait.
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.record_press(note, velocity);
        if self.arp_has_keys {
            // With Relatch, the first key of a chord takes the place of the
            // notes that Hold or the pedal keeps.
            if self.patch.arp.relatch && self.arp_keys.is_empty() {
                self.arp.relatch_note_on(note, velocity);
            } else {
                self.arp.note_on(note, velocity);
            }
            self.arp_keys.press(note, velocity);
        } else {
            self.press_key(note, velocity);
        }
    }

    pub fn note_off(&mut self, note: u8) {
        self.record_release(note);
        if self.arp_has_keys {
            self.arp_keys.release(note);
            self.arp.note_off(note);
            // Of a key that went down and up between two buffers, the first step.
            // Many such keys would have the next one play them all at once.
            self.arp.drop_missed_steps();
        } else {
            self.release_key(note);
        }
    }

    /// Releases every key, and what the pedal and the arpeggiator hold, and stops the
    /// pattern. Notes, echoes and reverberation die away as they do.
    pub fn all_notes_off(&mut self) {
        self.arp_keys.clear();
        self.arp.all_notes_off();
        self.arp_note = None;
        self.player.all_notes_off(&mut self.pool);
        self.silence_pattern();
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
        self.send_arp();
        if !self.arp_has_keys {
            self.player.set_sustain_pedal(&mut self.pool, pressed);
            self.follow_released_keys();
        }
    }

    /// Selects where the tempo comes from. Only the slave modes follow MIDI clock, and
    /// of these one has MIDI Start and Stop run the pattern.
    pub fn set_midi_clock_mode(&mut self, mode: MidiClockMode) {
        if self.clock.set_mode(mode) {
            let external = self.clock.mode().receives_clock();
            self.arp.set_external_clock(external);
            self.pattern.set_external_clock(external);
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

    /// The note that is held, by a key, the arpeggiator or a pattern. One that only dies
    /// away is not.
    pub fn held_note(&self) -> Option<u8> {
        self.player.lowest_active_note(&self.pool)
    }

    /// Takes a MIDI clock message.
    pub fn midi_realtime(&mut self, event: MidiRealtimeEvent) {
        if matches!(event, MidiRealtimeEvent::TimingClock { .. })
            && self.clock.mode().receives_clock()
        {
            self.arp.midi_clock_tick();
            self.arp.drop_missed_steps();
            self.pattern.midi_clock_tick();
        }
        if self.clock.mode().receives_start_stop() {
            match event {
                MidiRealtimeEvent::Start => self.run_pattern(TransportCommand::Start),
                MidiRealtimeEvent::Continue => self.run_pattern(TransportCommand::Continue),
                MidiRealtimeEvent::Stop => self.run_pattern(TransportCommand::Stop),
                MidiRealtimeEvent::TimingClock { .. } => {}
            }
        }
        if self.clock.handle(event).is_some() {
            self.send_tempo();
        }
        let pulses = self.clock.pulses_before_sixteenth().unwrap_or(0);
        self.pattern.set_pulses_before_beat(pulses);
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

    /// Presses the keys harder, from 0 to 1. It is the channel's pressure, which
    /// every voice takes.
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
                enabled: route.enabled,
                source,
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

    /// Changes the whole sound; a note that sounds fades to it. The patterns stay: see
    /// [`Self::set_patterns`].
    pub fn apply_patch(&mut self, patch: &Patch) {
        self.patch = patch.validated();
        self.send_patch();
    }

    /// The sound as edited so far.
    pub const fn patch(&self) -> &Patch {
        &self.patch
    }

    /// Whether a note, an echo or the reverb still sounds, or a pattern plays. If not,
    /// the output is exactly silent.
    pub fn is_sounding(&self) -> bool {
        self.pattern.is_running()
            || self.player.active_voice_count(&self.pool) > 0
            || self.effects.is_ringing()
    }

    /// Fills `buffer` with frames of `channels` samples, within ±1. The samples
    /// of a frame are equal, except with the reverb on, which is stereo: then
    /// the first two are left and right, and any others, a single one too, take
    /// their mean. Samples after the last whole frame are set to silence.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        self.process_with(buffer, channels, &mut SerialJobs);
    }

    /// [`Self::process_interleaved`] with the voices run by `runner`.
    #[inline(always)]
    fn process_with(&mut self, buffer: &mut [f32], channels: usize, runner: &mut impl JobRunner) {
        if channels == 0 {
            buffer.fill(0.0);
            return;
        }
        self.clock.advance(buffer.len() / channels);
        let whole_frames = buffer.len() / channels * channels;
        let (mut frames, remainder) = buffer.split_at_mut(whole_frames);
        remainder.fill(0.0);
        while self.plays_by_itself() && !frames.is_empty() {
            if self.until_period == 0 {
                self.until_period = CONTROL_PERIOD;
                self.advance_period();
            }
            let samples = self.until_period.min(frames.len() / channels);
            let (due, rest) = frames.split_at_mut(samples * channels);
            self.until_period -= samples;
            self.render(due, channels, runner);
            frames = rest;
        }
        self.render(frames, channels, runner);
    }

    /// Fills whole frames, for which no note starts or ends.
    fn render(&mut self, buffer: &mut [f32], channels: usize, runner: &mut impl JobRunner) {
        for segment in buffer.chunks_mut(SEGMENT * channels) {
            let samples = segment.len() / channels;
            let (voice_memory, effect_memory) = self
                .memory
                .as_mut()
                .split_at_mut(VOICES * self.memory_per_voice);
            let spread = if VOICES > 1 {
                self.patch.play.voice_spread
            } else {
                0.0
            };
            // With more voices than one, each renders the segment by itself
            // first, and they are summed below.
            let mut voiced = [[0.0; SEGMENT]; VOICES];
            // Where each voice that is to be heard goes when spread.
            let mut heard = [None; VOICES];
            if VOICES > 1 {
                let mut voices = voices::Segment::new();
                let mut memories = voice_memory.chunks_exact_mut(self.memory_per_voice);
                let mut outputs = voiced.iter_mut().zip(&mut heard);
                for block in self.pool.blocks_mut() {
                    for (voice, position) in block.voices_mut() {
                        if let (Some(memory), Some((output, heard))) =
                            (memories.next(), outputs.next())
                        {
                            let output = &mut output[..samples];
                            *heard = voices.add(voice, memory, output).then_some(position);
                        }
                    }
                }
                voices.render(samples, runner);
            }

            for (index, frames) in segment.chunks_mut(CONTROL_PERIOD * channels).enumerate() {
                let start = index * CONTROL_PERIOD;
                let frames = frames.chunks_exact_mut(channels);
                let mut sides = [[0.0; CONTROL_PERIOD]; 2];
                let [left, right] = &mut sides;
                let (left, right) = (&mut left[..frames.len()], &mut right[..frames.len()]);
                // What the spread of the voices puts to the left and takes from
                // the right.
                let mut side = [0.0; CONTROL_PERIOD];
                if VOICES > 1 {
                    for (own, position) in voiced.iter().zip(heard) {
                        let Some(position) = position else { continue };
                        let own = &own[start..start + left.len()];
                        for ((mid, side), own) in left.iter_mut().zip(&mut side).zip(own) {
                            *mid += *own;
                            if spread > 0.0 {
                                *side += spread * position * *own;
                            }
                        }
                    }
                    // One voice is within the ceiling by itself.
                    for (mid, side) in left.iter_mut().zip(&mut side) {
                        let gain = self.voice_gain.render_audio();
                        *mid = limit(gain * *mid, EFFECTS_CEILING);
                        *side *= gain;
                    }
                } else {
                    for block in self.pool.blocks_mut() {
                        for (voice, _) in block.voices_mut().take(1) {
                            voice.render(left, voice_memory);
                        }
                    }
                }
                self.effects
                    .process(left, right, effect_memory, EFFECTS_CEILING);
                if spread > 0.0 {
                    for ((left, right), side) in left.iter_mut().zip(right.iter_mut()).zip(&side) {
                        *left = limit(*left + side, EFFECTS_CEILING);
                        *right = limit(*right - side, EFFECTS_CEILING);
                    }
                }
                for (frame, (left, right)) in frames.zip(left.iter().zip(right)) {
                    let gain = OUTPUT_GAIN * self.volume.render_audio();
                    write_stereo(frame, gain * left, gain * *right);
                }
            }
        }
    }

    fn play_arp(&mut self, event: ArpEvent) {
        match event {
            ArpEvent::Step(note) => {
                self.follow_arp(true);
                self.end_arp_note();
                self.arp_note = Some(note);
                let velocity = self.arp.current_velocity();
                // Its notes are the keys of a pattern that plays a step for each.
                if self.pattern.steps_with_keys() {
                    self.press_key(note, velocity);
                } else {
                    self.player.note_on(&mut self.pool, note, velocity);
                }
            }
            ArpEvent::Release(_) => {
                self.end_arp_note();
                self.follow_arp(false);
            }
        }
    }

    fn end_arp_note(&mut self) {
        if let Some(last) = self.arp_note.take() {
            // The pattern may be another one by now than when the note began.
            self.release_key(last);
        }
    }

    fn send_patch(&mut self) {
        self.send_voice();
        self.send_arp();
        self.send_tempo();
    }

    /// Gives the voices and the player of notes the patch's settings.
    fn send_voice(&mut self) {
        let sound = self.sound();
        let PlayPatch {
            glide,
            legato,
            mode,
            unison_voices,
            unison_detune,
            ..
        } = sound.play;
        let poly = VOICES > 1 && mode == PlayMode::Poly;
        let unison_voices = usize::from(unison_voices).clamp(1, VOICES);
        let detune_cents = unison_width_cents(unison_detune);
        let stack = KeyStack {
            voices: if poly { unison_voices } else { 1 },
            detune_cents,
        };
        let was = self.player.settings.unison;
        let was_stack = self.stack;
        let regrouped = was.enabled == poly
            || was.voicing.voice_count() != unison_voices
            || was_stack.voices != stack.voices;
        let detuned = was.detune_cents != detune_cents;
        self.stack = stack;
        self.player.set_key_stack(stack);
        let settings = &mut self.player.settings;
        settings.unison = UnisonSettings {
            enabled: !poly,
            voicing: UnisonVoicing::Stack(unison_voices),
            detune_cents,
        };
        (settings.key_mode, settings.glide) = match (legato, glide > 0.0) {
            (false, false) => (KeyMode::LastRetrigger, KeyGlide::Off),
            (false, true) => (KeyMode::LastRetrigger, KeyGlide::Always),
            (true, false) => (KeyMode::Last, KeyGlide::Off),
            (true, true) => (KeyMode::Last, KeyGlide::Legato),
        };
        // Legato is how one voice takes a new key. Each key of Poly strikes a
        // voice of its own, which would slide from a note of the same chord.
        if poly && legato {
            settings.glide = KeyGlide::Off;
        }
        for block in self.pool.blocks_mut() {
            block.set_patch(&sound);
        }
        if VOICES > 1 {
            self.place_voices(poly, unison_voices);
        }
        // Equal power: a stack is about as loud as one voice.
        let gain = if poly { POLY_GAIN } else { 1.0 };
        let gain = gain / libm::sqrtf(unison_voices as f32);
        // At once while nothing sounds, so that the next note has it in full.
        let silent = self
            .pool
            .blocks()
            .iter()
            .all(|block| (0..VOICES_PER_BLOCK).all(|lane| block.is_silent(lane)));
        if silent {
            self.voice_gain.snap(gain);
        } else {
            self.voice_gain.set_target(gain);
        }
        if regrouped {
            self.player.restart_notes(&mut self.pool, true);
        } else if detuned {
            self.player.refresh_detune(&mut self.pool);
        }
    }

    /// Where the spread puts each voice: in Poly all of them take turns left and
    /// right, in Mono those of the stack do, and a voice on its own stays in
    /// the middle.
    fn place_voices(&mut self, poly: bool, unison_voices: usize) {
        let count = if poly { VOICES } else { unison_voices };
        for (block_index, block) in self.pool.blocks_mut().iter_mut().enumerate() {
            block.set_pan_positions(core::array::from_fn(|lane| {
                let voice = voice_index(block_index, lane);
                if count > 1 && voice < count {
                    voice_pan_position(voice, count)
                } else {
                    0.0
                }
            }));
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
        self.arp_params = params;
        self.arp.set_params(&self.arp_params);
        self.route_keys();
        if self.arp_has_keys {
            // As in `note_off`: this may have let the last notes go.
            self.arp.drop_missed_steps();
        }
    }

    /// Gives the keys to the arpeggiator, or takes them back for the player and the
    /// pattern, if they are not where they belong.
    fn route_keys(&mut self) {
        let arp_has_keys = self.arp_params.enabled && !self.sequence_active();
        if arp_has_keys == self.arp_has_keys {
            return;
        }
        if arp_has_keys {
            self.take_keys_from_pattern();
            self.arp_keys.clear();
            for (note, velocity) in self.player.keys_down() {
                self.arp_keys.press(note, velocity);
            }
            self.player.set_sustain_pedal(&mut self.pool, false);
            self.player.all_notes_off(&mut self.pool);
            for (note, velocity) in self.arp_keys.iter() {
                self.arp.note_on(note, velocity);
            }
            self.arp_has_keys = true;
        } else {
            self.arp.all_notes_off();
            self.end_arp_note();
            for (note, velocity) in self.arp_keys.iter() {
                self.player.note_on(&mut self.pool, note, velocity);
            }
            self.arp_keys.clear();
            self.player.set_sustain_pedal(&mut self.pool, self.pedal);
            self.arp_has_keys = false;
            self.give_keys_to_pattern();
        }
        self.follow_gate();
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
            self.pattern.set_tempo_bpm(tempo);
            for block in self.pool.blocks_mut() {
                block.set_tempo(tempo);
            }
        }
        self.send_effects();
    }

    /// Works out the effects' settings, if what they follow from has changed:
    /// every knob of the patch comes this way.
    fn send_effects(&mut self) {
        let Patch { delay, reverb, .. } = self.sound();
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

/// With more than one voice, the voices are what a runner shares out; the rest
/// of the engine stays on the calling thread. `synth-parallel` runs them on
/// several.
impl<Memory, Patterns> PhasedEngine for SynthEngine<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    fn process_interleaved_with_jobs(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        runner: &mut impl JobRunner,
    ) {
        self.process_with(buffer, channels, runner);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{boxed::Box, vec, vec::Vec};

    use synth_core::sequencer::{
        NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternEdit, Percent, RowSettings,
    };

    use crate::{
        patch::{ExciterEngine, ResonatorEngine},
        pattern_target::pattern_target_index,
    };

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

    /// The same for a pattern, whose steps move parameters besides.
    #[test]
    fn pattern_steps_cost_no_coefficients_of_their_own() {
        let mut patches = [Patch::default(); 2];
        patches[1].exciter.engine = ExciterEngine::Additive;
        patches[1].resonator.engine = ResonatorEngine::Modal;
        let mut pattern = Pattern::default();
        for row in 0..4 {
            let settings = RowSettings::for_note(40 + row);
            pattern.apply(PatternEdit::InsertRow { row, settings });
            for step in 0..16 {
                let value = NoteStep {
                    on: true,
                    repeats: 8,
                    ..NoteStep::default()
                };
                pattern.apply(PatternEdit::SetNoteStep { row, step, value });
            }
        }
        let settings = RowSettings::for_param(ParamSettings {
            target: ParamTarget::Destination(pattern_target_index(ParamId::ResonatorDamping)),
            ..ParamSettings::default()
        });
        pattern.apply(PatternEdit::InsertRow { row: 4, settings });
        for step in 0..16 {
            let value = ParamStep {
                on: true,
                glide: true,
                value: Percent::from_percent(f32::from(step) * 6.0 - 45.0),
                ..ParamStep::default()
            };
            let edit = PatternEdit::SetParamStep {
                row: 4,
                step,
                value,
            };
            assert!(pattern.apply(edit));
        }

        let memory: Vec<f32> = vec![0.0; delay_memory_len(SAMPLE_RATE)];
        let mut engine = SynthEngine::<_, Box<PatternBank>>::with_patterns(SAMPLE_RATE, memory);
        let engine = engine.as_mut().unwrap();
        engine.set_param(ParamId::Bpm, 247.0);
        engine.set_patterns(Some(Box::new(PatternBank::from_patterns([pattern], 0))));
        engine.run_pattern(TransportCommand::Start);
        let mut buffer = [0.0; CONTROL_PERIOD];
        for block in 0..3_000 {
            let is_change = block % 60 == 0;
            if is_change {
                let patch = patches[block / 60 % 2];
                engine.apply_patch(&patch);
            }
            let before = applies(engine);
            engine.process_interleaved(&mut buffer, 1);
            let most = if is_change { 2 } else { 1 };
            let count = applies(engine) - before;
            assert!(count <= most, "{count} times in block {block}");
        }
    }

    fn applies<Patterns>(engine: &mut SynthEngine<Vec<f32>, Patterns>) -> u32 {
        engine.pool.blocks_mut()[0].applies()
    }

    fn engine_with(params: &[(ParamId, f32)]) -> SynthEngine<Vec<f32>, Box<PatternBank>> {
        let memory: Vec<f32> = vec![0.0; delay_memory_len(SAMPLE_RATE)];
        let mut engine = SynthEngine::with_patterns(SAMPLE_RATE, memory).unwrap();
        for &(id, value) in params {
            engine.set_param(id, value);
        }
        engine
    }

    fn press(engine: &mut SynthEngine<Vec<f32>, Box<PatternBank>>, keys: &[u8]) {
        for &note in keys {
            engine.note_on(note, 1.0);
        }
    }

    /// The note of each voice that plays one.
    fn notes(engine: &SynthEngine<Vec<f32>, Box<PatternBank>>) -> Vec<u8> {
        let mut notes = Vec::new();
        engine
            .player
            .for_each_active_note(&engine.pool, |note| notes.push(note));
        notes.sort_unstable();
        notes
    }

    fn render(engine: &mut SynthEngine<Vec<f32>, Box<PatternBank>>, frames: usize) -> Vec<f32> {
        let mut buffer = vec![0.0; 2 * frames];
        engine.process_interleaved(&mut buffer, 2);
        buffer
    }

    const POLY: (ParamId, f32) = (ParamId::PlayMode, 1.0);

    fn unison(voices: usize) -> (ParamId, f32) {
        (ParamId::UnisonVoices, (voices - 1) as f32)
    }

    #[test]
    fn mono_plays_one_key_and_poly_each_of_them() {
        if VOICES < 4 {
            return;
        }
        let mut mono = engine_with(&[]);
        press(&mut mono, &[60, 64, 67]);
        assert_eq!(notes(&mono), [67]);
        let mut poly = engine_with(&[POLY]);
        press(&mut poly, &[60, 64, 67]);
        assert_eq!(notes(&poly), [60, 64, 67]);
        poly.note_off(64);
        assert_eq!(notes(&poly), [60, 67]);
    }

    #[test]
    fn unison_stacks_the_key_of_mono_and_each_key_of_poly() {
        if VOICES < 8 {
            return;
        }
        let mut mono = engine_with(&[unison(3)]);
        press(&mut mono, &[60, 64]);
        assert_eq!(notes(&mono), [64, 64, 64]);
        let mut poly = engine_with(&[POLY, unison(2)]);
        press(&mut poly, &[60, 64]);
        assert_eq!(notes(&poly), [60, 60, 64, 64]);
        poly.note_off(60);
        assert_eq!(notes(&poly), [64, 64]);
    }

    #[test]
    fn a_change_of_mode_or_unison_keeps_the_held_keys() {
        if VOICES < 8 {
            return;
        }
        let mut engine = engine_with(&[]);
        press(&mut engine, &[60, 64]);
        render(&mut engine, 64);
        engine.set_param(ParamId::PlayMode, 1.0);
        assert_eq!(notes(&engine), [60, 64]);
        engine.set_param(ParamId::UnisonVoices, 1.0);
        assert_eq!(notes(&engine), [60, 60, 64, 64]);
        engine.set_param(ParamId::PlayMode, 0.0);
        assert_eq!(notes(&engine), [64, 64]);
        engine.note_off(60);
        engine.note_off(64);
        assert_eq!(notes(&engine), [0u8; 0]);
    }

    #[test]
    fn every_voice_with_the_same_note_stays_within_full_scale() {
        let mut engine = engine_with(&[POLY]);
        for note in 0..VOICES as u8 {
            engine.note_on(48 + note, 1.0);
        }
        let mut together = engine_with(&[unison(16), (ParamId::UnisonDetune, 0.0)]);
        together.note_on(48, 1.0);
        for engine in [&mut engine, &mut together] {
            let output = render(engine, 4_800);
            assert!(output.iter().all(|sample| sample.abs() <= 1.0));
            assert!(output.iter().any(|sample| sample.abs() > 0.05));
        }
    }

    #[test]
    fn spread_sets_the_two_sides_apart() {
        if VOICES < 2 {
            return;
        }
        let apart = |spread| {
            let mut engine = engine_with(&[unison(2), (ParamId::VoiceSpread, spread)]);
            engine.note_on(60, 1.0);
            let output = render(&mut engine, 4_800);
            output.chunks_exact(2).any(|frame| frame[0] != frame[1])
        };
        assert!(!apart(0.0));
        assert!(apart(1.0));
    }
}
