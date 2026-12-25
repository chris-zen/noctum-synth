//! An exciter without a pitch: from sparse grains of dust to white noise,
//! through a lowpass.

use synth_placement::{audio_rate, control_rate};

use crate::{
    dsp::{WhiteNoise, effects::one_pole_coefficient, exciter::REFERENCE_SAMPLE_RATE},
    math::F32,
};

/// Dust gets louder as it gets sparser, to keep its power, up to this gain.
const MAX_GRAIN_GAIN: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseExciterSettings {
    /// Average number of grains; as many as there are samples, or more, is
    /// white noise.
    pub grains_per_second: f32,
    /// Corner of the lowpass, 6 dB per octave.
    pub cutoff_hz: f32,
}

pub struct NoiseExciter {
    sample_rate: f32,
    timing: WhiteNoise<1>,
    grains: WhiteNoise<1>,
    /// Chance of a grain per sample.
    density: f32,
    gain: f32,
    lowpass: f32,
    lowpass_coefficient: f32,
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
            lowpass: 0.0,
            lowpass_coefficient: 0.0,
        }
    }

    #[control_rate]
    pub fn set(&mut self, settings: &NoiseExciterSettings) {
        let grains = settings.grains_per_second.clamp(1.0, self.sample_rate);
        self.density = grains / self.sample_rate;
        // A grain lasts one sample, so it must be higher at a higher rate.
        self.gain = 2.0
            * F32(REFERENCE_SAMPLE_RATE / grains)
                .sqrt()
                .as_f32()
                .min(MAX_GRAIN_GAIN)
            * (self.sample_rate / REFERENCE_SAMPLE_RATE);
        self.lowpass_coefficient = one_pole_coefficient(settings.cutoff_hz, self.sample_rate);
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> f32 {
        let chance = (self.timing.render_audio().lane(0) + 1.0) * 0.5;
        let grain = self.grains.render_audio().lane(0);
        let dust = if chance <= self.density {
            self.gain * grain
        } else {
            0.0
        };
        self.lowpass += self.lowpass_coefficient * (dust - self.lowpass);
        self.lowpass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        exciter.set(&NoiseExciterSettings {
            grains_per_second,
            cutoff_hz: 1_000.0,
        });
        let samples = (4.0 * sample_rate) as usize;
        let power: f64 = (0..samples)
            .map(|_| f64::from(exciter.next()))
            .map(|sample| sample * sample)
            .sum();
        libm::sqrt(power / samples as f64) as f32
    }
}
