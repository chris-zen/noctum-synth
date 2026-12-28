//! A periodic exciter that adds up sines, one for each partial, which may
//! stretch apart as those of a stiff string do.
//!
//! A partial is a recursive oscillator, the coupled form of Gordon and Smith:
//! `x -= e y; y += e x` with `e = 2 sin(w / 2)`. It keeps `x² + y² - e x y`,
//! so its level is exact, and a new frequency goes on from where the wave is.
//! Rounding and a new frequency move that sum a little, which each control
//! update puts right.
//!
//! The spectrum is that of a saw, weighed partial by partial with the response
//! of the other exciters' tone. Partials near half the sample rate fade out, so
//! nothing folds back. The sines are computed a few samples ahead, a group of
//! partials at a time, which the processor does several times faster than one
//! sample at a time.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::exciter::{ScrapedSignal, ToneSettings, scrape::Scrape},
    math::{F32, PI},
};

/// Most partials. A low note ends there: 1.1 kHz for one of 41 Hz. More of
/// them cost more than the Daisy has for an exciter.
const PARTIALS: usize = 28;
/// Partials computed side by side.
const GROUP: usize = 4;
/// Samples computed ahead.
const RUN: usize = 8;
/// The highest partial of note, and the share of the sample rate it stays
/// below at a low rate. Partials fade out over the last tenth below it.
const HIGHEST_HZ: f32 = 20_000.0;
const HIGHEST_SHARE: f32 = 0.45;
/// How much stronger the partials that a balance leaves get at most.
const BALANCE_BOOST: f32 = 0.5;
/// Amplitude of the first partial: a saw from -1 to 1 has `2 / (π n)`.
const LEVEL: f32 = 2.0 / PI;
/// Level of each partial of a saw.
const SAW: [f32; PARTIALS] = {
    let mut levels = [0.0; PARTIALS];
    let mut index = 0;
    while index < PARTIALS {
        levels[index] = LEVEL / (index + 1) as f32;
        index += 1;
    }
    levels
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdditiveExciterSettings {
    /// Frequency of the first partial.
    pub frequency_hz: f32,
    /// How far the partials stretch apart, as the `B` of a stiff string:
    /// partial `n` is at `n sqrt((1 + B n²) / (1 + B))` times the first one. 0
    /// is harmonic.
    pub inharmonicity: f32,
    /// How many partials there are, from 1 to [`AdditiveExciter::PARTIALS`]. The
    /// last one of a number that is not whole is as much weaker.
    pub partials: f32,
    /// From -1 to 1: below 0 the even partials fall away, above it the odd ones
    /// but the first, and those that stay get a little stronger.
    pub balance: f32,
    /// Noise that comes and goes with the wave, from 0 to 1: see
    /// [`ScrapedSignal`].
    pub scrape: f32,
    /// The brightness of the partials and of the scrape.
    pub tone: ToneSettings,
}

/// The sines of one voice.
pub struct AdditiveExciter {
    sample_rate: f32,
    settings: AdditiveExciterSettings,
    /// The oscillator of each partial and its `e`.
    x: [f32; PARTIALS],
    y: [f32; PARTIALS],
    coefficient: [f32; PARTIALS],
    /// Level of each partial, where it goes and by how much each run.
    amplitude: [f32; PARTIALS],
    target: [f32; PARTIALS],
    step: [f32; PARTIALS],
    /// Runs until the amplitudes are at their targets.
    ramp_runs: u32,
    /// Partials below the highest frequency, and those that still sound.
    audible: usize,
    sounding: usize,
    run: [f32; RUN],
    /// Next sample of `run`.
    next: usize,
    scrape: Scrape,
    has_settings: bool,
}

impl AdditiveExciter {
    /// The most there are.
    pub const PARTIALS: usize = PARTIALS;

    /// Seeds the scrape for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        Self {
            sample_rate,
            settings: AdditiveExciterSettings {
                frequency_hz: 0.0,
                inharmonicity: 0.0,
                partials: PARTIALS as f32,
                balance: 0.0,
                scrape: 0.0,
                tone: ToneSettings {
                    cutoff_hz: 0.0,
                    treble: 0.0,
                },
            },
            x: [1.0; PARTIALS],
            y: [0.0; PARTIALS],
            coefficient: [0.0; PARTIALS],
            amplitude: [0.0; PARTIALS],
            target: [0.0; PARTIALS],
            step: [0.0; PARTIALS],
            ramp_runs: 0,
            audible: 0,
            sounding: 0,
            run: [0.0; RUN],
            next: RUN,
            scrape: Scrape::new_seeded(sample_rate, voice, 5),
            has_settings: false,
        }
    }

    /// Applies new settings. The frequencies change at once, without a jump of
    /// a phase; the levels of the partials move over `ramp_samples`, in steps
    /// of 8 samples. The first settings always jump.
    #[control_rate]
    pub fn set(&mut self, settings: &AdditiveExciterSettings, ramp_samples: u32) {
        let ramp_samples = if self.has_settings { ramp_samples } else { 0 };
        self.scrape.set(
            settings.scrape,
            &settings.tone,
            self.sample_rate,
            ramp_samples,
        );
        if !self.has_settings || *settings != self.settings {
            self.has_settings = true;
            self.settings = *settings;
            self.tune(ramp_samples);
        } else {
            self.keep_levels();
        }
    }

    /// Starts every partial afresh, so that a note sounds the same each time.
    pub fn reset(&mut self) {
        self.x = [1.0; PARTIALS];
        self.y = [0.0; PARTIALS];
        self.next = RUN;
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> ScrapedSignal {
        if self.next >= RUN {
            self.render_run();
        }
        let wave = self.run[self.next];
        self.next += 1;
        ScrapedSignal {
            wave,
            scrape: self.scrape.next(wave),
        }
    }

    /// Computes the frequency and the level of every partial.
    #[inline(never)]
    #[control_rate]
    fn tune(&mut self, ramp_samples: u32) {
        let AdditiveExciterSettings {
            frequency_hz,
            inharmonicity,
            partials,
            balance,
            tone,
            ..
        } = self.settings;
        let [odd, even] = balance_gains(balance);
        let highest = HIGHEST_HZ.min(HIGHEST_SHARE * self.sample_rate);
        let frequency_hz = frequency_hz.clamp(0.0, highest);
        let stretch = inharmonicity.max(0.0);
        let to_first = 1.0 / F32(1.0 + stretch).sqrt().as_f32();
        let per_hertz = PI / self.sample_rate;
        let per_cutoff = 1.0 / tone.cutoff_hz.max(1.0);
        let fade = 10.0 / highest;
        let runs = ramp_samples.div_ceil(RUN as u32);
        let per_run = 1.0 / runs.max(1) as f32;
        // Half the angle that the first partial turns in a sample, and its
        // cosine and sine. Harmonic partials are multiples of it.
        let first = per_hertz * frequency_hz;
        let turn = Phasor::at(first);
        let mut phasor = turn;
        let mut audible = 0;
        while audible < PARTIALS {
            let number = (audible + 1) as f32;
            let ratio = if stretch > 0.0 {
                number * to_first * F32(1.0 + stretch * number * number).sqrt().as_f32()
            } else {
                number
            };
            let hertz = ratio * frequency_hz;
            // The first one is the note and does not fade.
            let room = if audible == 0 {
                1.0
            } else {
                ((highest - hertz) * fade).min(1.0)
            };
            let share = (partials - audible as f32).min(1.0);
            if room <= 0.0 || (share <= 0.0 && audible > 0) {
                break;
            }
            let weight = match audible {
                0 => 1.0,
                index if index % 2 == 0 => share * odd,
                _ => share * even,
            };
            let half = if stretch > 0.0 {
                Phasor::at(ratio * first)
            } else {
                phasor
            };
            phasor = phasor.turned(turn);
            self.coefficient[audible] = 2.0 * half.sin;
            // The response of a lowpass that opens into a treble boost.
            let above = hertz * per_cutoff;
            let boosted = tone.treble * above;
            let top = 1.0 + boosted * boosted;
            let response = top * inverse_root(top * (1.0 + above * above));
            // The oscillator swings wider the higher it is, by 1 over the
            // cosine.
            let target = SAW[audible] * room * weight * response * half.cos;
            self.target[audible] = target;
            self.step[audible] = (target - self.amplitude[audible]) * per_run;
            // The new coefficient moves the sum that sets the level.
            self.keep_level(audible);
            audible += 1;
        }
        // Those that are too high now fade out as they were.
        for index in audible..self.sounding {
            self.target[index] = 0.0;
            self.step[index] = -self.amplitude[index] * per_run;
            self.keep_level(index);
        }
        self.audible = audible;
        self.sounding = self.sounding.max(audible);
        self.ramp_runs = runs;
        if runs == 0 {
            self.arrive();
        }
    }

    /// Puts the levels at their targets at once.
    fn arrive(&mut self) {
        self.amplitude = self.target;
        self.step = [0.0; PARTIALS];
        self.sounding = self.audible;
    }

    /// Brings the levels of all oscillators that sound back to what they were.
    #[inline(never)]
    #[control_rate]
    fn keep_levels(&mut self) {
        for index in 0..self.sounding {
            self.keep_level(index);
        }
    }

    /// Brings `x² + y² - e x y` of one oscillator back to 1.
    #[inline(always)]
    fn keep_level(&mut self, index: usize) {
        let (x, y) = (self.x[index], self.y[index]);
        let sum = x * x + y * y - self.coefficient[index] * x * y;
        // One step of Newton's method. What a new frequency moved further is
        // right after a few updates.
        let gain = if sum < 2.0 {
            1.5 - 0.5 * sum
        } else {
            inverse_root(sum)
        };
        self.x[index] = x * gain;
        self.y[index] = y * gain;
    }

    /// Computes the next [`RUN`] samples.
    #[inline(never)]
    #[audio_rate]
    fn render_run(&mut self) {
        let groups = self.sounding.div_ceil(GROUP);
        // The levels move between runs, not within them.
        if self.ramp_runs > 0 {
            self.ramp_runs -= 1;
            if self.ramp_runs == 0 {
                self.amplitude = self.target;
                self.step = [0.0; PARTIALS];
            } else {
                let moving = self.amplitude.iter_mut().zip(&self.step);
                for (amplitude, step) in moving.take(groups * GROUP) {
                    *amplitude += step;
                }
            }
        }
        let mut run = [0.0; RUN];
        let states = self
            .x
            .as_chunks_mut::<GROUP>()
            .0
            .iter_mut()
            .zip(self.y.as_chunks_mut::<GROUP>().0)
            .zip(self.amplitude.as_chunks::<GROUP>().0)
            .zip(self.coefficient.as_chunks::<GROUP>().0);
        for (((x_of, y_of), amplitude), coefficient) in states.take(groups) {
            let (mut x, mut y) = (*x_of, *y_of);
            let (amplitude, coefficient) = (*amplitude, *coefficient);
            for sample in &mut run {
                for lane in 0..GROUP {
                    x[lane] -= coefficient[lane] * y[lane];
                    y[lane] += coefficient[lane] * x[lane];
                    *sample += amplitude[lane] * y[lane];
                }
            }
            (*x_of, *y_of) = (x, y);
        }
        if self.ramp_runs == 0 {
            self.sounding = self.audible;
        }
        self.run = run;
        self.next = 0;
    }
}

