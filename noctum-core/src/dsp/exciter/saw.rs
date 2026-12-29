//! A periodic exciter: a saw that morphs to a triangle, with the scrape of a bow.
//!
//! Taking a shifted copy away from the wave makes a pulse of the saw and a
//! trapezoid of the triangle. The partials that fit the shift a whole number of
//! times are missing then.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        WhiteNoise,
        exciter::{REFERENCE_SAMPLE_RATE, ScrapedSignal, ToneSettings, tone::Tone},
        linear_ramp::LinearRamp,
        oscillator::{
            analog_oscillator::{polyblamp2_triangle, sanitize_frequency},
            blep::{DEFAULT_BANDLIMITING_METHOD, blep_saw},
        },
    },
    math::{F32, TAU, WideF32, vector::Vectorised},
};

/// Brings the scrape to the level of the wave.
const SCRAPE_GAIN: f32 = 2.0;
/// Most that a narrow pulse is raised to be as strong as the wave alone.
const MOST_PULSE_GAIN: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SawExciterSettings {
    pub frequency_hz: f32,
    /// 0 is a saw, 1 a triangle.
    pub shape: f32,
    /// How much of a copy of the wave is taken away from it, from 0 to 1.
    pub pulse: f32,
    /// How far ahead that copy is, in periods: the width of the pulse.
    pub width: f32,
    pub tone: ToneSettings,
    /// Noise that comes and goes with the wave, from 0 to 1: see
    /// [`ScrapedSignal`].
    pub scrape: f32,
}

pub struct SawExciter {
    sample_rate: f32,
    /// Where the wave is in its period, from 0 to 1, and how far a sample takes it.
    phase: Vectorised<WideF32, 1>,
    step: Vectorised<WideF32, 1>,
    shape: LinearRamp,
    pulse: LinearRamp,
    width: LinearRamp,
    pulse_gain: LinearRamp,
    tone: Tone,
    noise: WhiteNoise<1>,
    scrape: LinearRamp,
    scrape_tone: Tone,
    noise_gain: f32,
    has_settings: bool,
}

impl SawExciter {
    /// Seeds the scrape for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        Self {
            sample_rate,
            phase: Vectorised::ZERO,
            step: Vectorised::ZERO,
            shape: LinearRamp::new(0.0),
            pulse: LinearRamp::new(0.0),
            width: LinearRamp::new(0.5),
            pulse_gain: LinearRamp::new(1.0),
            tone: Tone::new(),
            noise: WhiteNoise::new_seeded(voice, 1),
            scrape: LinearRamp::new(0.0),
            scrape_tone: Tone::new(),
            // It spreads up to half the sample rate.
            noise_gain: SCRAPE_GAIN * F32(sample_rate / REFERENCE_SAMPLE_RATE).sqrt().as_f32(),
            has_settings: false,
        }
    }

    /// Applies new settings; all but the frequency and the corner move over `ramp_samples`. The first
    /// settings always jump.
    #[control_rate]
    pub fn set(&mut self, settings: &SawExciterSettings, ramp_samples: u32) {
        let ramp_samples = if self.has_settings { ramp_samples } else { 0 };
        self.has_settings = true;
        self.shape.set_target(settings.shape, ramp_samples);
        self.scrape.set_target(settings.scrape, ramp_samples);
        if settings.pulse > 0.0 || self.has_pulse() {
            self.pulse.set_target(settings.pulse, ramp_samples);
            self.width.set_target(settings.width, ramp_samples);
            self.pulse_gain
                .set_target(pulse_gain(settings), ramp_samples);
        }
        self.tone
            .set(&settings.tone, self.sample_rate, ramp_samples);
        self.scrape_tone.set_like(&self.tone);
        let frequency = Vectorised::splat(settings.frequency_hz);
        self.step = sanitize_frequency(frequency, self.sample_rate)
            * Vectorised::splat(1.0 / self.sample_rate);
    }

    #[inline]
    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> ScrapedSignal {
        let phase = self.phase;
        self.phase = (phase + self.step).wrap01();
        let mut wave = blep_saw(phase, self.step, DEFAULT_BANDLIMITING_METHOD).lane(0);
        let shape = self.shape.next().clamp(0.0, 1.0);
        if shape > 0.0 {
            wave += (polyblamp2_triangle(phase, self.step).lane(0) - wave) * shape;
        }
        let noise = self.noise_gain * self.noise.render_audio().lane(0);
        let scrape = self.scrape.next() * wave.abs() * noise;
        if self.has_pulse() {
            wave = self.pulsed(wave, phase);
        }
        ScrapedSignal {
            wave: self.tone.next(wave),
            scrape: self.scrape_tone.next(scrape),
        }
    }

    #[inline(always)]
    fn has_pulse(&self) -> bool {
        self.pulse.value() > 0.0 || self.pulse.is_moving()
    }

    /// `wave`, which is at `phase`, less its copy. Out of line, so that a wave
    /// without one costs nothing more.
    #[inline(never)]
    #[audio_rate]
    fn pulsed(&mut self, wave: f32, phase: Vectorised<WideF32, 1>) -> f32 {
        let ahead = (phase + Vectorised::splat(self.width.next())).wrap01();
        let shape = self.shape.value();
        let mut copy = 0.0;
        if shape < 1.0 {
            let saw = blep_saw(ahead, self.step, DEFAULT_BANDLIMITING_METHOD);
            copy += (1.0 - shape) * saw.lane(0);
        }
        if shape > 0.0 {
            copy += shape * polyblamp2_triangle(ahead, self.step).lane(0);
        }
        self.pulse_gain.next() * (wave - self.pulse.next() * copy)
    }
}

