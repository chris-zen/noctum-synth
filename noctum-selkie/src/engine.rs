//! The instrument: notes and parameters in, audio out.

mod pattern;
mod timbre;
mod voices;

use core::{borrow::BorrowMut, fmt};

use noctum_core::{
    ControlMessage, VOICE_COUNT, VOICE_PACKS,
    control::{LayerIndex, LayerTarget, TransportCommand},
    dsp::{SOFT_LIMIT_CEILING, parameter_smoother::ParameterSmoother},
    jobs::{JobRunner, PhasedEngine, SerialJobs},
    midi::{
        MidiChannel,
        clock::{MidiClockFollower, MidiClockMode, MidiRealtimeEvent},
    },
    sequencer::PatternBank,
    voice::{SetupFade, VoicePool, VoiceRegion},
};
use noctum_placement::audio_rate;

use crate::{
    effects::{self, limit},
    engine::timbre::{Pool, Timbre},
    global_param::GlobalParam,
    midi::ALL_SOUND_OFF,
    param::{MOD_SLOT_PARAMS, ParamId},
    patch::{ModDestination, ModSource, Patch},
    voice::Voice,
    zone::Zone,
};

/// Samples between updates of the macros, which are smoothed in between.
pub const CONTROL_PERIOD: usize = 32;
/// The lowest sample rate [`SynthEngine::new`] takes, in hertz.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;

/// Voices of the build: one on the Daisy, which is mono.
pub const VOICES: usize = VOICE_COUNT;
const PACKS: usize = VOICE_PACKS;
/// Sounds that may play at once, each on whole blocks of voices: one on the Daisy.
pub const TIMBRES: usize = match PACKS {
    0 | 1 => 1,
    2 | 3 => 2,
    _ => 4,
};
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
/// the delay and the reverb of each of the [`TIMBRES`] after them.
pub const fn delay_memory_len(sample_rate: f32) -> usize {
    VOICES * Voice::memory_len(sample_rate) + TIMBRES * effects::memory_len(sample_rate)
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
/// It plays up to [`TIMBRES`] sounds at once, each with its patch, patterns,
/// arpeggiator, effects and [`Zone`], on an equal share of the voices. One of them is
/// edited: [`Self::set_edit_timbre`].
///
/// `Patterns` is how the host hands over the patterns of the sequencer, which are large:
/// a reference to memory of its own, or a `Box`. [`Self::with_patterns`] makes an engine
/// for another type than the default one.
pub struct SynthEngine<Memory, Patterns = &'static mut PatternBank> {
    memory: Memory,
    memory_per_voice: usize,
    effects_memory: usize,
    pool: Pool,
    timbres: [Timbre<Patterns>; TIMBRES],
    /// The timbres that play.
    count: usize,
    /// How many are to play, once the output has faded out.
    wanted: usize,
    fade: SetupFade,
    /// The timbre that the calls without a number of one edit.
    edit: usize,
    volume: ParameterSmoother,
    /// Samples until the arpeggiators and patterns play what falls due in the control
    /// period after them.
    until_period: usize,
    clock: MidiClockFollower,
    /// Beats per minute in use: the first timbre's, or MIDI clock's.
    tempo_bpm: f32,
}