/// Gains of the odd partials above the first and of the even ones.
fn balance_gains(balance: f32) -> [f32; 2] {
    let balance = balance.clamp(-1.0, 1.0);
    let (falls, stays) = (1.0 - balance.abs(), 1.0 + BALANCE_BOOST * balance.abs());
    if balance > 0.0 {
        [falls, stays]
    } else {
        [stays, falls]
    }
}

/// An angle as its cosine and sine.
#[derive(Clone, Copy)]
struct Phasor {
    cos: f32,
    sin: f32,
}

impl Phasor {
    /// `angle` is from 0 to half of π.
    #[inline]
    fn at(angle: f32) -> Self {
        let sin = sine(angle);
        let cos = F32((1.0 - sin * sin).max(0.0)).sqrt().as_f32();
        Self { cos, sin }
    }

    #[inline]
    fn turned(self, by: Self) -> Self {
        Self {
            cos: self.cos * by.cos - self.sin * by.sin,
            sin: self.sin * by.cos + self.cos * by.sin,
        }
    }
}

const _: () = assert!(PARTIALS.is_multiple_of(GROUP));

/// `1 / sqrt(x)` of a positive number, to within 0.2%: a level does not need
/// more, and a square root and a division take several times as long.
#[inline]
fn inverse_root(x: f32) -> f32 {
    let guess = f32::from_bits(0x5f37_59df_u32.wrapping_sub(x.to_bits() >> 1));
    guess * (1.5 - 0.5 * x * guess * guess)
}

