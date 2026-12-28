//! A periodic exciter of two sine operators, one of which modulates the phase
//! of the other, after Chowning.
//!
//! The wave is `sin(c + I sin(m))`. It has partials at `carrier + n modulator`
//! for every whole `n`, and about `I + 1` of them on each side are strong. A
//! whole ratio of the two frequencies gives a harmonic sound, another one bells
//! and clangs. The modulator may also modulate itself, after Tomisawa, with the
//! mean of its last two samples: its sine then leans over towards a saw, which
//! fills the spectrum up.
//!
//! Partials above half the sample rate would fold back among the others. The
//! index is therefore held down where they would reach there, which dulls high
//! notes and high ratios instead.
//!
//! The strength of each partial rises and falls as the index grows, as Bessel
//! functions do, so a higher index is not always a brighter sound at a given
//! frequency. A lowpass after the operators gives a steady brightness.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        exciter::{ScrapedSignal, ToneSettings, scrape::Scrape, tone::Tone},
        linear_ramp::LinearRamp,
    },
    math::TAU,
};

/// The highest partial of note, and the share of the sample rate it stays
/// below at a low rate, which leaves less room above it to fold back from.
const HIGHEST_HZ: f32 = 20_000.0;
const HIGHEST_SHARE: f32 = 0.42;
/// Partials beyond the index that must fit below the highest frequency. What
/// then folds back stays 48 dB under the wave; a test measures it.
const INDEX_MARGIN: f32 = 3.0;
/// A sine has more power than the other exciters' waves.
const LEVEL: f32 = 0.8;
/// Time in which the modulator of a whole ratio gets back into step.
const LOCK_SECONDS: f32 = 0.01;
/// A ratio this close to a whole number counts as one.
const WHOLE_RATIO: f32 = 1e-4;
/// How far the modulator moves its own phase at most, in radians. From 1 on, its
/// sine would lean over all the way and break up into noise.
const MOST_FEEDBACK: f32 = 0.75;
/// Multiples of the modulator's frequency that must fit below the highest one,
/// beyond the margin, for all of the feedback.
const FEEDBACK_ROOM: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FmExciterSettings {
    /// Frequency of the carrier.
    pub frequency_hz: f32,
    /// Frequency of the modulator over that of the carrier.
    pub ratio: f32,
    /// How far the modulator moves the phase of the carrier, in radians: 0 is a
    /// sine alone.
    pub index: f32,
    /// How far the modulator modulates itself, from 0 to 1. Little of it is left
    /// where the partials would pass half the sample rate.
    pub feedback: f32,
    /// Noise that comes and goes with the wave, from 0 to 1: see
    /// [`ScrapedSignal`].
    pub scrape: f32,
    /// The brightness of the wave and of its scrape.
    pub tone: ToneSettings,
}

/// The FM operators of one voice.
pub struct FmExciter {
    sample_rate: f32,
    /// Phases of the two, in turns.
    carrier: f32,
    modulator: f32,
    carrier_step: f32,
    modulator_step: f32,
    /// What is added to the modulator's step for so many samples more, to bring
    /// it back into step.
    pull: f32,
    pull_samples: u32,
    /// The index in turns.
    depth: LinearRamp,
    /// How far the modulator moves itself, in turns for the sum of its last two
    /// samples, and those.
    feedback: LinearRamp,
    before: [f32; 2],
    tone: Tone,
    scrape: Scrape,
    has_settings: bool,
}

