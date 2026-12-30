//! The instrument: hits, patterns and settings in, audio out.

mod pattern;

use core::{borrow::BorrowMut, fmt};

use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget, TransportCommand},
    dsp::drum::{Coupler, DrumBody, couple},
    dsp::{
        master_output::{MasterOutput, write_frame},
        parameter_smoother::ParameterSmoother,
    },
    handover::Handover,
    midi::clock::{MidiClockFollower, MidiClockMode, MidiRealtimeEvent},
    sequencer::{KeyEvent, PatternBank, PatternPlayer},
};
use noctum_placement::audio_rate;

use crate::{
    effects::{self, Effects, MAX_RUN},
    engine::pattern::{PatternRoutes, RECORDED_KEYS},
    global_param::GlobalParam,
    kit::{Kit, VOICES, VoiceSettings},
    laws::glide_seconds,
    laws::coupling_push,
    midi::ALL_SOUND_OFF,
    param::ParamId,
    voice::{Mix, Voice, saturate_sides},
};

/// The lowest sample rate [`Synth::new`] takes, in hertz.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;
/// What holds a voice down that [`Synth::press`] hit, in place of a MIDI note.
const PAD: u8 = u8::MAX;
/// How fast the drive and the level of the kit follow their knobs.
const SMOOTHING_SECONDS: f32 = 0.005;

/// Samples of memory for the delay and the reverb that [`Synth::new`] needs at
/// `sample_rate`: at 48 kHz, 461 kB of `f32`.
pub const fn effects_memory_len(sample_rate: f32) -> usize {
    effects::memory_len(sample_rate)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EngineInitError {
    /// Not a finite number of at least [`MIN_SAMPLE_RATE`].
    InvalidSampleRate(f32),
    /// Less than [`effects_memory_len`].
    ShortEffectsMemory { needed: usize, given: usize },
}

impl fmt::Display for EngineInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSampleRate(rate) => write!(f, "invalid sample rate {rate} Hz"),
            Self::ShortEffectsMemory { needed, given } => {
                write!(f, "effects memory of {given} samples, {needed} needed")
            }
        }
    }
}

impl core::error::Error for EngineInitError {}

/// The synth, on effects memory that the host provides, with the default [`Kit`] and no
/// patterns at first.
///
/// Nothing in it allocates, but an edit that adds a pattern needs room for it: see
/// [`PatternBank::reserve`]. Control and rendering take `&mut self`, so they run on one
/// thread. Voices are numbered from 0; a number that no voice has does nothing.
///
/// `Patterns` is how the host hands over the patterns, which are large: a reference to
/// memory of its own, or a `Box`. [`Self::with_patterns`] makes an engine for another
/// type than the default one.
pub struct Synth<Memory, Patterns = &'static mut PatternBank> {
    memory: Memory,
    /// As the host set it. The voices have it with what the patterns move.
    kit: Kit,
    voices: [Voice; VOICES],
    /// What joins the bodies of the modal voices.
    coupler: Coupler,
    /// The Coupling of the kit, with what the patterns move.
    coupling: f32,
    effects: Effects,
    drive: ParameterSmoother,
    level: ParameterSmoother,
    output: MasterOutput,
    pattern: PatternPlayer,
    patterns: Handover<Patterns>,
    routes: PatternRoutes,
    /// Played drums that wait for the host to record them.
    recorded_keys: heapless::Deque<KeyEvent, RECORDED_KEYS>,
    /// The key, or [`PAD`], that holds each voice down while patterns record.
    recorded_down: [Option<u8>; VOICES],
    clock: MidiClockFollower,
    /// Beats per minute in use: the kit's, or MIDI clock's.
    tempo_bpm: f32,
}

impl<Memory: AsMut<[f32]>> Synth<Memory> {
    /// `memory` may hold anything, and more than [`effects_memory_len`] samples of it are
    /// not used.
    pub fn new(sample_rate: f32, memory: Memory) -> Result<Self, EngineInitError> {
        Self::with_patterns(sample_rate, memory)
    }
}