/// The sine of an angle in radians from 0 to half of π, to within 4e-6, and
/// that close in proportion for a small one.
#[inline]
fn sine(angle: f32) -> f32 {
    let square = angle * angle;
    // Multiplied by the inverses: a division takes many times as long.
    const SIXTH: f32 = 1.0 / 6.0;
    const TWENTIETH: f32 = 1.0 / 20.0;
    const FORTY_SECOND: f32 = 1.0 / 42.0;
    const SEVENTY_SECOND: f32 = 1.0 / 72.0;
    let ninth = 1.0 - square * SEVENTY_SECOND;
    let seventh = 1.0 - square * FORTY_SECOND * ninth;
    let fifth = 1.0 - square * TWENTIETH * seventh;
    angle * (1.0 - square * SIXTH * fifth)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use super::*;

    const SETTINGS: AdditiveExciterSettings = AdditiveExciterSettings {
        frequency_hz: 440.0,
        inharmonicity: 0.0,
        partials: PARTIALS as f32,
        balance: 0.0,
        scrape: 0.0,
        // Everything passes.
        tone: ToneSettings {
            cutoff_hz: 5_000.0,
            treble: 1.0,
        },
    };

    #[test]
    fn the_sine_is_close() {
        for step in 0..=15_000 {
            let angle = step as f32 / 10_000.0;
            let error = sine(angle) - libm::sinf(angle);
            assert!(error.abs() < 5e-6, "{angle}: {error}");
        }
    }

    #[test]
    fn the_partials_of_a_saw_are_at_their_levels() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            let samples = play(sample_rate, &SETTINGS);
            for n in [1, 2, 3, 10, 27] {
                let measured = level(&samples, 440.0 * n as f32, sample_rate);
                let expected = LEVEL / n as f32;
                assert!(
                    (measured / expected - 1.0).abs() < 0.01,
                    "{sample_rate} partial {n}: {measured} for {expected}"
                );
            }
        }
    }

    /// The partials of a stiff string, and none where they would be without.
    #[test]
    fn partials_stretch_apart() {
        let settings = AdditiveExciterSettings {
            inharmonicity: 0.01,
            ..SETTINGS
        };
        let samples = play(48_000.0, &settings);
        assert!((level(&samples, 440.0, 48_000.0) - LEVEL).abs() < 0.01);
        let tenth = 4_400.0 * (2.0_f32 / 1.01).sqrt();
        assert!((level(&samples, tenth, 48_000.0) - LEVEL / 10.0).abs() < 0.005);
        assert!(level(&samples, 4_400.0, 48_000.0) < 0.005);
    }

    #[test]
    fn there_are_as_many_partials_as_asked_and_the_balance_takes_every_other_one() {
        let levels = |partials, balance| {
            let settings = AdditiveExciterSettings {
                partials,
                balance,
                ..SETTINGS
            };
            let samples = play(48_000.0, &settings);
            [1, 2, 3, 4, 5, 6].map(|n| {
                let level = level(&samples, 440.0 * n as f32, 48_000.0);
                level * n as f32 / LEVEL
            })
        };
        let close = |levels: [f32; 6], expected: [f32; 6]| {
            let is_close = levels
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 0.02);
            assert!(is_close, "{levels:?} for {expected:?}");
        };
        close(levels(1.0, 0.0), [1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        close(levels(4.5, 0.0), [1.0, 1.0, 1.0, 1.0, 0.5, 0.0]);
        close(levels(28.0, -1.0), [1.0, 0.0, 1.5, 0.0, 1.5, 0.0]);
        close(levels(28.0, 1.0), [1.0, 1.5, 0.0, 1.5, 0.0, 1.5]);
        close(levels(28.0, 0.5), [1.0, 1.25, 0.5, 1.25, 0.5, 1.25]);
    }

    #[test]
    fn a_darker_tone_takes_from_the_high_partials_as_a_lowpass_does() {
        let settings = AdditiveExciterSettings {
            tone: ToneSettings {
                cutoff_hz: 1_320.0,
                treble: 0.0,
            },
            ..SETTINGS
        };
        let samples = play(48_000.0, &settings);
        let third = level(&samples, 1_320.0, 48_000.0) / (LEVEL / 3.0);
        assert!(
            (third - core::f32::consts::FRAC_1_SQRT_2).abs() < 0.01,
            "{third}"
        );
    }

    /// What is at none of the partials below the highest frequency has folded
    /// back.
    #[test]
    fn nothing_folds_back() {
        let mut worst = -200.0_f32;
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            for frequency_hz in [93.0, 749.0, 2_003.0, 5_999.0, 11_000.0] {
                for inharmonicity in [0.0, 0.002, 0.02] {
                    let settings = AdditiveExciterSettings {
                        frequency_hz,
                        inharmonicity,
                        ..SETTINGS
                    };
                    let folded = folded(sample_rate, &settings);
                    worst = worst.max(folded);
                    assert!(
                        folded < -70.0,
                        "{sample_rate} {frequency_hz} Hz B {inharmonicity}: {folded} dB"
                    );
                }
            }
        }
        std::println!("worst folded power: {worst:.1} dB under the wave");
    }

    /// A glide moves every frequency at each control update.
    #[test]
    fn the_levels_stay_exact_after_long_glides() {
        let mut exciter = AdditiveExciter::new_seeded(48_000.0, 0);
        let at = |frequency_hz| AdditiveExciterSettings {
            frequency_hz,
            ..SETTINGS
        };
        for update in 0..20_000 {
            let octaves = 4.0 * (update as f32 * 0.013).sin();
            exciter.set(&at(440.0 * octaves.exp2()), 32);
            for _ in 0..32 {
                let wave = exciter.next().wave;
                assert!(wave.abs() < 2.0, "{update}: {wave}");
            }
        }
        // The control updates that follow put the last of it right.
        for _ in 0..8 {
            exciter.set(&at(440.0), 32);
            for _ in 0..32 {
                exciter.next();
            }
        }
        let samples: Vec<f32> = (0..48_000).map(|_| exciter.next().wave).collect();
        for n in [1, 10, 27] {
            let measured = level(&samples, 440.0 * n as f32, 48_000.0);
            assert!(
                (measured * n as f32 / LEVEL - 1.0).abs() < 0.01,
                "{n}: {measured}"
            );
        }
    }

    /// Levels that move over 32 samples go there in four equal steps.
    #[test]
    fn new_levels_come_in_steadily() {
        let at_100 = AdditiveExciterSettings {
            frequency_hz: 100.0,
            ..SETTINGS
        };
        let dark = AdditiveExciterSettings {
            tone: ToneSettings {
                cutoff_hz: 100.0,
                treble: 0.0,
            },
            ..at_100
        };
        let settled = |settings| {
            let mut exciter = AdditiveExciter::new_seeded(48_000.0, 0);
            exciter.set(settings, 0);
            for _ in 0..512 {
                exciter.next();
            }
            exciter
        };
        let (mut moving, mut old, mut new) = (settled(&dark), settled(&dark), settled(&at_100));
        moving.set(&at_100, 32);
        for index in 0..48 {
            let share = ((index / RUN + 1) as f32 / 4.0).min(1.0);
            let (from, to) = (old.next().wave, new.next().wave);
            let expected = from + share * (to - from);
            let wave = moving.next().wave;
            assert!(
                (wave - expected).abs() < 0.005,
                "{index}: {wave} for {expected}"
            );
        }
    }

    /// The power of the wave that is at none of its partials, in dB under that
    /// of the whole wave, seen through a window of Blackman and Harris.
    fn folded(sample_rate: f32, settings: &AdditiveExciterSettings) -> f32 {
        const LEN: usize = 1 << 14;
        let samples = {
            let mut exciter = AdditiveExciter::new_seeded(sample_rate, 0);
            exciter.set(settings, 0);
            (0..LEN).map(|_| exciter.next().wave).collect::<Vec<_>>()
        };
        let stretch = settings.inharmonicity;
        let partials: Vec<f64> = (1..=PARTIALS)
            .map(|n| {
                let n = n as f32;
                n * ((1.0 + stretch * n * n) / (1.0 + stretch)).sqrt() * settings.frequency_hz
            })
            .filter(|hz| *hz < HIGHEST_HZ.min(HIGHEST_SHARE * sample_rate))
            .map(f64::from)
            .collect();
        let bin_hz = f64::from(sample_rate) / LEN as f64;
        let window = |index: usize| {
            let turn = core::f64::consts::TAU * index as f64 / LEN as f64;
            0.358_75 - 0.488_29 * libm::cos(turn) + 0.141_28 * libm::cos(2.0 * turn)
                - 0.011_68 * libm::cos(3.0 * turn)
        };
        let (mut whole, mut outside) = (0.0, 0.0);
        let windowed: Vec<f64> = samples
            .iter()
            .enumerate()
            .map(|(index, x)| f64::from(*x) * window(index))
            .collect();
        for bin in 0..LEN / 2 {
            let step = core::f64::consts::TAU * bin as f64 / LEN as f64;
            let turn = (libm::cos(step), libm::sin(step));
            let mut phasor = (1.0, 0.0);
            let (mut real, mut imaginary) = (0.0, 0.0);
            for sample in &windowed {
                real += sample * phasor.0;
                imaginary += sample * phasor.1;
                phasor = (
                    phasor.0 * turn.0 - phasor.1 * turn.1,
                    phasor.0 * turn.1 + phasor.1 * turn.0,
                );
            }
            let power = real * real + imaginary * imaginary;
            whole += power;
            let hz = bin as f64 * bin_hz;
            // The window smears a partial over four bins either way.
            if partials
                .iter()
                .all(|partial| (hz - partial).abs() > 5.0 * bin_hz)
            {
                outside += power;
            }
        }
        (10.0 * libm::log10(f64::max(outside, 1e-30) / whole)) as f32
    }

    /// Amplitude of the wave at `hz`, through a Hann window.
    fn level(samples: &[f32], hz: f32, sample_rate: f32) -> f32 {
        let step = core::f64::consts::TAU * f64::from(hz) / f64::from(sample_rate);
        let window = core::f64::consts::TAU / samples.len() as f64;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            let weight = 1.0 - libm::cos(window * index as f64);
            real += weight * f64::from(*sample) * libm::cos(step * index as f64);
            imaginary += weight * f64::from(*sample) * libm::sin(step * index as f64);
        }
        (2.0 * libm::hypot(real, imaginary) / samples.len() as f64) as f32
    }

    /// One second.
    fn play(sample_rate: f32, settings: &AdditiveExciterSettings) -> Vec<f32> {
        let mut exciter = AdditiveExciter::new_seeded(sample_rate, 0);
        exciter.set(settings, 0);
        let mut samples = vec![0.0; sample_rate as usize];
        for sample in &mut samples {
            *sample = exciter.next().wave;
        }
        samples
    }
}