impl FmExciter {
    /// Seeds the scrape for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        Self {
            sample_rate,
            carrier: 0.0,
            modulator: 0.0,
            carrier_step: 0.0,
            modulator_step: 0.0,
            pull: 0.0,
            pull_samples: 0,
            depth: LinearRamp::new(0.0),
            feedback: LinearRamp::new(0.0),
            before: [0.0; 2],
            tone: Tone::new(),
            scrape: Scrape::new_seeded(sample_rate, voice, 2),
            has_settings: false,
        }
    }

    /// Applies new settings. The frequencies change at once, without a jump of
    /// a phase; the rest moves over `ramp_samples`. The first settings always
    /// jump.
    #[control_rate]
    pub fn set(&mut self, settings: &FmExciterSettings, ramp_samples: u32) {
        let ramp_samples = if self.has_settings { ramp_samples } else { 0 };
        self.has_settings = true;
        let highest = HIGHEST_HZ.min(HIGHEST_SHARE * self.sample_rate);
        let carrier_hz = settings.frequency_hz.clamp(0.0, highest);
        let modulator_hz = (settings.ratio.max(0.0) * carrier_hz).min(highest);
        self.carrier_step = carrier_hz / self.sample_rate;
        self.modulator_step = modulator_hz / self.sample_rate;
        self.lock(settings.ratio);
        let mut most = index_limit(carrier_hz, modulator_hz, highest);
        let mut feedback = 0.0;
        if settings.feedback > 0.0 {
            feedback = MOST_FEEDBACK * settings.feedback.min(1.0) * (most / FEEDBACK_ROOM).min(1.0);
            // The steepest part of the sine that leans over, and with it the
            // spread of the partials, grows by this.
            most = index_limit(carrier_hz, modulator_hz / (1.0 - feedback), highest);
        }
        // Half of it for each of the two samples.
        self.feedback.set_target(0.5 * feedback / TAU, ramp_samples);
        let index = settings.index.clamp(0.0, most);
        self.depth.set_target(index / TAU, ramp_samples);
        self.tone
            .set(&settings.tone, self.sample_rate, ramp_samples);
        self.scrape.set(
            settings.scrape,
            &settings.tone,
            self.sample_rate,
            ramp_samples,
        );
    }

    /// At a whole ratio the wave repeats, and how the two operators stand to
    /// each other shapes it: any other ratio since [`Self::reset`] leaves them
    /// elsewhere. This brings the modulator back to where it started.
    fn lock(&mut self, ratio: f32) {
        let whole = (ratio + 0.5) as u32 as f32;
        self.pull_samples = 0;
        if whole < 1.0 || (ratio - whole).abs() > WHOLE_RATIO {
            return;
        }
        // Turns that the modulator is ahead, from -0.5 to 0.5.
        let ahead = self.modulator - whole * self.carrier;
        let ahead = ahead - libm::floorf(ahead + 0.5);
        self.pull_samples = ((LOCK_SECONDS * self.sample_rate) as u32).max(1);
        self.pull = -ahead / self.pull_samples as f32;
    }

    /// Starts both operators afresh, so that a note sounds the same each time.
    /// Settings must follow.
    pub fn reset(&mut self) {
        self.carrier = 0.0;
        self.modulator = 0.0;
        self.pull_samples = 0;
        self.before = [0.0; 2];
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> ScrapedSignal {
        let modulator = if self.feedback.value() > 0.0 || self.feedback.is_moving() {
            let [one, two] = self.before;
            let modulator = sine(self.modulator + self.feedback.next() * (one + two));
            self.before = [modulator, one];
            modulator
        } else {
            sine(self.modulator)
        };
        let modulation = self.depth.next() * modulator;
        let wave = LEVEL * sine(self.carrier + modulation);
        self.carrier = wrap(self.carrier + self.carrier_step);
        let mut step = self.modulator_step;
        if self.pull_samples > 0 {
            self.pull_samples -= 1;
            step += self.pull;
        }
        self.modulator = wrap(self.modulator + step);
        let scrape = self.scrape.next(wave);
        ScrapedSignal {
            wave: self.tone.next(wave),
            scrape,
        }
    }
}

/// The largest index whose partials stay below `highest`.
fn index_limit(carrier_hz: f32, modulator_hz: f32, highest: f32) -> f32 {
    if modulator_hz <= 0.0 {
        return 0.0;
    }
    ((highest - carrier_hz) / modulator_hz - INDEX_MARGIN).max(0.0)
}

