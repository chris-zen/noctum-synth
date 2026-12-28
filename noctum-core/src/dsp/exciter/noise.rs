//! An exciter without a pitch: from sparse grains of dust to white noise,
//! through a lowpass.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        WhiteNoise,
        exciter::{REFERENCE_SAMPLE_RATE, ToneSettings, tone::Tone},
    },
    math::F32,
};

/// Brings the noise to the level of a wave.
const LEVEL: f32 = 0.5;
/// Dust gets louder as it gets sparser, to keep its power, up to this gain.
const MAX_GRAIN_GAIN: f32 = 12.0;
/// How long after a strike its own grain comes, once the attack of a burst is
/// over, and how high it is over the highest there are.
const STRIKE_GRAIN_SECONDS: f32 = 0.001;
const STRIKE_GRAIN_LEVEL: f32 = 0.7;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseExciterSettings {
    /// Average number of grains; as many as there are samples, or more, is
    /// white noise.
    pub grains_per_second: f32,
    /// The noise is about as loud with any of them.
    pub tone: ToneSettings,
    /// Whether each strike has a grain to count on: a short burst of few grains
    /// holds none by chance.
    pub strikes: bool,
}

impl NoiseExciterSettings {
    /// Level that the tone leaves of white noise, which the exciter makes up
    /// for. A resonator that answers to a few narrow bands takes that back.
    pub fn tone_level(&self) -> f32 {
        NoiseExciter::tone_level(&self.tone)
    }
}

pub struct NoiseExciter {
    sample_rate: f32,
    timing: WhiteNoise<1>,
    grains: WhiteNoise<1>,
    /// Chance of a grain per sample.
    density: f32,
    gain: f32,
    tone: Tone,
    strikes: bool,
    /// Samples until the grain of a strike, one more than there are; 0 is none.
    until_grain: u32,
}

impl NoiseExciter {
    /// Seeds the noise for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        Self {
            sample_rate,
            timing: WhiteNoise::new_seeded(2 * voice, 0),
            grains: WhiteNoise::new_seeded(2 * voice + 1, 0),
            density: 1.0,
            gain: 0.0,
            tone: Tone::new(),
            strikes: false,
            until_grain: 0,
        }
    }

    #[control_rate]
    pub fn set(&mut self, settings: &NoiseExciterSettings, ramp_samples: u32) {
        let grains = settings.grains_per_second.clamp(1.0, self.sample_rate);
        self.density = grains / self.sample_rate;
        self.strikes = settings.strikes;
        // A grain lasts one sample, so it must be higher at a higher rate.
        self.gain = 2.0
            * F32(REFERENCE_SAMPLE_RATE / grains)
                .sqrt()
                .as_f32()
                .min(MAX_GRAIN_GAIN)
            * (self.sample_rate / REFERENCE_SAMPLE_RATE)
            * LEVEL
            / Self::tone_level(&settings.tone);
        self.tone
            .set(&settings.tone, self.sample_rate, ramp_samples);
    }

    /// Treble counts for half: a resonator that has no modes up there takes none of it.
    fn tone_level(tone: &ToneSettings) -> f32 {
        let lowpass = ToneSettings {
            treble: 0.0,
            ..*tone
        };
        let [without, with] =
            [&lowpass, tone].map(|tone| Tone::noise_level(tone, REFERENCE_SAMPLE_RATE));
        F32(without * with).sqrt().as_f32()
    }

    /// Starts a note, with the settings as they will be at the next sample.
    pub fn strike(&mut self) {
        self.until_grain = (STRIKE_GRAIN_SECONDS * self.sample_rate) as u32;
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> f32 {
        let chance = (self.timing.render_audio().lane(0) + 1.0) * 0.5;
        let grain = self.grains.render_audio().lane(0);
        let mut dust = if chance <= self.density {
            self.gain * grain
        } else {
            0.0
        };
        if self.until_grain > 0 {
            self.until_grain -= 1;
            if self.until_grain == 0 && self.strikes {
                dust = self.gain * STRIKE_GRAIN_LEVEL;
            }
        }
        self.tone.next(dust)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strike_of_sparse_grains_is_never_silent() {
        let mut exciter = NoiseExciter::new_seeded(48_000.0, 0);
        let settings = NoiseExciterSettings {
            grains_per_second: 5.0,
            tone: ToneSettings {
                cutoff_hz: 5_000.0,
                treble: 1.0,
            },
            strikes: true,
        };
        exciter.set(&settings, 0);
        for strike in 0..50 {
            exciter.strike();
            let peak = (0..96).fold(0.0_f32, |peak, _| peak.max(exciter.next().abs()));
            assert!(peak > 1.0, "{strike}: {peak}");
        }
    }

    #[test]
    fn it_is_as_loud_at_every_sample_rate() {
        for grains_per_second in [500.0, 5_000.0, 48_000.0] {
            let [reference, others @ ..] =
                [48_000.0, 44_100.0, 96_000.0].map(|rate| level(rate, grains_per_second));
            for level in others {
                let decibels = 20.0 * libm::log10f(level / reference);
                assert!(decibels.abs() < 0.7, "{grains_per_second}: {decibels} dB");
            }
        }
    }

    fn level(sample_rate: f32, grains_per_second: f32) -> f32 {
        let mut exciter = NoiseExciter::new_seeded(sample_rate, 0);
        let tone = ToneSettings {
            cutoff_hz: 1_000.0,
            treble: 0.0,
        };
        let settings = NoiseExciterSettings {
            grains_per_second,
            tone,
            strikes: false,
        };
        exciter.set(&settings, 0);
        let samples = (4.0 * sample_rate) as usize;
        let power: f64 = (0..samples)
            .map(|_| f64::from(exciter.next()))
            .map(|sample| sample * sample)
            .sum();
        libm::sqrt(power / samples as f64) as f32
    }
}
