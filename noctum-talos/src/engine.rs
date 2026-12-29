//! The instrument: hits and settings in, audio out.

use core::fmt;

use noctum_core::dsp::master_output::{MasterOutput, write_frame};
use noctum_placement::audio_rate;

use crate::{
    kit::{Kit, VOICES, VoiceSettings},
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

/// The synth, with the default [`Kit`] at first.
///
/// Nothing in it allocates. Voices are numbered from 0; a number that no voice has does
/// nothing.
pub struct Synth {
    voices: [Voice; VOICES],
    output: MasterOutput,
}

impl Synth {
    pub fn new(sample_rate: f32) -> Result<Self, EngineInitError> {
        if !sample_rate.is_finite() || sample_rate < MIN_SAMPLE_RATE {
            return Err(EngineInitError(sample_rate));
        }
        let kit = Kit::default();
        Ok(Self {
            voices: core::array::from_fn(|index| Voice::new(sample_rate, index, kit.voices[index])),
            output: MasterOutput::new(sample_rate),
        })
    }

    pub fn kit(&self) -> Kit {
        Kit {
            voices: core::array::from_fn(|index| *self.voices[index].settings()),
        }
    }

    /// Changes all voices. Those that sound go on with the drum they play.
    pub fn set_kit(&mut self, kit: &Kit) {
        for (voice, settings) in self.voices.iter_mut().zip(&kit.voices) {
            voice.set(settings);
        }
    }

    pub fn set_voice(&mut self, voice: usize, settings: &VoiceSettings) {
        if let Some(voice) = self.voices.get_mut(voice) {
            voice.set(settings);
        }
    }

    /// Hits a drum with a velocity from 0 to 1, `semitones` away from its Tune.
    pub fn hit(&mut self, voice: usize, velocity: f32, semitones: f32) {
        // Also turns down what is not a number.
        if voice >= VOICES || !(velocity > 0.0 && semitones.is_finite()) {
            return;
        }
        let group = self.voices[voice].settings().choke;
        if group != 0 {
            for (index, other) in self.voices.iter_mut().enumerate() {
                if index != voice && other.settings().choke == group {
                    other.choke();
                }
            }
        }
        let semitones = semitones.clamp(-48.0, 48.0);
        self.voices[voice].hit(velocity.min(1.0), semitones);
    }

    /// Ends all sounds quickly.
    pub fn choke_all(&mut self) {
        self.voices.iter_mut().for_each(Voice::choke);
    }

    /// The level of it all, from 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        self.output.set_volume(volume.clamp(0.0, 1.0));
    }

    /// Whether no voice sounds.
    pub fn is_silent(&self) -> bool {
        self.voices.iter().all(Voice::is_over)
    }

    /// Fills `buffer` with frames of `channels` samples.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        for frame in buffer.chunks_mut(channels.max(1)) {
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

    use crate::model::Model;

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
        assert_eq!(engine.kit(), Kit::default());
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