/// A phase of 0 or more and below 2, brought below 1.
#[inline]
fn wrap(turns: f32) -> f32 {
    if turns >= 1.0 { turns - 1.0 } else { turns }
}

/// The sine of an angle in turns, from -8 to 8, to within 1e-4: the same in
/// every build, and cheap.
#[inline]
fn sine(turns: f32) -> f32 {
    // From -0.5 to 0.5, then folded to -0.25 to 0.25.
    let mut x = turns - ((turns + 8.5) as i32 - 8) as f32;
    if x > 0.25 {
        x = 0.5 - x;
    } else if x < -0.25 {
        x = -0.5 - x;
    }
    let square = x * x;
    x * (6.281_28 + square * (-41.095_24 + square * 73.585_51))
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use super::*;

    const SETTINGS: FmExciterSettings = FmExciterSettings {
        frequency_hz: 440.0,
        ratio: 1.0,
        index: 0.0,
        feedback: 0.0,
        scrape: 0.0,
        // Everything passes.
        tone: ToneSettings {
            cutoff_hz: 5_000.0,
            treble: 1.0,
        },
    };

    #[test]
    fn the_sine_is_close() {
        for step in -16_000..=16_000 {
            let turns = step as f32 / 2_000.0;
            let error = sine(turns) - libm::sinf(TAU * turns);
            assert!(error.abs() < 1.5e-4, "{turns}: {error}");
        }
    }

    #[test]
    fn a_higher_index_moves_power_from_the_carrier_to_the_sides() {
        let at = |index| {
            let settings = FmExciterSettings { index, ..SETTINGS };
            let samples = play(48_000.0, &settings);
            [440.0, 880.0, 1_320.0].map(|hz| level(&samples, hz, 48_000.0))
        };
        let [carrier, second, third] = at(0.0);
        assert!((carrier - LEVEL).abs() < 0.01, "{carrier}");
        assert!(second < 0.001 && third < 0.001, "{second} {third}");
        let [_, second, third] = at(2.0);
        assert!(second > 0.3 && third > 0.2, "{second} {third}");
    }

    #[test]
    fn feedback_adds_partials_and_no_pitch() {
        let at = |feedback| {
            let settings = FmExciterSettings {
                index: 1.0,
                feedback,
                ..SETTINGS
            };
            let samples = play(48_000.0, &settings);
            [1, 2, 3, 6, 10].map(|n| level(&samples, 440.0 * n as f32, 48_000.0))
        };
        let (without, with) = (at(0.0), at(1.0));
        assert!(with[3] > 10.0 * without[3], "{with:?} {without:?}");
        assert!(with[4] > 100.0 * without[4], "{with:?} {without:?}");
        assert!(with[0] > 0.3, "{with:?}");
    }

    #[test]
    fn a_whole_ratio_sounds_the_same_after_other_ratios() {
        let settings = FmExciterSettings {
            index: 2.5,
            ..SETTINGS
        };
        let mut fresh = FmExciter::new_seeded(48_000.0, 0);
        let mut moved = FmExciter::new_seeded(48_000.0, 0);
        fresh.set(&settings, 0);
        moved.set(&settings, 0);
        let mut play = |ratio: f32, samples: usize| {
            moved.set(&FmExciterSettings { ratio, ..settings }, 0);
            (0..samples)
                .map(|_| (moved.next().wave - fresh.next().wave).abs())
                .fold(0.0, f32::max)
        };
        let away = play(2.0, 97);
        play(1.0, 960);
        let back = play(1.0, 960);
        assert!(away > 0.1 && back < 0.002, "{away} {back}");
    }

    /// What is not at `carrier + n modulator`, or at its mirror image about 0,
    /// has folded back from above half the sample rate.
    #[test]
    fn little_of_the_wave_folds_back() {
        let mut worst = -200.0_f32;
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            // With 534 and 1055, partials reach closest to half a low rate.
            for frequency_hz in [110.0, 534.0, 997.0, 1_055.0, 2_003.0, 4_001.0, 8_009.0] {
                // Close to the ratios of the instrument, and exact in `f32`.
                for (ratio, feedback) in [1.0, 1.406_25, 2.0, 3.0, 3.343_75, 3.5]
                    .into_iter()
                    .flat_map(|ratio| [0.0, 0.3, 0.6, 1.0].map(|feedback| (ratio, feedback)))
                {
                    // A whole number of periods of both fits the measurement, and
                    // the phases are exact.
                    let steps = (frequency_hz * PERIOD as f32 / sample_rate / 32.0).round() * 32.0;
                    let frequency_hz = steps * sample_rate / PERIOD as f32;
                    let settings = FmExciterSettings {
                        frequency_hz,
                        ratio,
                        index: 8.0,
                        feedback,
                        ..SETTINGS
                    };
                    let folded = folded(sample_rate, &settings);
                    worst = worst.max(folded);
                    assert!(
                        folded < -48.0,
                        "{sample_rate} {frequency_hz} Hz ratio {ratio} feedback {feedback}: {folded} dB"
                    );
                }
            }
        }
        std::println!("worst folded power: {worst:.1} dB under the wave");
    }

    /// The samples after which every phase of the measurement repeats.
    const PERIOD: usize = 1 << 16;

    /// The power of one period of the wave that is at none of its partials, in
    /// dB under that of the whole wave.
    fn folded(sample_rate: f32, settings: &FmExciterSettings) -> f32 {
        let mut fm = FmExciter::new_seeded(sample_rate, 0);
        fm.set(settings, 0);
        // The feedback takes a few samples to settle.
        for _ in 0..PERIOD {
            fm.next();
        }
        let mut left: Vec<f64> = (0..PERIOD).map(|_| f64::from(fm.next().wave)).collect();
        // Take out the partials that belong there.
        let modulator = settings.ratio * settings.frequency_hz;
        let most = if settings.feedback > 0.0 { 400 } else { 40 };
        let mut partials: Vec<f32> = (-most..=most)
            .map(|n| (settings.frequency_hz + n as f32 * modulator).abs())
            .filter(|hz| *hz < 0.5 * sample_rate)
            .collect();
        partials.sort_by(f32::total_cmp);
        partials.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        for &hz in &partials {
            let step = core::f64::consts::TAU * f64::from(hz) / f64::from(sample_rate);
            let (mut real, mut imaginary) = (0.0, 0.0);
            for (index, sample) in left.iter().enumerate() {
                real += sample * libm::cos(step * index as f64);
                imaginary += sample * libm::sin(step * index as f64);
            }
            let scale = if hz == 0.0 { 1.0 } else { 2.0 } / PERIOD as f64;
            for (index, sample) in left.iter_mut().enumerate() {
                *sample -= scale
                    * (real * libm::cos(step * index as f64)
                        + imaginary * libm::sin(step * index as f64));
            }
        }
        let power = left.iter().map(|x| x * x).sum::<f64>() / PERIOD as f64;
        (10.0 * libm::log10(power.max(1e-20) / f64::from(0.5 * LEVEL * LEVEL))) as f32
    }

    /// Amplitude of the wave at `hz`.
    fn level(samples: &[f32], hz: f32, sample_rate: f32) -> f32 {
        let step = core::f64::consts::TAU * f64::from(hz) / f64::from(sample_rate);
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            real += f64::from(*sample) * libm::cos(step * index as f64);
            imaginary += f64::from(*sample) * libm::sin(step * index as f64);
        }
        (2.0 * libm::hypot(real, imaginary) / samples.len() as f64) as f32
    }

    /// One second.
    fn play(sample_rate: f32, settings: &FmExciterSettings) -> Vec<f32> {
        let mut fm = FmExciter::new_seeded(sample_rate, 0);
        fm.set(settings, 0);
        let mut samples = vec![0.0; sample_rate as usize];
        for sample in &mut samples {
            *sample = fm.next().wave;
        }
        samples
    }
}
