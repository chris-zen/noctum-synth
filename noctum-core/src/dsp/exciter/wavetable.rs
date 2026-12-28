//! A periodic exciter that reads our own wavetables and morphs from one to the
//! next.
//!
//! Each wave is stored several times, with half the harmonics from one mip
//! level to the next, and the level that is read has no harmonic above half the
//! sample rate. So nothing folds back, and only the interpolation between the
//! samples of a table adds what is not there.
//!
//! All partials start at phase 0, which makes every wave odd about the middle
//! of its period: a table holds half of it, in 16 bits. There are three banks of
//! eight waves, of 29 kB each.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        exciter::{ScrapedSignal, ToneSettings, scrape::Scrape, tone::Tone},
        linear_ramp::LinearRamp,
    },
    math::F32,
};

include!(concat!(env!("OUT_DIR"), "/exciter_wavetables.rs"));

/// Turns of a phase that fill 32 bits.
const TURN: f32 = 4_294_967_296.0;
/// The highest note, as a share of the sample rate.
const HIGHEST_SHARE: f32 = 0.45;
/// Time in which another bank fades in.
const BANK_FADE_SECONDS: f32 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavetableExciterSettings {
    pub frequency_hz: f32,
    /// Which of [`WavetableExciter::BANKS`] rows of waves. The first goes from
    /// glass over vowels, a narrow pulse, an organ, a near sine and a square to a
    /// saw; the second is a resonance that climbs over the harmonics; the third
    /// has gaps between its partials, from wide to narrow.
    pub bank: usize,
    /// Where in that row, from 0 to 1.
    pub position: f32,
    /// Ratio of the frequencies of two copies of the wave, one as far below
    /// `frequency_hz` as the other is above it. 1 is no copy.
    pub detune: f32,
    /// Level of the second copy over that of the first, from 0 to 1.
    pub second: f32,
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
    table: TableFade,
    /// The second copy, and what both are weighed with.
    second_phase: u32,
    second_step: u32,
    second_table: TableFade,
    gains: [LinearRamp; 2],
    tone: Tone,
    scrape: Scrape,
    has_settings: bool,
}

impl WavetableExciter {
    pub const BANKS: usize = BANKS;

    /// Seeds the scrape for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        Self {
            sample_rate,
            phase: 0,
            step: 0,
            position: LinearRamp::new(0.0),
            table: TableFade::new(Table::default()),
            second_phase: 0,
            second_step: 0,
            second_table: TableFade::new(Table::default()),
            gains: [LinearRamp::new(1.0), LinearRamp::new(0.0)],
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
        let is_doubled = settings.second > 0.0;
        let mut highest_hz = frequency_hz;
        if is_doubled {
            let half = F32(settings.detune).sqrt().as_f32();
            highest_hz = frequency_hz * half;
            self.step = (frequency_hz / half / self.sample_rate * TURN) as u32;
            self.second_step = (highest_hz / self.sample_rate * TURN) as u32;
        } else {
            self.step = (frequency_hz / self.sample_rate * TURN) as u32;
            self.second_step = self.step;
        }
        if is_doubled || self.has_second() {
            // It sets out from where the first one is.
            if !self.has_second() {
                self.second_phase = self.phase;
                self.second_table = TableFade::new(self.table.now);
            }
            let second = settings.second.min(1.0);
            // Two that are apart add up by power.
            let first = 1.0 / F32(1.0 + second * second).sqrt().as_f32();
            for (gain, target) in self.gains.iter_mut().zip([first, first * second]) {
                gain.set_target(target, ramp_samples);
            }
        }
        self.position.set_target(
            settings.position.clamp(0.0, 1.0) * (WAVES - 1) as f32,
            ramp_samples,
        );
        let table = Table {
            bank: settings.bank.min(BANKS - 1),
            level: level_for(highest_hz, self.sample_rate),
        };
        self.change_table(table, ramp_samples);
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

