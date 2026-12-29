//! The instrument: hits, patterns and settings in, audio out.

mod pattern;

use core::{borrow::BorrowMut, fmt};

use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget, TransportCommand},
    dsp::master_output::{MasterOutput, write_frame},
    handover::Handover,
    midi::clock::{MidiClockFollower, MidiClockMode, MidiRealtimeEvent},
    sequencer::{KeyEvent, PatternBank, PatternPlayer},
};
use noctum_placement::audio_rate;

use crate::{
    engine::pattern::{PatternRoutes, RECORDED_KEYS, glide_seconds},
    global_param::GlobalParam,
    kit::{Kit, VOICES, VoiceSettings},
    midi::ALL_SOUND_OFF,
    param::ParamId,
    voice::Voice,
};

/// The lowest sample rate [`Synth::new`] takes, in hertz.
pub const MIN_SAMPLE_RATE: f32 = 8_000.0;

/// Not a finite sample rate of at least [`MIN_SAMPLE_RATE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineInitError(pub f32);

impl fmt::Display for EngineInitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid sample rate {} Hz", self.0)
    }
}

impl core::error::Error for EngineInitError {}

/// The synth, with the default [`Kit`] and no patterns at first.
///
/// Nothing in it allocates, but an edit that adds a pattern needs room for it: see
/// [`PatternBank::reserve`]. Control and rendering take `&mut self`, so they run on one
/// thread. Voices are numbered from 0; a number that no voice has does nothing.
///
/// `Patterns` is how the host hands over the patterns, which are large: a reference to
/// memory of its own, or a `Box`. [`Self::with_patterns`] makes an engine for another
/// type than the default one.
pub struct Synth<Patterns = &'static mut PatternBank> {
    /// As the host set it. The voices have it with what the patterns move.
    kit: Kit,
    voices: [Voice; VOICES],
    output: MasterOutput,
    pattern: PatternPlayer,
    patterns: Handover<Patterns>,
    routes: PatternRoutes,
    /// Played drums that wait for the host to record them.
    recorded_keys: heapless::Deque<KeyEvent, RECORDED_KEYS>,
    /// The key that holds each voice down while patterns record.
    recorded_down: [Option<u8>; VOICES],
    clock: MidiClockFollower,
    /// Beats per minute in use: the kit's, or MIDI clock's.
    tempo_bpm: f32,
}

impl Synth {
    pub fn new(sample_rate: f32) -> Result<Self, EngineInitError> {
        Self::with_patterns(sample_rate)
    }
}

impl<Patterns: BorrowMut<PatternBank>> Synth<Patterns> {
    /// As [`Synth::new`], for any type of patterns.
    pub fn with_patterns(sample_rate: f32) -> Result<Self, EngineInitError> {
        if !sample_rate.is_finite() || sample_rate < MIN_SAMPLE_RATE {
            return Err(EngineInitError(sample_rate));
        }
        let kit = Kit::default();
        let mut pattern = PatternPlayer::new(sample_rate, glide_seconds);
        pattern.set_tempo_bpm(kit.bpm);
        // A DAW tends to choose a pattern just after the first beat.
        pattern.set_joins_new_loop(true);
        Ok(Self {
            voices: core::array::from_fn(|index| Voice::new(sample_rate, index, kit.voices[index])),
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
        self.send_voices();
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) {
        self.kit.set_param(id, value);
        self.send_tempo();
        self.send_voices();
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
        if slides {
            self.voices[voice].slide(velocity, semitones);
        } else {
            self.voices[voice].hit(velocity, semitones);
        }
    }

    /// Stops the patterns and ends all sounds quickly.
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

    /// Whether no voice sounds. A pattern may still play.
    pub fn is_silent(&self) -> bool {
        self.voices.iter().all(Voice::is_over)
    }

    /// Fills `buffer` with frames of `channels` samples.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        self.clock.advance(buffer.len() / channels);
        for frame in buffer.chunks_mut(channels) {
            self.advance_pattern();
            let mut sum = [0.0; 2];
            for voice in &mut self.voices {
                if !voice.is_over() {
                    voice.add_next(&mut sum);
                }
            }
            write_frame(frame, self.output.next(sum[0], sum[1], 1.0));
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use crate::{model::Model, param::VoiceParam};

    use super::*;

    const RATE: f32 = 48_000.0;

    #[test]
    fn every_voice_plays_every_model() {
        for voice in 0..VOICES {
            for model in Model::ALL {
                let mut engine = Synth::new(RATE).unwrap();
                engine.set_voice(voice, &VoiceSettings::new(model));
                engine.hit(voice, 1.0, 0.0);
                assert!(peak(&mut engine, 0.02) > 0.1, "{voice} {model:?}");
            }
        }
    }

    #[test]
    fn a_closed_hat_cuts_an_open_one_and_nothing_else() {
        let left_after = |closed: Option<usize>| {
            let mut engine = Synth::new(RATE).unwrap();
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
        let mut engine = Synth::new(RATE).unwrap();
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
        let mut engine = Synth::new(RATE).unwrap();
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
        let mut engine = Synth::new(RATE).unwrap();
        let sounding = |engine: &Synth| -> std::vec::Vec<usize> {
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
        let mut engine = Synth::new(RATE).unwrap();
        engine.set_param(ParamId::Voice(3, VoiceParam::Mute), 1.0);
        engine.hit(4, 1.0, 0.0);
        engine.hit(3, 1.0, 0.0);
        assert!(engine.voices[3].is_over());
        peak(&mut engine, 0.1);
        assert!(peak(&mut engine, 0.02) > 0.02);
    }

    #[test]
    fn a_bad_sample_rate_is_refused() {
        for rate in [0.0, 7_999.0, f32::NAN, f32::INFINITY] {
            assert!(Synth::new(rate).is_err(), "{rate}");
        }
    }

    fn peak(engine: &mut Synth, seconds: f32) -> f32 {
        let mut played = vec![0.0; 2 * (seconds * RATE) as usize];
        engine.process_interleaved(&mut played, 2);
        played
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }
}
