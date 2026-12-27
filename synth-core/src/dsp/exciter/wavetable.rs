//! A periodic exciter that reads our own wavetables and morphs from one to the
//! next.
//!
//! Each wave is stored several times, with half the harmonics from one mip
//! level to the next, and the level that is read has no harmonic above half the
//! sample rate. So nothing folds back, and only the interpolation between the
//! samples of a table adds what is not there.
//!
//! All partials start at phase 0, which makes every wave odd about the middle
//! of its period: a table holds half of it, in 16 bits. All tables take 29 kB.

use synth_placement::{audio_rate, control_rate};

use crate::dsp::{
    exciter::{ScrapedSignal, ToneSettings, scrape::Scrape, tone::Tone},
    linear_ramp::LinearRamp,
};

include!(concat!(env!("OUT_DIR"), "/exciter_wavetables.rs"));

/// Turns of a phase that fill 32 bits.
const TURN: f32 = 4_294_967_296.0;
/// The highest note, as a share of the sample rate.
const HIGHEST_SHARE: f32 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavetableExciterSettings {
    pub frequency_hz: f32,
    /// Where in the row of waves, from 0 to 1: from glass over vowels, a narrow
    /// pulse, an organ, a near sine and a square to a saw.
    pub position: f32,
    /// Noise that comes and goes with the wave, from 0 to 1: see
    /// [`ScrapedSignal`].
    pub scrape: f32,
    /// The brightness of the wave and of its scrape.
    pub tone: ToneSettings,
}

/// The wavetable oscillator of one voice.
pub struct WavetableExciter {
    sample_rate: f32,
    /// A turn is all 32 bits.
    phase: u32,
    step: u32,
    /// In waves, from 0 to the last one.
    position: LinearRamp,
    level: usize,
    /// The level before, which fades out.
    old_level: usize,
    fade: LinearRamp,
    tone: Tone,
    scrape: Scrape,
    has_settings: bool,
}

impl WavetableExciter {
    /// Seeds the scrape for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        Self {
            sample_rate,
            phase: 0,
            step: 0,
            position: LinearRamp::new(0.0),
            level: 0,
            old_level: 0,
            fade: LinearRamp::new(1.0),
            tone: Tone::new(),
            scrape: Scrape::new_seeded(sample_rate, voice, 4),
            has_settings: false,
        }
    }

    /// Applies new settings. The frequency changes at once, without a jump of
    /// the phase; the rest moves over `ramp_samples`. The first settings always
    /// jump.
    #[control_rate]
    pub fn set(&mut self, settings: &WavetableExciterSettings, ramp_samples: u32) {
        let ramp_samples = if self.has_settings { ramp_samples } else { 0 };
        let frequency_hz = settings
            .frequency_hz
            .clamp(0.0, HIGHEST_SHARE * self.sample_rate);
        self.step = (frequency_hz / self.sample_rate * TURN) as u32;
        self.position.set_target(
            settings.position.clamp(0.0, 1.0) * (WAVES - 1) as f32,
            ramp_samples,
        );
        let level = level_for(frequency_hz, self.sample_rate);
        if !self.has_settings {
            self.level = level;
        } else if level != self.level {
            // A step from one level to the next would be heard as a tick.
            self.old_level = self.level;
            self.level = level;
            self.fade = LinearRamp::new(0.0);
            self.fade.set_target(1.0, ramp_samples);
        }
        self.has_settings = true;
        self.tone
            .set(&settings.tone, self.sample_rate, ramp_samples);
        self.scrape.set(
            settings.scrape,
            &settings.tone,
            self.sample_rate,
            ramp_samples,
        );
    }

    /// Starts the wave afresh, so that a note sounds the same each time.
    pub fn reset(&mut self) {
        self.phase = 0;
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> ScrapedSignal {
        let position = self.position.next();
        let first = (position as usize).min(WAVES - 2);
        let blend = position - first as f32;
        let mut wave = morphed(first, blend, self.level, self.phase);
        if self.fade.is_moving() {
            let old = morphed(first, blend, self.old_level, self.phase);
            wave = old + self.fade.next() * (wave - old);
        }
        self.phase = self.phase.wrapping_add(self.step);
        let scrape = self.scrape.next(wave);
        ScrapedSignal {
            wave: self.tone.next(wave),
            scrape,
        }
    }
}