/// Brings the wave less its copy to the power that it has alone.
#[control_rate]
fn pulse_gain(settings: &SawExciterSettings) -> f32 {
    let SawExciterSettings {
        shape,
        pulse,
        width,
        ..
    } = *settings;
    // How alike the wave and its copy are: 1 is the same, -1 upside down.
    let saw = 1.0 - 6.0 * width * (1.0 - width);
    let triangle = F32(TAU * (0.25 - width)).sin().as_f32();
    let alike = saw + shape * (triangle - saw);
    let power = 1.0 + pulse * (pulse - 2.0 * alike);
    1.0 / F32(power.max(1.0 / (MOST_PULSE_GAIN * MOST_PULSE_GAIN)))
        .sqrt()
        .as_f32()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;
    use crate::dsp::BandlimitingMethod;

    /// A plain saw that passes the tone as it is.
    const SETTINGS: SawExciterSettings = SawExciterSettings {
        frequency_hz: 100.0,
        shape: 0.0,
        pulse: 0.0,
        width: 0.5,
        tone: ToneSettings {
            cutoff_hz: 5_000.0,
            treble: 1.0,
        },
        scrape: 0.0,
    };

    #[test]
    fn the_width_decides_which_partials_a_pulse_lacks() {
        for (shape, width, missing) in [
            (0.0, 0.5, [2, 4, 6]),
            (0.0, 0.25, [4, 8, 12]),
            (1.0, 1.0 / 3.0, [3, 9, 15]),
        ] {
            let settings = SawExciterSettings {
                shape,
                pulse: 1.0,
                width,
                ..SETTINGS
            };
            let samples = play(48_000.0, &settings);
            let first = level(&samples, 100.0, 48_000.0);
            for partial in missing {
                let left = level(&samples, 100.0 * partial as f32, 48_000.0);
                assert!(left < 0.003 * first, "{width} {partial}: {left} {first}");
            }
        }
    }

    #[test]
    fn a_pulse_is_about_as_strong_as_the_wave() {
        for shape in [0.0, 0.5, 1.0] {
            let power = |pulse, width| {
                let settings = SawExciterSettings {
                    shape,
                    pulse,
                    width,
                    ..SETTINGS
                };
                let samples = play(48_000.0, &settings);
                samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32
            };
            let alone = power(0.0, 0.5);
            for (pulse, width) in [(0.3, 0.5), (1.0, 0.5), (1.0, 0.25), (1.0, 0.1)] {
                let decibels = 10.0 * libm::log10f(power(pulse, width) / alone);
                // The triangle has least of what is left of a narrow one.
                assert!(
                    (-4.5..1.0).contains(&decibels),
                    "{shape} {pulse} {width}: {decibels} dB"
                );
            }
        }
    }

    /// What is at no harmonic folded back.
    #[test]
    fn a_pulse_folds_back_little_more_than_the_wave() {
        // PolyBLEP corrects less of each edge, and a narrow pulse, whose two
        // edges are close, shows more of it.
        let most_more = match DEFAULT_BANDLIMITING_METHOD {
            BandlimitingMethod::Blep => 7.0,
            BandlimitingMethod::PolyBlep => 9.0,
        };
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            for frequency_hz in [431.0, 997.0, 2_003.0] {
                let folded = |pulse, width| {
                    let settings = SawExciterSettings {
                        frequency_hz,
                        pulse,
                        width,
                        ..SETTINGS
                    };
                    let samples = play(sample_rate, &settings);
                    let count = samples.len() as f64;
                    let whole = samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / count;
                    let harmonics: f64 = (1..)
                        .map(|n| frequency_hz * n as f32)
                        .take_while(|hertz| *hertz < 0.5 * sample_rate)
                        .map(|hertz| f64::from(level(&samples, hertz, sample_rate)).powi(2) / 2.0)
                        .sum();
                    10.0 * libm::log10((whole - harmonics).max(1e-12) / whole)
                };
                let alone = folded(0.0, 0.5);
                for width in [0.5, 0.2, 0.06] {
                    let pulse = folded(1.0, width);
                    assert!(
                        pulse < alone + most_more,
                        "{sample_rate} {frequency_hz} Hz {width}: {pulse} {alone} dB"
                    );
                }
            }
        }
    }

    /// Amplitude at `hertz`.
    fn level(samples: &[f32], hertz: f32, sample_rate: f32) -> f32 {
        let step = core::f64::consts::TAU * f64::from(hertz) / f64::from(sample_rate);
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            real += f64::from(*sample) * libm::cos(step * index as f64);
            imaginary += f64::from(*sample) * libm::sin(step * index as f64);
        }
        (2.0 * libm::hypot(real, imaginary) / samples.len() as f64) as f32
    }

    /// One second, after the tone has settled.
    fn play(sample_rate: f32, settings: &SawExciterSettings) -> Vec<f32> {
        let mut saw = SawExciter::new_seeded(sample_rate, 0);
        saw.set(settings, 0);
        for _ in 0..1_000 {
            saw.next();
        }
        (0..sample_rate as usize).map(|_| saw.next().wave).collect()
    }

    #[test]
    fn a_scrape_comes_and_goes_with_the_wave() {
        let settings = SawExciterSettings {
            frequency_hz: 100.0,
            scrape: 1.0,
            ..SETTINGS
        };
        let powers = [0.0, 1.0].map(|scrape| {
            let mut saw = SawExciter::new_seeded(48_000.0, 0);
            saw.set(&SawExciterSettings { scrape, ..settings }, 0);
            let (mut near_zero, mut near_peak) = (0.0_f32, 0.0_f32);
            for _ in 0..48_000 {
                let ScrapedSignal { wave, scrape } = saw.next();
                if wave.abs() < 0.2 {
                    near_zero = near_zero.max(scrape.abs());
                } else if wave.abs() > 0.8 {
                    near_peak = near_peak.max(scrape.abs());
                }
            }
            (near_zero, near_peak)
        });
        assert_eq!(powers[0], (0.0, 0.0));
        let (near_zero, near_peak) = powers[1];
        assert!(near_peak > 0.5, "{near_peak}");
        assert!(near_zero < 0.5 * near_peak, "{near_zero} {near_peak}");
    }
}