impl<Memory, Patterns> Synth<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    /// As [`Synth::new`], for any type of patterns.
    pub fn with_patterns(sample_rate: f32, mut memory: Memory) -> Result<Self, EngineInitError> {
        if !sample_rate.is_finite() || sample_rate < MIN_SAMPLE_RATE {
            return Err(EngineInitError::InvalidSampleRate(sample_rate));
        }
        let (needed, given) = (effects_memory_len(sample_rate), memory.as_mut().len());
        if given < needed {
            return Err(EngineInitError::ShortEffectsMemory { needed, given });
        }
        let kit = Kit::default();
        let mut pattern = PatternPlayer::new(sample_rate, glide_seconds);
        pattern.set_tempo_bpm(kit.bpm);
        // A DAW tends to choose a pattern just after the first beat.
        pattern.set_joins_new_loop(true);
        let mut effects = Effects::new(sample_rate);
        effects.set(&kit.delay, &kit.reverb, kit.bpm);
        let smoother = |value| ParameterSmoother::new(value, sample_rate, SMOOTHING_SECONDS);
        Ok(Self {
            memory,
            voices: core::array::from_fn(|index| Voice::new(sample_rate, index, kit.voices[index])),
            coupler: Coupler::default(),
            coupling: 0.0,
            effects,
            drive: smoother(kit.drive),
            level: smoother(kit.level),
            output: MasterOutput::new(sample_rate),
            pattern,
            patterns: Handover::default(),
            routes: PatternRoutes::new(),
            recorded_keys: heapless::Deque::new(),
            recorded_down: [None; VOICES],
            clock: MidiClockFollower::new(sample_rate),
            tempo_bpm: kit.bpm,
            kit,
        })
    }

    /// Applies a message at once. Numbers the instrument does not have, NaN values, and
    /// messages for parts it does not have are ignored.
    pub fn handle_control(&mut self, message: impl Into<ControlMessage>) {
        let message = message.into();
        let is_ours = matches!(
            message.target(),
            None | Some(LayerTarget::Edit | LayerTarget::Explicit(LayerIndex(0)))
        );
        if message.carries_nan() || !is_ours {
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
                    Some(GlobalParam::MasterVolume(volume)) => self.set_volume(volume),
                    Some(GlobalParam::MidiClockMode(mode)) => self.set_midi_clock_mode(mode),
                    None => {}
                }
            }
            ControlMessage::NoteOn { note, velocity } => self.note_on(note, velocity),
            ControlMessage::NoteOff { note } => self.note_off(note),
            ControlMessage::AllNotesOff => self.stop_patterns(),
            ControlMessage::ControlChange {
                controller: ALL_SOUND_OFF,
                ..
            } => self.all_sound_off(),
            ControlMessage::MidiRealtime(event) => self.midi_realtime(event),
            ControlMessage::EditPattern { edit, .. } => self.edit_pattern(edit),
            ControlMessage::RunSequencer { command, .. } => self.run_patterns(command),
            ControlMessage::RecordPattern { recording, .. } => self.record_pattern(recording),
            // There is one kit and no modulation, and drums end by themselves.
            ControlMessage::SetEditLayer(_)
            | ControlMessage::SetUnisonChord { .. }
            | ControlMessage::SetModulation { .. }
            | ControlMessage::SetModulationSource { .. }
            | ControlMessage::SetModulationDestination { .. }
            | ControlMessage::SetModulationAmount { .. }
            | ControlMessage::SustainPedal { .. }
            | ControlMessage::PitchBend { .. }
            | ControlMessage::ModWheel { .. }
            | ControlMessage::Pressure { .. }
            | ControlMessage::ControlChange { .. } => {}
        }
    }

    /// The kit as edited so far, without what the patterns move.
    pub fn kit(&self) -> &Kit {
        &self.kit
    }

    /// Changes the whole kit. Drums that sound go on as they are, and so do the patterns.
    pub fn set_kit(&mut self, kit: &Kit) {
        self.kit = kit.validated();
        self.send_tempo();
        self.send_kit();
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) {
        self.kit.set_param(id, value);
        self.send_tempo();
        self.send_kit();
    }

    pub fn set_voice(&mut self, voice: usize, settings: &VoiceSettings) {
        let mut kit = self.kit;
        if let Some(voice) = kit.voices.get_mut(voice) {
            *voice = *settings;
            self.set_kit(&kit);
        }
    }

    /// Hits the drums that a MIDI note plays, with a velocity from 0 to 1. While patterns
    /// record, the host gets it from [`Self::pop_recorded_key`].
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        for voice in 0..VOICES {
            if self.kit.voices[voice].note == note {
                self.record_press(voice, note, velocity);
                self.hit(voice, velocity, 0.0);
            }
        }
    }

    /// Only a recording cares: drums end by themselves.
    pub fn note_off(&mut self, note: u8) {
        for voice in 0..VOICES {
            if self.recorded_down[voice] == Some(note) {
                self.record_release(voice);
            }
        }
    }

    /// Hits one voice, as a pad does: like [`Self::note_on`], whatever its note is.
    pub fn press(&mut self, voice: usize, velocity: f32) {
        if voice < VOICES {
            self.record_press(voice, PAD, velocity);
            self.hit(voice, velocity, 0.0);
        }
    }

    /// The end of a [`Self::press`], which only a recording cares about.
    pub fn release(&mut self, voice: usize) {
        if self.recorded_down.get(voice) == Some(&Some(PAD)) {
            self.record_release(voice);
        }
    }

    /// Hits a drum with a velocity from 0 to 1, `semitones` away from its Tune. It is not
    /// recorded.
    pub fn hit(&mut self, voice: usize, velocity: f32, semitones: f32) {
        self.play(voice, velocity, semitones, false);
    }

    /// A slide moves a body that still rings instead of hitting it.
    fn play(&mut self, voice: usize, velocity: f32, semitones: f32, slides: bool) {
        // Also turns down what is not a number.
        if voice >= VOICES || !(velocity > 0.0 && semitones.is_finite()) {
            return;
        }
        let VoiceSettings {
            choke: group, mute, ..
        } = *self.voices[voice].settings();
        if mute {
            return;
        }
        if group != 0 {
            for (index, other) in self.voices.iter_mut().enumerate() {
                if index != voice && other.settings().choke == group {
                    other.choke();
                }
            }
        }
        let (velocity, semitones) = (velocity.min(1.0), semitones.clamp(-48.0, 48.0));
        let model = self.voices[voice].settings().model;
        let push = coupling_push(model, velocity, self.coupling);
        if push > 0.0 {
            self.coupler.push(push);
        }
        if slides {
            self.voices[voice].slide(velocity, semitones);
        } else {
            self.voices[voice].hit(velocity, semitones);
        }
    }

    /// Stops the patterns and ends all drums quickly. Echoes and reverberation die away.
    pub fn choke_all(&mut self) {
        self.stop_patterns();
        self.voices.iter_mut().for_each(Voice::choke);
    }

    /// Stops the patterns. Drums that sound ring on.
    pub fn stop_patterns(&mut self) {
        self.run_patterns(TransportCommand::Stop);
    }

    /// Stops the patterns and cuts off all that sounds. For a panic, as it clicks.
    pub fn all_sound_off(&mut self) {
        self.stop_patterns();
        self.voices.iter_mut().for_each(Voice::stop);
        self.coupler.stop();
        self.effects.clear();
        self.output.reset();
    }

    /// The level of it all, from 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        self.output.set_volume(volume.clamp(0.0, 1.0));
    }

    /// Selects where the tempo comes from. Only the slave modes follow MIDI clock, and
    /// of these one has MIDI Start and Stop run the patterns.
    pub fn set_midi_clock_mode(&mut self, mode: MidiClockMode) {
        if self.clock.set_mode(mode) {
            let external = self.clock.mode().receives_clock();
            self.pattern.set_external_clock(external);
            self.send_tempo();
            self.send_kit();
        }
    }

    pub const fn midi_clock_mode(&self) -> MidiClockMode {
        self.clock.mode()
    }

    /// Takes a MIDI clock message.
    pub fn midi_realtime(&mut self, event: MidiRealtimeEvent) {
        if matches!(event, MidiRealtimeEvent::TimingClock { .. })
            && self.clock.mode().receives_clock()
        {
            self.pattern.midi_clock_tick();
        }
        if self.clock.mode().receives_start_stop() {
            match event {
                MidiRealtimeEvent::Start => self.run_patterns(TransportCommand::Start),
                MidiRealtimeEvent::Continue => self.run_patterns(TransportCommand::Continue),
                MidiRealtimeEvent::Stop => self.run_patterns(TransportCommand::Stop),
                MidiRealtimeEvent::TimingClock { .. } => {}
            }
        }
        if self.clock.handle(event).is_some() {
            self.send_tempo();
            self.send_kit();
        }
        let pulses = self.clock.pulses_before_sixteenth().unwrap_or(0);
        self.pattern.set_pulses_before_beat(pulses);
    }

    /// Beats per minute that the patterns run at.
    pub const fn tempo_bpm(&self) -> f32 {
        self.tempo_bpm
    }

    fn send_tempo(&mut self) {
        let learned = self.clock.learned_bpm();
        let tempo = learned
            .filter(|_| self.clock.mode().receives_clock())
            .unwrap_or(self.kit.bpm);
        if tempo != self.tempo_bpm {
            self.tempo_bpm = tempo;
            self.pattern.set_tempo_bpm(tempo);
        }
    }

    /// How many voices sound.
    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|voice| !voice.is_over()).count()
    }

    /// Whether no voice, echo or reverberation sounds. A pattern may still play.
    pub fn is_silent(&self) -> bool {
        self.voices.iter().all(Voice::is_over)
            && !self.effects.is_ringing()
            && !self.coupler.is_moving()
    }

    /// Fills `buffer` with frames of `channels` samples.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        self.clock.advance(buffer.len() / channels);
        for run in buffer.chunks_mut(channels * MAX_RUN) {
            self.process_run(run, channels);
        }
    }

    /// Moves the bodies of the modal voices together by one sample.
    #[audio_rate]
    fn couple_bodies(&mut self) {
        self.voices.iter_mut().for_each(Voice::shape_for_coupling);
        let mut bodies: heapless::Vec<&mut DrumBody, VOICES> = heapless::Vec::new();
        for body in self.voices.iter_mut().filter_map(Voice::coupled_body) {
            // There is room for one of each voice.
            let _ = bodies.push(body);
        }
        couple(&mut bodies, &mut self.coupler);
    }

    /// Fills at most [`MAX_RUN`] frames.
    #[inline]
    fn process_run(&mut self, buffer: &mut [f32], channels: usize) {
        let frames = buffer.len().div_ceil(channels);
        let mut sides = [[0.0; MAX_RUN]; 2];
        let mut sends = [[0.0; MAX_RUN]; 2];
        for frame in 0..frames {
            self.advance_pattern();
            if self.coupling > 0.0 {
                self.couple_bodies();
            }
            let mut mix = Mix::default();
            for voice in &mut self.voices {
                if !voice.is_over() {
                    voice.add_next(&mut mix);
                }
            }
            let [left, right] = saturate_sides(mix.sides, self.drive.render_audio());
            sides[0][frame] = left;
            sides[1][frame] = right;
            sends[0][frame] = mix.delay;
            sends[1][frame] = mix.reverb;
        }
        self.effects.process(
            sends.each_mut().map(|send| &mut send[..frames]),
            sides.each_mut().map(|side| &mut side[..frames]),
            self.memory.as_mut(),
        );
        let [left, right] = &sides;
        for (frame, (left, right)) in buffer.chunks_mut(channels).zip(left.iter().zip(right)) {
            let level = self.level.render_audio();
            // Before the limiter, so that a lower level relieves it.
            write_frame(frame, self.output.next(left * level, right * level, 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::{
        model::Model,
        param::{KitParam, VoiceParam},
    };

    use super::*;

    const RATE: f32 = 48_000.0;

    type Engine = Synth<Vec<f32>>;

    #[test]
    fn every_voice_plays_every_model() {
        for voice in 0..VOICES {
            for model in Model::ALL {
                let mut engine = engine();
                engine.set_voice(voice, &VoiceSettings::new(model));
                engine.hit(voice, 1.0, 0.0);
                assert!(peak(&mut engine, 0.02) > 0.1, "{voice} {model:?}");
            }
        }
    }

    #[test]
    fn a_closed_hat_cuts_an_open_one_and_nothing_else() {
        let left_after = |closed: Option<usize>| {
            let mut engine = engine();
            engine.hit(4, 1.0, 0.0);
            peak(&mut engine, 0.05);
            if let Some(voice) = closed {
                engine.hit(voice, 0.001, 0.0);
            }
            peak(&mut engine, 0.05);
            peak(&mut engine, 0.02)
        };
        let open = left_after(None);
        assert!(open > 0.02);
        assert!(left_after(Some(3)) < 0.05 * open);
        assert!(left_after(Some(1)) > 0.5 * open);
    }

    #[test]
    fn a_hit_on_nothing_or_with_no_force_does_nothing() {
        let mut engine = engine();
        engine.hit(VOICES, 1.0, 0.0);
        engine.hit(0, 0.0, 0.0);
        engine.hit(0, f32::NAN, 0.0);
        engine.hit(0, 1.0, f32::NAN);
        engine.set_voice(VOICES, &VoiceSettings::new(Model::Bar));
        assert!(engine.is_silent());
        assert_eq!(peak(&mut engine, 0.01), 0.0);
        assert_eq!(*engine.kit(), Kit::default());
    }

    #[test]
    fn all_voices_at_once_stay_below_full_scale() {
        let mut engine = engine();
        for voice in 0..VOICES {
            let mut settings = engine.kit().voices[voice];
            settings.level = 1.0;
            settings.drive = 1.0;
            engine.set_voice(voice, &settings);
        }
        for _ in 0..8 {
            (0..VOICES).for_each(|voice| engine.hit(voice, 1.0, 0.0));
            let peak = peak(&mut engine, 0.05);
            assert!((0.5..=1.0).contains(&peak), "{peak}");
        }
        engine.choke_all();
        peak(&mut engine, 1.0);
        assert!(peak(&mut engine, 0.1) < 0.001);
    }

    #[test]
    fn a_note_plays_the_voices_that_have_it() {
        let mut engine = engine();
        let sounding = |engine: &Engine| -> Vec<usize> {
            let voices = engine.voices.iter().enumerate();
            let sounding = voices.filter(|(_, voice)| !voice.is_over());
            sounding.map(|(index, _)| index).collect()
        };
        engine.handle_control(ControlMessage::NoteOn {
            note: 38,
            velocity: 1.0,
        });
        assert_eq!(sounding(&engine), [1]);
        engine.set_param(ParamId::Voice(5, VoiceParam::Note), 39.0);
        engine.note_on(39, 1.0);
        engine.note_on(0, 1.0);
        engine.note_on(37, 1.0);
        assert_eq!(sounding(&engine), [1, 2, 5]);
        engine.all_sound_off();
        assert!(sounding(&engine).is_empty());
        assert_eq!(peak(&mut engine, 0.01), 0.0);
    }

    #[test]
    fn a_muted_voice_takes_no_hits_and_chokes_nothing() {
        let mut engine = engine();
        engine.set_param(ParamId::Voice(3, VoiceParam::Mute), 1.0);
        engine.hit(4, 1.0, 0.0);
        engine.hit(3, 1.0, 0.0);
        assert!(engine.voices[3].is_over());
        peak(&mut engine, 0.1);
        assert!(peak(&mut engine, 0.02) > 0.02);
    }

    #[test]
    fn a_bad_sample_rate_or_too_little_memory_is_refused() {
        for rate in [0.0, 7_999.0, f32::NAN, f32::INFINITY] {
            let memory = vec![0.0; effects_memory_len(RATE)];
            assert!(Synth::new(rate, memory).is_err(), "{rate}");
        }
        let short = vec![0.0; effects_memory_len(RATE) - 1];
        assert!(Synth::new(RATE, short).is_err());
    }

    #[test]
    fn a_send_adds_an_effect_and_leaves_the_drum_as_it_is() {
        let played = |param: Option<VoiceParam>| {
            let mut engine = engine();
            engine.set_param(ParamId::Voice(1, VoiceParam::Decay), 0.0);
            if let Some(param) = param {
                engine.set_param(ParamId::Voice(1, param), 0.5);
            }
            // The knobs take a moment.
            render(&mut engine, 0.1);
            engine.hit(1, 1.0, 0.0);
            let start = render(&mut engine, 0.01);
            render(&mut engine, 0.7);
            let late = render(&mut engine, 0.4);
            (
                start,
                late.iter()
                    .fold(0.0_f32, |peak, sample| peak.max(sample.abs())),
                engine,
            )
        };
        let (dry, silence, mut engine) = played(None);
        assert!(silence < 1e-3, "{silence}");
        // What is left of the snare is far too soft to hear.
        render(&mut engine, 3.0);
        assert!(engine.is_silent());
        for param in [VoiceParam::Delay, VoiceParam::Reverb] {
            let (start, late, mut engine) = played(Some(param));
            assert!(start == dry, "{param:?}");
            assert!(late > 3e-3, "{param:?}: {late}");
            assert!(!engine.is_silent());
            engine.all_sound_off();
            assert!(engine.is_silent());
            assert_eq!(peak(&mut engine, 0.5), 0.0);
        }
    }

    #[test]
    fn coupling_lets_a_kick_move_a_drum_that_was_not_hit() {
        let play = |coupling| {
            let mut engine = engine();
            let mut kit = *engine.kit();
            kit.coupling = coupling;
            kit.voices[0] = VoiceSettings {
                level: 0.0,
                ..VoiceSettings::new(Model::Kick)
            };
            kit.voices[1] = VoiceSettings::new(Model::Wires);
            engine.set_kit(&kit);
            engine.hit(0, 1.0, 0.0);
            let mut block = [0.0; 9_600];
            engine.process_interleaved(&mut block, 2);
            let loudest = block
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
            let mut blocks = 0;
            while !engine.is_silent() {
                engine.process_interleaved(&mut block, 2);
                blocks += 1;
                assert!(blocks < 100, "it goes on");
            }
            loudest
        };
        assert_eq!(play(0.0), 0.0);
        assert!(play(0.7) > 0.02, "{}", play(0.7));
    }

    #[test]
    fn drive_lifts_the_kit_and_level_lowers_it() {
        let loudness = |param: Option<(KitParam, f32)>| {
            let mut engine = engine();
            if let Some((param, value)) = param {
                engine.set_param(ParamId::Kit(param), value);
            }
            render(&mut engine, 0.1);
            engine.hit(1, 0.5, 0.0);
            let played = render(&mut engine, 0.2);
            played.iter().map(|sample| sample * sample).sum::<f32>()
        };
        let plain = loudness(None);
        assert!(loudness(Some((KitParam::Drive, 0.6))) > 2.0 * plain);
        let half = loudness(Some((KitParam::Level, 0.5))) / plain;
        assert!((half - 0.25).abs() < 1e-3, "{half}");
        assert_eq!(loudness(Some((KitParam::Level, 0.0))), 0.0);
    }

    fn engine() -> Engine {
        Synth::new(RATE, vec![0.0; effects_memory_len(RATE)]).unwrap()
    }

    fn peak(engine: &mut Engine, seconds: f32) -> f32 {
        render(engine, seconds)
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    fn render(engine: &mut Engine, seconds: f32) -> Vec<f32> {
        let mut played = vec![0.0; 2 * (seconds * RATE) as usize];
        engine.process_interleaved(&mut played, 2);
        played
    }
}