/// The richest level whose harmonics all stay below half the sample rate.
fn level_for(frequency_hz: f32, sample_rate: f32) -> usize {
    let mut level = 0;
    while level < LEVELS - 1 && (HARMONICS >> level) as f32 * frequency_hz > 0.5 * sample_rate {
        level += 1;
    }
    level
}

/// The wave `blend` of the way from wave `first` to the one after it, through
/// the four samples around `phase`, as a Catmull-Rom spline.
// A call would leave the fast memory of the audio code.
#[inline(always)]
fn morphed(first: usize, blend: f32, level: usize, phase: u32) -> f32 {
    // The second half of a period is the first one backwards and upside down.
    let (half, sign) = if phase >> 31 == 0 {
        (phase, 1.0)
    } else {
        (phase.wrapping_neg(), -1.0)
    };
    let shift = 31 - LEVEL_BITS[level];
    // Of the sample before.
    let index = LEVEL_OFFSETS[level] + (half >> shift) as usize;
    let way = (half & ((1 << shift) - 1)) as f32 * (1.0 / (1_u32 << shift) as f32);
    let (low, high) = (&TABLES[first], &TABLES[first + 1]);
    let (low_gain, high_gain) = (GAINS[first] * (1.0 - blend), GAINS[first + 1] * blend);
    let read = |ahead: usize| {
        low_gain * f32::from(low[index + ahead]) + high_gain * f32::from(high[index + ahead])
    };
    let [before, here, next, after] = [read(0), read(1), read(2), read(3)];
    let slope = next - before;
    let bend = 2.0 * before - 5.0 * here + 4.0 * next - after;
    let twist = 3.0 * (here - next) + after - before;
    sign * (here + 0.5 * way * (slope + way * (bend + way * twist)))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::math::TAU;

    use super::*;

    const SETTINGS: WavetableExciterSettings = WavetableExciterSettings {
        frequency_hz: 440.0,
        position: 1.0,
        scrape: 0.0,
        // Everything passes.
        tone: ToneSettings {
            cutoff_hz: 5_000.0,
            treble: 1.0,
        },
    };

    #[test]
    fn every_wave_is_as_strong_as_a_saw() {
        for wave in 0..WAVES {
            let position = wave as f32 / (WAVES - 1) as f32;
            let samples = play(
                48_000.0,
                &WavetableExciterSettings {
                    position,
                    ..SETTINGS
                },
            );
            let power = samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32;
            let peak = samples.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
            assert!(
                (power.sqrt() - 0.577).abs() < 0.02,
                "{wave}: {}",
                power.sqrt()
            );
            assert!(peak < 3.0, "{wave}: {peak}");
        }
    }

    #[test]
    fn the_last_wave_is_a_saw() {
        let samples = play(48_000.0, &SETTINGS);
        let fundamental = level(&samples, 440.0, 48_000.0);
        for n in [2, 3, 10] {
            let partial = level(&samples, 440.0 * n as f32, 48_000.0);
            assert!((partial * n as f32 / fundamental - 1.0).abs() < 0.05, "{n}");
        }
    }

    /// What is at no harmonic below half the sample rate comes from folding or
    /// from the interpolation of the tables.
    #[test]
    fn little_of_the_waves_folds_back() {
        let mut worst = -200.0_f32;
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            // Around the limits of the levels, and between.
            for frequency_hz in [28.0, 93.0, 188.0, 370.0, 749.0, 2_003.0, 5_999.0, 11_000.0] {
                for step in 0..=2 * (WAVES - 1) {
                    let position = step as f32 / (2 * (WAVES - 1)) as f32;
                    // A whole number of periods fits the measurement, and the
                    // phases are exact.
                    let periods = (frequency_hz * PERIOD as f32 / sample_rate).round();
                    let settings = WavetableExciterSettings {
                        frequency_hz: periods * sample_rate / PERIOD as f32,
                        position,
                        ..SETTINGS
                    };
                    let folded = folded(sample_rate, &settings);
                    worst = worst.max(folded);
                    assert!(
                        folded < -50.0,
                        "{sample_rate} {frequency_hz} Hz position {position}: {folded} dB"
                    );
                }
            }
        }
        std::println!("worst folded power: {worst:.1} dB under the wave");
    }

    /// Levels differ by half their harmonics, which must not come or go at once.
    #[test]
    fn a_new_level_fades_in() {
        // Just below and above where 128 harmonics no longer fit.
        let [below, above] = [187.4, 187.6].map(|frequency_hz| WavetableExciterSettings {
            frequency_hz,
            ..SETTINGS
        });
        let started = || {
            let mut exciter = WavetableExciter::new_seeded(48_000.0, 0);
            exciter.set(&below, 0);
            for _ in 0..1_000 {
                exciter.next();
            }
            exciter
        };
        let (mut faded, mut jumped) = (started(), started());
        faded.set(&above, 32);
        assert_ne!(faded.level, faded.old_level);
        jumped.set(&above, 0);
        jumped.fade = LinearRamp::new(1.0);
        jumped.old_level = faded.old_level;
        let mut old = started();
        old.step = faded.step;
        for index in 1..=200 {
            let (now, new, before) = (faded.next().wave, jumped.next().wave, old.next().wave);
            let share = (index as f32 / 32.0).min(1.0);
            let expected = before + share * (new - before);
            assert!(
                (now - expected).abs() < 1e-3,
                "{index}: {now} for {expected}"
            );
        }
    }

    /// The samples after which every phase of the measurement repeats.
    const PERIOD: usize = 1 << 16;

    /// The power of one period of the wave that is at none of its harmonics, in
    /// dB under that of the whole wave.
    fn folded(sample_rate: f32, settings: &WavetableExciterSettings) -> f32 {
        let mut exciter = WavetableExciter::new_seeded(sample_rate, 0);
        exciter.set(settings, 0);
        let mut left: Vec<f64> = (0..PERIOD)
            .map(|_| f64::from(exciter.next().wave))
            .collect();
        let whole = left.iter().map(|x| x * x).sum::<f64>() / PERIOD as f64;
        // Take out the harmonics that belong there.
        let turns = f64::from(exciter.step) / f64::from(TURN);
        for n in 1..=HARMONICS {
            if n as f64 * turns >= 0.5 {
                break;
            }
            let step = core::f64::consts::TAU * n as f64 * turns;
            let (mut real, mut imaginary) = (0.0, 0.0);
            let turn = (libm::cos(step), libm::sin(step));
            let mut phasor = (1.0, 0.0);
            for sample in &left {
                real += sample * phasor.0;
                imaginary += sample * phasor.1;
                phasor = rotate(phasor, turn);
            }
            let scale = 2.0 / PERIOD as f64;
            let mut phasor = (1.0, 0.0);
            for sample in &mut left {
                *sample -= scale * (real * phasor.0 + imaginary * phasor.1);
                phasor = rotate(phasor, turn);
            }
        }
        let power = left.iter().map(|x| x * x).sum::<f64>() / PERIOD as f64;
        (10.0 * libm::log10(power.max(1e-20) / whole)) as f32
    }

    fn rotate((x, y): (f64, f64), (cos, sin): (f64, f64)) -> (f64, f64) {
        (x * cos - y * sin, x * sin + y * cos)
    }

    /// Amplitude of the wave at `hz`.
    fn level(samples: &[f32], hz: f32, sample_rate: f32) -> f32 {
        let step = TAU * hz / sample_rate;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            let phase = f64::from(step) * index as f64;
            real += f64::from(*sample) * libm::cos(phase);
            imaginary += f64::from(*sample) * libm::sin(phase);
        }
        (2.0 * libm::hypot(real, imaginary) / samples.len() as f64) as f32
    }

    /// One second.
    fn play(sample_rate: f32, settings: &WavetableExciterSettings) -> Vec<f32> {
        let mut exciter = WavetableExciter::new_seeded(sample_rate, 0);
        exciter.set(settings, 0);
        let mut samples = vec![0.0; sample_rate as usize];
        for sample in &mut samples {
            *sample = exciter.next().wave;
        }
        samples
    }
}
