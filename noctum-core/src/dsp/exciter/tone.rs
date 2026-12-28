//! The brightness of an exciter: a lowpass that opens into a treble boost.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{effects::one_pole_coefficient, linear_ramp::LinearRamp},
    math::F32,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneSettings {
    /// Corner of the lowpass, 6 dB per octave.
    pub cutoff_hz: f32,
    /// What is left of the sound far above the corner: 0 is the lowpass alone,
    /// 1 lets everything through and more boosts it.
    pub treble: f32,
}

/// One lowpass that also gives what it took away, to mix some of it back.
pub(super) struct Tone {
    lowpass: f32,
    coefficient: f32,
    treble: LinearRamp,
}

impl Tone {
    pub(super) const fn new() -> Self {
        Self {
            lowpass: 0.0,
            coefficient: 0.0,
            treble: LinearRamp::new(0.0),
        }
    }

    #[control_rate]
    pub(super) fn set(&mut self, settings: &ToneSettings, sample_rate: f32, ramp_samples: u32) {
        self.coefficient = one_pole_coefficient(settings.cutoff_hz, sample_rate);
        self.treble.set_target(settings.treble, ramp_samples);
    }

    /// Level of white noise after these settings, over that before.
    pub(super) fn noise_level(settings: &ToneSettings, sample_rate: f32) -> f32 {
        let coefficient = one_pole_coefficient(settings.cutoff_hz, sample_rate);
        let treble = settings.treble;
        let low = coefficient / (2.0 - coefficient);
        // The lowpass and what it takes away share some of the sound.
        let shared = coefficient - low;
        let high = 1.0 - low - 2.0 * shared;
        F32(low + 2.0 * treble * shared + treble * treble * high)
            .sqrt()
            .as_f32()
    }

    /// Takes the settings of `other`, which moves in the same way.
    pub(super) const fn set_like(&mut self, other: &Self) {
        self.coefficient = other.coefficient;
        self.treble = other.treble;
    }

    #[inline]
    #[audio_rate]
    pub(super) fn next(&mut self, sample: f32) -> f32 {
        self.lowpass += self.coefficient * (sample - self.lowpass);
        self.lowpass + self.treble.next() * (sample - self.lowpass)
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::WhiteNoise;

    use super::*;

    #[test]
    fn a_new_treble_comes_in_steadily() {
        let mut tone = Tone::new();
        let set = |tone: &mut Tone, treble, ramp_samples| {
            let settings = ToneSettings {
                cutoff_hz: 100.0,
                treble,
            };
            tone.set(&settings, 48_000.0, ramp_samples);
        };
        set(&mut tone, 0.0, 0);
        // The fastest wave there is, which only the treble lets through.
        let level = |tone: &mut Tone, index: usize| {
            let sample = if index.is_multiple_of(2) { 1.0 } else { -1.0 };
            tone.next(sample).abs()
        };
        level(&mut tone, 0);
        set(&mut tone, 3.0, 32);
        let mut before = 0.0;
        for index in 1..=32 {
            let now = level(&mut tone, index);
            assert!((now - before).abs() < 0.15, "{index}: {before} to {now}");
            before = now;
        }
        assert!((before - 3.0).abs() < 0.1, "{before}");
    }

    #[test]
    fn it_tells_how_loud_noise_comes_out() {
        for (cutoff_hz, treble) in [(500.0, 0.0), (500.0, 0.3), (5_000.0, 1.0), (5_000.0, 3.0)] {
            let settings = ToneSettings { cutoff_hz, treble };
            let mut tone = Tone::new();
            tone.set(&settings, 48_000.0, 0);
            let mut noise = WhiteNoise::<1>::new_seeded(0, 0);
            let (mut before, mut after) = (0.0_f64, 0.0_f64);
            for _ in 0..200_000 {
                let sample = noise.render_audio().lane(0);
                let toned = tone.next(sample);
                before += f64::from(sample * sample);
                after += f64::from(toned * toned);
            }
            let measured = libm::sqrt(after / before) as f32;
            let told = Tone::noise_level(&settings, 48_000.0);
            assert!((told / measured - 1.0).abs() < 0.03, "{told} {measured}");
        }
    }
}