    /// Two copies change one after the other, so that no sample ever takes more
    /// than three reads: a new bank may come while another engine fades in too.
    fn change_table(&mut self, table: Table, ramp_samples: u32) {
        let has_second = self.has_second();
        if !self.has_settings || ramp_samples == 0 {
            self.table = TableFade::new(table);
            self.second_table = TableFade::new(table);
            return;
        }
        // While a bank fades in, all else waits for its end.
        let waits = if has_second {
            self.table.is_moving() || self.second_table.is_moving()
        } else {
            self.table.is_moving() && self.table.changes_bank()
        };
        if waits {
            return;
        }
        let changing = if table != self.table.now {
            &mut self.table
        } else if has_second && table != self.second_table.now {
            &mut self.second_table
        } else {
            return;
        };
        let bank_samples = (BANK_FADE_SECONDS * self.sample_rate) as u32;
        changing.fade_to(table, ramp_samples, bank_samples);
    }

    /// Starts the wave afresh, so that a note sounds the same each time.
    pub fn reset(&mut self) {
        self.phase = 0;
        self.second_phase = 0;
    }

    fn has_second(&self) -> bool {
        self.gains[1].value() > 0.0 || self.gains[1].is_moving()
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> ScrapedSignal {
        let position = self.position.next();
        let first = (position as usize).min(WAVES - 2);
        let blend = position - first as f32;
        let mut wave = morphed(first, blend, self.table.now, self.phase);
        if self.table.is_moving() {
            let old = morphed(first, blend, self.table.old, self.phase);
            wave = old + self.table.fade.next() * (wave - old);
        }
        if self.has_second() {
            wave = self.doubled(wave, first, blend);
        }
        self.phase = self.phase.wrapping_add(self.step);
        let scrape = self.scrape.next(wave);
        ScrapedSignal {
            wave: self.tone.next(wave),
            scrape,
        }
    }

    /// Adds the second copy to `wave`, which is the first one. Out of line, so
    /// that a single wave costs nothing more.
    #[inline(never)]
    #[audio_rate]
    fn doubled(&mut self, wave: f32, first: usize, blend: f32) -> f32 {
        let [first_gain, second_gain] = self.gains.each_mut().map(LinearRamp::next);
        let mut second = morphed(first, blend, self.second_table.now, self.second_phase);
        if self.second_table.is_moving() {
            let old = morphed(first, blend, self.second_table.old, self.second_phase);
            second = old + self.second_table.fade.next() * (second - old);
        }
        self.second_phase = self.second_phase.wrapping_add(self.second_step);
        first_gain * wave + second_gain * second
    }
}

/// The table that a copy of the wave reads, and the one before, which fades out: a
/// step from one to the next would be heard as a tick.
struct TableFade {
    now: Table,
    old: Table,
    fade: LinearRamp,
}

impl TableFade {
    const fn new(table: Table) -> Self {
        Self {
            now: table,
            old: table,
            fade: LinearRamp::new(1.0),
        }
    }

    const fn is_moving(&self) -> bool {
        self.fade.is_moving()
    }

    const fn changes_bank(&self) -> bool {
        self.now.bank != self.old.bank
    }

    /// Another bank takes `bank_samples` at least.
    fn fade_to(&mut self, table: Table, samples: u32, bank_samples: u32) {
        self.old = self.now;
        self.now = table;
        let samples = if self.changes_bank() {
            samples.max(bank_samples)
        } else {
            samples
        };
        self.fade = LinearRamp::new(0.0);
        self.fade.set_target(1.0, samples);
    }
}

/// Which samples are read: those of a bank with so many harmonics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Table {
    bank: usize,
    level: usize,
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
fn morphed(first: usize, blend: f32, table: Table, phase: u32) -> f32 {
    let Table { bank, level } = table;
    let first = bank * WAVES + first;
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
        bank: 0,
        position: 1.0,
        detune: 1.0,
        second: 0.0,
        scrape: 0.0,
        // Everything passes.
        tone: ToneSettings {
            cutoff_hz: 5_000.0,
            treble: 1.0,
        },
    };