impl<Memory: AsMut<[f32]>> SynthEngine<Memory> {
    /// An engine with one timbre of the default patch and no patterns. `memory` may
    /// hold anything, and more than [`delay_memory_len`] samples of it are not used.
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
        let mut timbres: [_; TIMBRES] = core::array::from_fn(|_| Timbre::new(sample_rate));
        timbres[0].player.set_region(VoiceRegion::all::<PACKS>());
        for timbre in &mut timbres {
            timbre.send_effects();
        }
        Ok(Self {
            memory,
            memory_per_voice: Voice::memory_len(sample_rate),
            effects_memory: effects::memory_len(sample_rate),
            pool,
            timbres,
            count: 1,
            wanted: 1,
            fade: SetupFade::default(),
            edit: 0,
            volume: ParameterSmoother::new(1.0, sample_rate, VOLUME_SMOOTHING_SECONDS),
            until_period: 0,
            clock: MidiClockFollower::new(sample_rate),
            tempo_bpm: Patch::default().clock.bpm,
        })
    }

    /// The timbres that play, or are about to.
    pub const fn timbre_count(&self) -> usize {
        self.wanted
    }

    /// Plays 1, 2 or 4 timbres, each on an equal share of the voices; a number that the
    /// build has no voices for is taken down to one that it has. What sounds fades out
    /// first. All notes and patterns then stop.
    pub fn set_timbre_count(&mut self, count: usize) {
        let count = match count.min(TIMBRES) {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        if count == self.wanted {
            return;
        }
        self.wanted = count;
        if !self.is_sounding() {
            self.set_up();
            self.fade.finish();
        } else if count == self.count {
            self.fade.cancel();
        } else {
            self.fade.request();
        }
    }

    /// Gives each of the [`Self::wanted`] timbres its voices.
    #[inline(never)]
    fn set_up(&mut self) {
        if self.count == self.wanted {
            return;
        }
        for block in self.pool.blocks_mut() {
            block.cut();
        }
        self.count = self.wanted;
        let share = PACKS / self.count;
        for (index, timbre) in self.timbres.iter_mut().enumerate() {
            let region = if index < self.count {
                VoiceRegion::from_packs(index * share, share)
            } else {
                VoiceRegion::from_packs(0, 0)
            };
            timbre.set_region(&mut self.pool, region);
            for (side, gain) in timbre.sides.iter_mut().zip(timbre.zone.gains()) {
                side.snap(gain);
            }
        }
        self.send_tempo();
    }

    /// The timbre that is edited.
    pub const fn edit_timbre(&self) -> usize {
        self.edit
    }

    /// Chooses the timbre that messages for the edited layer, and the calls without a
    /// number of a timbre, reach. It need not play yet.
    pub fn set_edit_timbre(&mut self, timbre: usize) {
        if timbre < TIMBRES {
            self.edit = timbre;
        }
    }

    pub fn zone(&self, timbre: usize) -> Zone {
        self.timbres.get(timbre).map_or(Zone::DEFAULT, |t| t.zone)
    }

    /// Moves a timbre to other keys or another place in the mix. Its notes are released
    /// if held keys would not find them any more.
    pub fn set_zone(&mut self, timbre: usize, zone: Zone) {
        let silent = !self.is_sounding();
        let Some(found) = self.timbres.get_mut(timbre) else {
            return;
        };
        if !found.zone.routes_as(&zone) && found.is_active() {
            found.all_notes_off(&mut self.pool);
        }
        found.zone = zone;
        for (side, gain) in found.sides.iter_mut().zip(zone.gains()) {
            if silent {
                side.snap(gain);
            } else {
                side.set_target(gain);
            }
        }
    }

    fn edited(&self) -> &Timbre<Patterns> {
        &self.timbres[self.edit]
    }

    fn target(&self, target: LayerTarget) -> Option<usize> {
        match target {
            LayerTarget::Edit => Some(self.edit),
            LayerTarget::Explicit(LayerIndex(index)) => {
                Some(usize::from(index)).filter(|&index| index < TIMBRES)
            }
        }
    }

    /// Applies a message at once. Numbers the instrument does not have, NaN
    /// values, and messages for parts it does not have are ignored. A layer is a
    /// timbre.
    pub fn handle_control(&mut self, message: impl Into<ControlMessage>) {
        let message = message.into();
        if message.carries_nan() {
            return;
        }
        match message {
            ControlMessage::SetParam {
                target,
                param,
                value,
            } => {
                if let (Some(timbre), Some(id)) = (self.target(target), ParamId::from_index(param))
                {
                    self.set_timbre_param(timbre, id, value);
                }
            }
            ControlMessage::SetGlobalParam { param, value } => {
                match GlobalParam::from_index(param, value) {
                    Some(GlobalParam::MasterVolume(volume)) => self.volume.set_target(volume),
                    Some(GlobalParam::MidiClockMode(mode)) => self.set_midi_clock_mode(mode),
                    None => {}
                }
            }
            ControlMessage::SetEditLayer(LayerIndex(index)) => {
                self.set_edit_timbre(usize::from(index));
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
            ControlMessage::SetModulation {
                target,
                slot,
                route,
            } => {
                if let Some(timbre) = self.target(target) {
                    self.timbres[timbre].set_route(&mut self.pool, slot, route);
                }
            }
            ControlMessage::SetModulationSource {
                target,
                slot,
                source,
            } => {
                if usize::from(source.0) < ModSource::ALL.len() {
                    self.set_slot_param(target, slot, 0, f32::from(source.0));
                }
            }
            ControlMessage::SetModulationDestination {
                target,
                slot,
                destination,
            } => {
                if usize::from(destination.0) < ModDestination::ALL.len() {
                    self.set_slot_param(target, slot, 1, f32::from(destination.0));
                }
            }
            ControlMessage::SetModulationAmount {
                target,
                slot,
                amount,
            } => {
                self.set_slot_param(target, slot, 2, amount);
            }
            ControlMessage::SetUnisonChord { .. } | ControlMessage::ControlChange { .. } => {}
            ControlMessage::EditPattern { target, edit } => {
                if let Some(timbre) = self.target(target) {
                    self.timbres[timbre].edit_pattern(&mut self.pool, edit);
                }
            }
            ControlMessage::RunSequencer { target, command } => {
                if let Some(timbre) = self.target(target)
                    && self.timbres[timbre].is_active()
                {
                    self.timbres[timbre].run_pattern(&mut self.pool, command);
                }
            }
            ControlMessage::RecordPattern { target, recording } => {
                if let Some(timbre) = self.target(target) {
                    self.timbres[timbre].record_pattern(&mut self.pool, recording);
                }
            }
        }
    }

    /// Presses a key of the host's own keyboard, which every timbre whose zone has it
    /// plays. With the arpeggiator on, the key joins what it plays, unless a pattern
    /// makes it wait.
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.note_on_from(None, note, velocity);
    }

    /// As [`Self::note_on`], for a key on a MIDI channel.
    pub fn note_on_from(&mut self, channel: Option<MidiChannel>, note: u8, velocity: f32) {
        for timbre in &mut self.timbres[..self.count] {
            if let Some(note) = timbre.zone.note(channel, note) {
                timbre.note_on(&mut self.pool, note, velocity);
            }
        }
    }

    pub fn note_off(&mut self, note: u8) {
        self.note_off_from(None, note);
    }

    pub fn note_off_from(&mut self, channel: Option<MidiChannel>, note: u8) {
        for timbre in &mut self.timbres[..self.count] {
            if let Some(note) = timbre.zone.note(channel, note) {
                timbre.note_off(&mut self.pool, note);
            }
        }
    }

    /// Releases every key, and what the pedal and the arpeggiators hold, and stops the
    /// patterns. Notes, echoes and reverberation die away as they do.
    pub fn all_notes_off(&mut self) {
        for timbre in &mut self.timbres[..self.count] {
            timbre.all_notes_off(&mut self.pool);
        }
    }

    /// Does what [`Self::all_notes_off`] does and cuts off at once all that
    /// still sounds: the voices, the echoes and the reverb. For a panic, as it
    /// clicks.
    pub fn all_sound_off(&mut self) {
        self.all_notes_off();
        for block in self.pool.blocks_mut() {
            block.cut();
        }
        for timbre in &mut self.timbres {
            timbre.effects.clear();
        }
    }

    /// Presses or lifts the sustain pedal. With the arpeggiator on, it holds
    /// what that plays, as its Hold does.
    pub fn sustain_pedal(&mut self, pressed: bool) {
        for timbre in &mut self.timbres[..self.count] {
            timbre.sustain_pedal(&mut self.pool, pressed);
        }
    }

    /// Selects where the tempo comes from. Only the slave modes follow MIDI clock, and
    /// of these one has MIDI Start and Stop run the pattern.
    pub fn set_midi_clock_mode(&mut self, mode: MidiClockMode) {
        if self.clock.set_mode(mode) {
            let external = self.clock.mode().receives_clock();
            for timbre in &mut self.timbres {
                timbre.arp.set_external_clock(external);
                timbre.pattern.set_external_clock(external);
            }
            self.send_tempo();
        }
    }

    /// Where the tempo comes from.
    pub const fn midi_clock_mode(&self) -> MidiClockMode {
        self.clock.mode()
    }

    /// The voices that are playing a note.
    pub fn active_voice_count(&self) -> usize {
        let timbres = self.timbres[..self.count].iter();
        timbres
            .map(|timbre| timbre.player.active_voice_count(&self.pool))
            .sum()
    }

    /// The lowest note that is held, by a key, an arpeggiator or a pattern. One that
    /// only dies away is not.
    pub fn held_note(&self) -> Option<u8> {
        let timbres = self.timbres[..self.count].iter();
        timbres
            .filter_map(|timbre| timbre.player.lowest_active_note(&self.pool))
            .min()
    }

    /// Takes a MIDI clock message.
    pub fn midi_realtime(&mut self, event: MidiRealtimeEvent) {
        if matches!(event, MidiRealtimeEvent::TimingClock { .. })
            && self.clock.mode().receives_clock()
        {
            for timbre in &mut self.timbres[..self.count] {
                timbre.arp.midi_clock_tick();
                timbre.arp.drop_missed_steps();
                timbre.pattern.midi_clock_tick();
            }
        }
        if self.clock.mode().receives_start_stop() {
            let command = match event {
                MidiRealtimeEvent::Start => Some(TransportCommand::Start),
                MidiRealtimeEvent::Continue => Some(TransportCommand::Continue),
                MidiRealtimeEvent::Stop => Some(TransportCommand::Stop),
                MidiRealtimeEvent::TimingClock { .. } => None,
            };
            if let Some(command) = command {
                for timbre in &mut self.timbres[..self.count] {
                    timbre.run_pattern(&mut self.pool, command);
                }
            }
        }
        if self.clock.handle(event).is_some() {
            self.send_tempo();
        }
        let pulses = self.clock.pulses_before_sixteenth().unwrap_or(0);
        for timbre in &mut self.timbres[..self.count] {
            timbre.pattern.set_pulses_before_beat(pulses);
        }
    }

    /// Beats per minute that the arpeggiators, synced LFOs and synced delays run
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

    /// Sets the source, destination or amount of a route, if there is one.
    fn set_slot_param(&mut self, target: LayerTarget, slot: u8, field: usize, value: f32) {
        if let (Some(timbre), Some(params)) =
            (self.target(target), MOD_SLOT_PARAMS.get(usize::from(slot)))
        {
            self.set_timbre_param(timbre, params[field], value);
        }
    }

    /// Sets one parameter of the edited timbre; a note that sounds glides to it.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        self.set_timbre_param(self.edit, id, value);
    }

    fn set_timbre_param(&mut self, timbre: usize, id: ParamId, value: f32) {
        // The tempo is one for all: each patch keeps it, so that any of them may be
        // the first.
        if id == ParamId::Bpm {
            for (other, found) in self.timbres.iter_mut().enumerate() {
                if other != timbre {
                    found.patch.set_param(id, value);
                }
            }
        }
        self.timbres[timbre].set_param(&mut self.pool, id, value);
        self.send_tempo();
    }

    /// Changes the whole sound of the edited timbre; a note that sounds fades to it.
    /// The patterns stay: see [`Self::set_patterns`].
    pub fn apply_patch(&mut self, patch: &Patch) {
        self.apply_timbre_patch(self.edit, patch);
    }

    /// [`Self::apply_patch`] for any timbre, one that does not play yet too.
    pub fn apply_timbre_patch(&mut self, timbre: usize, patch: &Patch) {
        let Some(found) = self.timbres.get_mut(timbre) else {
            return;
        };
        found.patch = patch.validated();
        found.send_patch(&mut self.pool);
        self.send_tempo();
    }

    /// The sound of the edited timbre as edited so far.
    pub fn patch(&self) -> &Patch {
        &self.edited().patch
    }

    pub fn timbre_patch(&self, timbre: usize) -> Option<&Patch> {
        self.timbres.get(timbre).map(|timbre| &timbre.patch)
    }

    /// Whether a note, an echo or the reverb still sounds, or a pattern plays. If not,
    /// the output is exactly silent.
    pub fn is_sounding(&self) -> bool {
        self.timbres[..self.count]
            .iter()
            .any(|timbre| timbre.is_sounding(&self.pool))
    }

    /// Fills `buffer` with frames of `channels` samples, within ±1. The samples
    /// of a frame are equal, except with the reverb, the voice spread or a pan, which
    /// are stereo: then the first two are left and right, and any others, a single one
    /// too, take their mean. Samples after the last whole frame are set to silence.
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
        // The fade has ended in silence.
        if TIMBRES > 1 && self.fade.begin_block().is_some() {
            self.set_up();
            self.fade.fade_in();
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

    /// Whether the next frame may start or end a note of its own.
    #[inline]
    fn plays_by_itself(&self) -> bool {
        self.timbres[..self.count]
            .iter()
            .any(Timbre::plays_by_itself)
    }

    /// Plays the notes that start and end within a control period, and moves the
    /// parameters, all at its start: less than a millisecond early. Within one, each
    /// would have the voice compute all its coefficients again, which takes a block on
    /// the Daisy over its limit while engines change.
    #[audio_rate]
    fn advance_period(&mut self) {
        for _ in 0..CONTROL_PERIOD {
            for timbre in &mut self.timbres[..self.count] {
                timbre.advance_sample(&mut self.pool);
            }
        }
        for timbre in &mut self.timbres[..self.count] {
            timbre.follow_values(&mut self.pool);
        }
    }

    /// Fills whole frames, for which no note starts or ends.
    fn render(&mut self, buffer: &mut [f32], channels: usize, runner: &mut impl JobRunner) {
        for segment in buffer.chunks_mut(SEGMENT * channels) {
            let samples = segment.len() / channels;
            let (voice_memory, effect_memory) = self
                .memory
                .as_mut()
                .split_at_mut(VOICES * self.memory_per_voice);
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

            // The voices of each timbre, which are next to each other.
            let share = (VOICES / self.count).max(1);
            for (index, frames) in segment.chunks_mut(CONTROL_PERIOD * channels).enumerate() {
                let start = index * CONTROL_PERIOD;
                let frames = frames.chunks_exact_mut(channels);
                let mut mix = [[0.0; CONTROL_PERIOD]; 2];
                let timbres = self.timbres[..self.count].iter_mut();
                let effects = effect_memory.chunks_exact_mut(self.effects_memory);
                for (number, (timbre, effect_memory)) in timbres.zip(effects).enumerate() {
                    let mut sides = [[0.0; CONTROL_PERIOD]; 2];
                    let [left, right] = &mut sides;
                    let (left, right) = (&mut left[..frames.len()], &mut right[..frames.len()]);
                    let spread = if VOICES > 1 {
                        timbre.patch.play.voice_spread
                    } else {
                        0.0
                    };
                    // What the spread of the voices puts to the left and takes from
                    // the right.
                    let mut side = [0.0; CONTROL_PERIOD];
                    if VOICES > 1 {
                        let own = voiced.iter().zip(heard).skip(number * share).take(share);
                        for (own, position) in own {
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
                            let gain = timbre.voice_gain.render_audio();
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
                    timbre
                        .effects
                        .process(left, right, effect_memory, EFFECTS_CEILING);
                    if spread > 0.0 {
                        for ((left, right), side) in
                            left.iter_mut().zip(right.iter_mut()).zip(&side)
                        {
                            *left = limit(*left + side, EFFECTS_CEILING);
                            *right = limit(*right - side, EFFECTS_CEILING);
                        }
                    }
                    if TIMBRES == 1 {
                        // Its zone's level and pan are for a mix of timbres.
                        mix[0][..left.len()].copy_from_slice(left);
                        mix[1][..right.len()].copy_from_slice(right);
                    } else {
                        let [gain_left, gain_right] = &mut timbre.sides;
                        let [mix_left, mix_right] = &mut mix;
                        for (mix, sample) in mix_left.iter_mut().zip(left.iter()) {
                            *mix += gain_left.render_audio() * sample;
                        }
                        for (mix, sample) in mix_right.iter_mut().zip(right.iter()) {
                            *mix += gain_right.render_audio() * sample;
                        }
                    }
                }
                let [left, right] = &mix;
                for (frame, (&left, &right)) in frames.zip(left.iter().zip(right)) {
                    let mut gain = OUTPUT_GAIN * self.volume.render_audio();
                    let (mut left, mut right) = (left, right);
                    if TIMBRES > 1 {
                        gain *= self.fade.next_gain();
                        if self.count > 1 {
                            left = limit(left, EFFECTS_CEILING);
                            right = limit(right, EFFECTS_CEILING);
                        }
                    }
                    write_stereo(frame, gain * left, gain * right);
                }
            }
        }
    }

    /// Takes the tempo from MIDI clock or the first timbre's patch, and gives it to
    /// what runs at it.
    fn send_tempo(&mut self) {
        let tempo = self
            .clock
            .learned_bpm()
            .filter(|_| self.clock.mode().receives_clock())
            .unwrap_or(self.timbres[0].patch.clock.bpm);
        if tempo != self.tempo_bpm {
            self.tempo_bpm = tempo;
            for timbre in &mut self.timbres {
                timbre.set_tempo(tempo);
            }
            for block in self.pool.blocks_mut() {
                block.set_tempo(tempo);
            }
        }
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
/// of the engine stays on the calling thread. `noctum-parallel` runs them on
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

    use noctum_core::sequencer::{
        NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternEdit, Percent, RowSettings,
    };

    use crate::{
        patch::{ExciterEngine, ResonatorEngine},
        pattern_target::pattern_target_index,
    };

    use noctum_core::tempo::ClockDivision;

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
            notes.extend(engine.timbres[0].arp_note);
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
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command: TransportCommand::Start,
        });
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
        engine.timbres[0]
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

    /// Two timbres, the upper keys for the second.
    fn split() -> SynthEngine<Vec<f32>, Box<PatternBank>> {
        let mut engine = engine_with(&[POLY]);
        engine.set_timbre_count(2);
        engine.set_edit_timbre(1);
        engine.set_param(ParamId::PlayMode, POLY.1);
        engine.set_edit_timbre(0);
        engine.set_zone(
            0,
            Zone {
                high: 59,
                ..Zone::DEFAULT
            },
        );
        engine.set_zone(
            1,
            Zone {
                low: 60,
                ..Zone::DEFAULT
            },
        );
        engine
    }

    fn sides(output: &[f32]) -> [f32; 2] {
        let loudness = |side: usize| {
            let samples = output.iter().skip(side).step_by(2);
            samples.map(|sample| sample * sample).sum::<f32>()
        };
        [loudness(0), loudness(1)]
    }

    #[test]
    fn a_split_plays_each_key_on_its_timbre_with_its_share_of_the_voices() {
        let mut engine = split();
        press(&mut engine, &[36, 40, 72]);
        render(&mut engine, 256);
        let notes_of = |engine: &SynthEngine<Vec<f32>, Box<PatternBank>>, timbre: usize| {
            let mut notes = Vec::new();
            engine.timbres[timbre]
                .player
                .for_each_active_note(&engine.pool, |note| notes.push(note));
            notes
        };
        assert_eq!(notes_of(&engine, 0), [36, 40]);
        assert_eq!(notes_of(&engine, 1), [72]);
        let keys: Vec<u8> = (36..48).collect();
        press(&mut engine, &keys);
        render(&mut engine, 256);
        assert_eq!(notes_of(&engine, 0).len(), VOICES / 2);
        assert_eq!(notes_of(&engine, 1), [72], "its voices are not taken");
        engine.note_off(72);
        assert!(notes_of(&engine, 1).is_empty());
    }

    #[test]
    fn each_timbre_has_its_place_in_the_mix() {
        let mut engine = split();
        for (timbre, pan) in [(0, -1.0), (1, 1.0)] {
            engine.set_zone(
                timbre,
                Zone {
                    pan,
                    ..engine.zone(timbre)
                },
            );
        }
        engine.note_on(48, 1.0);
        let [left, right] = sides(&render(&mut engine, 4_800));
        assert!(left > 0.0 && right == 0.0, "{left} {right}");
    }

    #[test]
    fn a_timbre_of_its_own_sounds_as_the_only_one_does() {
        let mut alone = engine_with(&[POLY]);
        let mut split = split();
        for engine in [&mut alone, &mut split] {
            engine.note_on(48, 1.0);
        }
        assert_eq!(render(&mut alone, 4_800), render(&mut split, 4_800));
    }

    #[test]
    fn a_new_timbre_count_waits_for_the_sound_to_fade_out() {
        if TIMBRES == 1 {
            return;
        }
        let mut engine = engine_with(&[POLY]);
        engine.note_on(48, 1.0);
        render(&mut engine, 4_800);
        engine.set_timbre_count(4);
        // Blocks of 8 voices have room for two.
        assert_eq!(engine.timbre_count(), TIMBRES);
        assert_eq!(engine.active_voice_count(), 1);
        let faded = render(&mut engine, 512);
        assert_eq!(faded[faded.len() - 1], 0.0);
        let after = render(&mut engine, 512);
        assert!(after.iter().all(|&sample| sample == 0.0));
        assert_eq!(engine.active_voice_count(), 0);
        engine.note_on(48, 1.0);
        assert_eq!(engine.active_voice_count(), TIMBRES, "one in each timbre");
        assert!(
            render(&mut engine, 4_800)
                .iter()
                .any(|&sample| sample != 0.0)
        );
    }

    #[test]
    fn four_loud_timbres_stay_within_full_scale() {
        let mut engine = engine_with(&[POLY]);
        engine.set_timbre_count(4);
        for timbre in 0..4 {
            engine.set_edit_timbre(timbre);
            engine.set_param(ParamId::PlayMode, POLY.1);
        }
        press(&mut engine, &[36, 43, 48, 55]);
        let output = render(&mut engine, 48_000);
        assert!(output.iter().all(|sample| sample.abs() <= 1.0));
    }
}