    #[test]
    fn every_wave_is_as_strong_as_a_saw() {
        for table in 0..BANKS * WAVES {
            let (bank, wave) = (table / WAVES, table % WAVES);
            let position = wave as f32 / (WAVES - 1) as f32;
            let samples = play(
                48_000.0,
                &WavetableExciterSettings {
                    bank,
                    position,
                    ..SETTINGS
                },
            );
            let power = samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32;
            let peak = samples.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
            assert!(
                (power.sqrt() - 0.577).abs() < 0.02,
                "{bank} {wave}: {}",
                power.sqrt()
            );
            assert!(peak < 3.2, "{bank} {wave}: {peak}");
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
                for step in 0..BANKS * (2 * WAVES - 1) {
                    let (bank, step) = (step / (2 * WAVES - 1), step % (2 * WAVES - 1));
                    let position = step as f32 / (2 * (WAVES - 1)) as f32;
                    // A whole number of periods fits the measurement, and the
                    // phases are exact.
                    let periods = (frequency_hz * PERIOD as f32 / sample_rate).round();
                    let settings = WavetableExciterSettings {
                        frequency_hz: periods * sample_rate / PERIOD as f32,
                        bank,
                        position,
                        ..SETTINGS
                    };
                    let folded = folded(sample_rate, &settings);
                    worst = worst.max(folded);
                    assert!(
                        folded < -50.0,
                        "{sample_rate} {frequency_hz} Hz bank {bank} position {position}: {folded} dB"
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
        assert_ne!(faded.table.now, faded.table.old);
        jumped.set(&above, 0);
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

    #[test]
    fn a_detuned_pair_is_as_far_below_the_note_as_above_and_as_loud() {
        let settings = WavetableExciterSettings {
            // A second holds a whole number of the periods of each.
            frequency_hz: 440.0,
            detune: 444.0 / 436.0,
            second: 1.0,
            ..SETTINGS
        };
        let samples = play(48_000.0, &settings);
        let [below, above] =
            [436.0, 444.0].map(|hertz| level(&samples, hertz * 440.0 / 439.982, 48_000.0));
        assert!((below / above - 1.0).abs() < 0.02, "{below} {above}");
        let power = |samples: &[f32]| samples.iter().map(|x| x * x).sum::<f32>();
        let alone = power(&play(48_000.0, &SETTINGS));
        let decibels = 10.0 * libm::log10f(power(&samples) / alone);
        assert!(decibels.abs() < 0.5, "{decibels} dB");
    }

    /// Whatever else changes in the meantime.
    #[test]
    fn a_new_bank_and_a_second_copy_come_in_without_a_step() {
        let mut exciter = WavetableExciter::new_seeded(48_000.0, 0);
        // The roundest waves there are.
        let round = WavetableExciterSettings {
            frequency_hz: 187.4,
            position: 0.0,
            tone: ToneSettings {
                cutoff_hz: 187.0,
                treble: 0.0,
            },
            ..SETTINGS
        };
        let (mut before, mut slope) = (0.0_f32, 0.0_f32);
        let mut worst = 0.0_f32;
        for period in 0..3_000 {
            let settings = WavetableExciterSettings {
                bank: period / 7 % BANKS,
                frequency_hz: if period / 5 % 2 == 0 { 187.4 } else { 187.6 },
                second: if period / 11 % 2 == 0 { 0.0 } else { 1.0 },
                detune: if period / 11 % 2 == 0 { 1.0 } else { 1.01 },
                ..round
            };
            exciter.set(&settings, 32);
            for _ in 0..32 {
                // Each reads another table: four reads are more than the Daisy has
                // time for while other engines come and go.
                let fades = [&exciter.table, &exciter.second_table].map(TableFade::is_moving);
                assert!(!(exciter.has_second() && fades == [true; 2]), "{period}");
                let wave = exciter.next().wave;
                worst = worst.max((wave - before - slope).abs());
                (slope, before) = (wave - before, wave);
            }
        }
        assert!(worst < 0.05, "{worst}");
    }

    #[test]
    fn both_copies_come_to_a_new_bank_and_level() {
        let doubled = WavetableExciterSettings {
            detune: 1.01,
            second: 1.0,
            ..SETTINGS
        };
        let mut exciter = WavetableExciter::new_seeded(48_000.0, 0);
        exciter.set(&doubled, 0);
        let changed = WavetableExciterSettings {
            bank: 2,
            frequency_hz: 2_000.0,
            ..doubled
        };
        // 10 ms for each.
        for _ in 0..2 * 480 / 32 + 2 {
            exciter.set(&changed, 32);
            for _ in 0..32 {
                exciter.next();
            }
        }
        for table in [&exciter.table, &exciter.second_table] {
            assert_eq!((table.now.bank, table.is_moving()), (2, false));
            assert_eq!(table.now.level, level_for(2_000.0 * 1.005, 48_000.0));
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
