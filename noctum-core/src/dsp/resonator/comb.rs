//! Comb resonator: two delay lines side by side, each with a lowpass in its feedback.
//! Together they beat, or ring as an interval.

use noctum_placement::{audio_rate, control_rate};

use crate::dsp::{
    effects::{DelayLine, DelayLineState},
    exciter::Excitation,
    linear_ramp::LinearRamp,
    resonator::{
        feedback_loop::{
            FractionAllpass, InputGains, LENGTH_FADE_SECONDS, LoopLowpass, MAX_FREQUENCY,
            MAX_GLIDE, MIN_DELAY_SAMPLES, READ_MARGIN, SHORT_PERIOD_SAMPLES, delay_with_allpass,
            interpolated_delay, loop_feedback,
        },
        rotation,
    },
    soft_limit,
};

const OUTPUT_GAIN: f32 = 0.56;
/// Corner, as a share of the note, below which little enters: a comb would hold
/// on to an offset as it does to a partial.
const HIGHPASS_SHARE: f32 = 0.1;
/// A lower corner would be heard to settle after a short note.
const LOWEST_HIGHPASS_HZ: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombSettings {
    /// That of the first comb.
    pub frequency_hz: f32,
    /// Frequency of the second comb over that of the first.
    pub ratio: f32,
    /// Whether a wave comes back upside down: the combs then have odd partials
    /// only, of the same notes. One too high for a second partial stays as it
    /// is.
    pub inverts: bool,
    /// Corner of the lowpass that a wave meets once per round.
    pub cutoff_hz: f32,
    /// Seconds for the fundamentals to fall by 60 dB. Less with a cutoff close to
    /// the note, whose loss the loops cannot make up in full.
    pub ring_seconds: f32,
    /// The ring whose loss the excitation makes up for: that of the held note,
    /// also once a damper shortens `ring_seconds`.
    pub driven_ring_seconds: f32,
    /// Time constant of the bursts that drive the combs. A longer one adds up
    /// over more rounds, which they make up for.
    pub burst_seconds: f32,
}

pub struct CombResonator {
    sample_rate: f32,
    /// Longest delay, in samples, that half of the memory holds.
    longest: f32,
    /// How much of a fade between two lengths passes per sample.
    fade_step: f32,
    settings: Option<CombSettings>,
    /// Settings that turn the wave over, or back, and wait for the end of a fade,
    /// and the ramp to them.
    waiting: Option<(CombSettings, u32)>,
    combs: [Comb; 2],
    gains: InputGains<LinearRamp>,
    second_level: LinearRamp,
    /// What the highpass takes away.
    offset: f32,
    offset_coefficient: f32,
}

impl CombResonator {
    /// Silent combs that need [`Self::set`] before they play. With `lowest_hz` as
    /// of the [memory](Self::memory_len).
    pub fn new(sample_rate: f32, lowest_hz: f32) -> Self {
        Self {
            sample_rate,
            longest: 0.5 * sample_rate / lowest_hz,
            fade_step: 1.0 / (LENGTH_FADE_SECONDS * sample_rate),
            settings: None,
            waiting: None,
            combs: [Comb::new(), Comb::new()],
            gains: InputGains::default(),
            second_level: LinearRamp::new(0.0),
            offset: 0.0,
            offset_coefficient: 0.0,
        }
    }

    /// Delay memory, in samples, for notes down to `lowest_hz`. Those in the
    /// octave above it have odd partials only.
    pub fn memory_len(sample_rate: f32, lowest_hz: f32) -> usize {
        (sample_rate / lowest_hz) as usize + READ_MARGIN
    }

    /// Applies new settings over the next `ramp_samples`; 0 jumps to them. The
    /// first settings always jump.
    #[control_rate]
    pub fn set(&mut self, settings: &CombSettings, ramp_samples: u32) {
        self.waiting = None;
        if self.settings == Some(*settings) && ramp_samples > 0 {
            return;
        }
        let before = self.settings.replace(*settings);
        let ramp_samples = before.map_or(0, |_| ramp_samples);
        // A comb fades from one round to another, not from one to two.
        let turns = before.is_some_and(|before| before.inverts != settings.inverts);
        if ramp_samples > 0 && turns && self.is_fading() {
            self.waiting = Some((*settings, ramp_samples));
            // Until then it counts as one that has not turned.
            self.settings = before;
            return;
        }
        let ratios = [1.0, settings.ratio];
        let fade_samples = (LENGTH_FADE_SECONDS * self.sample_rate) as u32;
        let [first, _] = core::array::from_fn(|index| {
            let frequency_hz = ratios[index] * settings.frequency_hz;
            let tuning = CombTuning::new(frequency_hz, settings, self.sample_rate, self.longest);
            self.combs[index].set(&tuning, ramp_samples, fade_samples);
            tuning
        });
        let gains = InputGains::new(
            first.driven_loss,
            settings.burst_seconds / first.round_seconds,
        );
        self.gains.set_target(&gains, ramp_samples);
        // It loses less per round the higher it is, so it gets louder.
        self.second_level
            .set_target(1.0 / settings.ratio.max(1.0), ramp_samples);
        let highpass_hz = (HIGHPASS_SHARE * settings.frequency_hz).max(LOWEST_HIGHPASS_HZ);
        self.offset_coefficient =
            -libm::expm1f(-core::f32::consts::TAU * highpass_hz / self.sample_rate);
    }

    fn is_fading(&self) -> bool {
        self.combs.iter().any(|comb| comb.old_share > 0.0)
    }

    #[inline(never)]
    #[control_rate]
    fn set_waiting(&mut self) {
        if !self.is_fading()
            && let Some((settings, ramp_samples)) = self.waiting.take()
        {
            self.set(&settings, ramp_samples);
        }
    }

    /// Silences the combs. Their memory need not be cleared, and may have been
    /// used by something else in between.
    pub fn clear(&mut self) {
        self.combs.iter_mut().for_each(Comb::clear);
        self.offset = 0.0;
    }

    /// Renders one sample. `memory` must be the same on every call until
    /// [`Self::clear`]; without enough of it the input passes unchanged.
    #[audio_rate]
    pub fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        let input = self.gains.next().of(excitation);
        self.offset += self.offset_coefficient * (input - self.offset);
        let input = input - self.offset;
        let (lower, upper) = memory.split_at_mut(memory.len() / 2);
        let [first, second] = &mut self.combs;
        let first = first.next(input, lower, self.fade_step);
        let second = second.next(input, upper, self.fade_step);
        if self.waiting.is_some() {
            self.set_waiting();
        }
        OUTPUT_GAIN * (first + self.second_level.next() * second)
    }
}

/// One loop.
struct Comb {
    line: DelayLineState,
    round: Round,
    /// The round before a change of length, and how much of it is still heard.
    old_round: Round,
    old_share: f32,
    delay: LinearRamp,
    lowpass: f32,
    lowpass_coefficient: LinearRamp,
    allpass: FractionAllpass,
    feedback: LinearRamp,
}

/// What a wave goes through on its way round, besides the filters.
#[derive(Clone, Copy)]
struct Round {
    delay: f32,
    /// -1 if a round is half a period, after which the wave must be upside down.
    sign: f32,
    has_allpass: bool,
}

impl Comb {
    fn new() -> Self {
        let round = Round {
            delay: MIN_DELAY_SAMPLES,
            sign: 1.0,
            has_allpass: false,
        };
        Self {
            line: DelayLineState::default(),
            round,
            old_round: round,
            old_share: 0.0,
            delay: LinearRamp::new(round.delay),
            lowpass: 0.0,
            lowpass_coefficient: LinearRamp::new(1.0),
            allpass: FractionAllpass::new(),
            feedback: LinearRamp::new(0.0),
        }
    }

    #[inline]
    fn set(&mut self, tuning: &CombTuning, ramp_samples: u32, fade_samples: u32) {
        let round = tuning.round;
        let current = self.delay.value();
        let moves_allpass = round.has_allpass != self.round.has_allpass;
        let jumps = (round.delay - current).abs() > MAX_GLIDE * current
            || round.sign != self.round.sign
            || moves_allpass;
        if ramp_samples == 0 {
            self.old_share = 0.0;
            self.delay.set_target(round.delay, 0);
        } else if self.old_share == 0.0 && jumps {
            self.old_share = 1.0;
            self.old_round = Round {
                delay: current,
                ..self.round
            };
            self.delay.set_target(round.delay, 0);
        } else {
            self.delay.set_target(round.delay, ramp_samples);
        }
        // Without one, the round before may still need it as it was.
        if round.has_allpass && moves_allpass {
            self.allpass.start(tuning.allpass_coefficient, self.lowpass);
        } else if round.has_allpass {
            self.allpass
                .set_target(tuning.allpass_coefficient, ramp_samples);
        }
        self.round = round;
        self.lowpass_coefficient
            .set_target(tuning.lowpass_coefficient, ramp_samples);
        // A damper that took a wave away within a control step would be a click.
        let feedback_samples = if ramp_samples == 0 {
            0
        } else {
            ramp_samples.max(fade_samples)
        };
        self.feedback.set_target(tuning.feedback, feedback_samples);
    }

    fn clear(&mut self) {
        self.line.clear();
        self.lowpass = 0.0;
        self.allpass.clear();
    }

    #[audio_rate]
    fn next(&mut self, input: f32, memory: &mut [f32], fade_step: f32) -> f32 {
        let feedback = self.feedback.next();
        let Some(mut line) = DelayLine::new(memory, &mut self.line) else {
            return soft_limit(input);
        };
        let mut wave = self.round.sign * line.read_hermite(self.delay.next());
        if self.old_share > 0.0 {
            let old = self.old_round.sign * line.read_hermite(self.old_round.delay);
            wave = self.allpass.fade(
                (wave, self.round.has_allpass),
                (old, self.old_round.has_allpass),
                self.old_share,
            );
            self.old_share = (self.old_share - fade_step).max(0.0);
        } else if self.round.has_allpass {
            wave = self.allpass.next(wave);
        }
        self.lowpass += self.lowpass_coefficient.next() * (wave - self.lowpass);
        let sample = soft_limit(input + feedback * self.lowpass);
        line.write(sample);
        sample
    }
}

/// How one comb is set to ring at a frequency.
struct CombTuning {
    round: Round,
    round_seconds: f32,
    allpass_coefficient: f32,
    lowpass_coefficient: f32,
    feedback: f32,
    /// What a wave loses per round while the note is held.
    driven_loss: f32,
}

impl CombTuning {
    fn new(frequency_hz: f32, settings: &CombSettings, sample_rate: f32, longest: f32) -> Self {
        let frequency_hz = frequency_hz.clamp(1.0, MAX_FREQUENCY * sample_rate);
        let period = sample_rate / frequency_hz;
        let (sin, _, angle) = rotation(frequency_hz, sample_rate);
        let lowpass = LoopLowpass::new(settings.cutoff_hz, sample_rate, sin, angle);
        let has_room = 0.5 * period - lowpass.delay >= MIN_DELAY_SAMPLES + 0.5;
        let (length, sign) = if period > longest || (settings.inverts && has_room) {
            (0.5 * period, -1.0)
        } else {
            (period, 1.0)
        };
        let around = length - lowpass.delay;
        let has_allpass = length < SHORT_PERIOD_SAMPLES;
        let (delay, allpass_coefficient) = if has_allpass {
            delay_with_allpass(around, angle)
        } else {
            (interpolated_delay(around, period, angle), 0.0)
        };
        let round_seconds = length / sample_rate;
        let feedback_for = |ring_seconds| loop_feedback(round_seconds, ring_seconds, lowpass.gain);
        Self {
            round: Round {
                delay: delay.max(MIN_DELAY_SAMPLES),
                sign,
                has_allpass,
            },
            round_seconds,
            allpass_coefficient,
            lowpass_coefficient: lowpass.coefficient,
            feedback: feedback_for(settings.ring_seconds),
            driven_loss: 1.0 - feedback_for(settings.driven_ring_seconds),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::dsp::{
        exciter::Drive,
        resonator::testing::{SAMPLE_RATES, cents_off, strike},
    };

    use super::*;

    const LOWEST_HZ: f32 = 10.0;

    #[test]
    fn it_rings_in_tune_at_every_sample_rate() {
        for sample_rate in SAMPLE_RATES {
            // The first ones turn the wave upside down.
            for frequency_hz in [11.0, 19.0, 27.5, 110.0, 440.0, 1_760.0, 4_186.0, 11_175.0] {
                for ratio in [1.0, 1.5] {
                    let settings = CombSettings {
                        ratio,
                        ..settings(frequency_hz)
                    };
                    let samples = struck(&settings, sample_rate);
                    let highest = MAX_FREQUENCY * sample_rate;
                    for expected in [frequency_hz, ratio * frequency_hz] {
                        if expected > highest {
                            continue;
                        }
                        let cents = cents_off(&samples, expected, sample_rate);
                        assert!(
                            cents.abs() <= 3.0,
                            "{sample_rate} {expected} Hz with {ratio}: {cents} cents"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn it_rings_as_long_as_asked() {
        for frequency_hz in [12.0, 110.0, 880.0, 5_000.0] {
            let samples = struck(
                &CombSettings {
                    ring_seconds: 1.0,
                    driven_ring_seconds: 1.0,
                    ..settings(frequency_hz)
                },
                48_000.0,
            );
            // Of the note alone, over whole periods.
            let level = |from: usize| {
                let length = (4_800.0 * frequency_hz / 48_000.0).max(1.0) as usize as f32
                    * 48_000.0
                    / frequency_hz;
                let (mut real, mut imaginary) = (0.0, 0.0);
                for (index, sample) in samples.iter().enumerate().skip(from).take(length as usize) {
                    let turn =
                        core::f64::consts::TAU * f64::from(frequency_hz) * index as f64 / 48_000.0;
                    real += f64::from(*sample) * libm::cos(turn);
                    imaginary += f64::from(*sample) * libm::sin(turn);
                }
                libm::hypot(real, imaginary)
            };
            let decibels = 20.0 * libm::log10(level(24_000) / level(9_600));
            assert!(
                (decibels + 18.0).abs() < 1.0,
                "{frequency_hz} Hz: {decibels} dB in 0.3 s"
            );
        }
    }

    #[test]
    fn a_change_of_length_does_not_click() {
        let changes = [(110.0, 165.0), (165.0, 110.0), (110.0, 111.0), (22.0, 18.0)];
        for (from, to) in changes {
            let mut comb = CombResonator::new(48_000.0, LOWEST_HZ);
            let mut memory = memory(48_000.0);
            let dull = |frequency_hz| CombSettings {
                cutoff_hz: 2.0 * frequency_hz,
                ..settings(frequency_hz)
            };
            comb.set(&dull(from), 0);
            let samples: Vec<f32> = (0..48_000)
                .map(|index| {
                    if index == 40_000 {
                        comb.set(&dull(to), 32);
                    }
                    let turn = core::f32::consts::TAU * from * index as f32 / 48_000.0;
                    let drive = Drive {
                        burst: 0.0,
                        held: 0.5,
                    };
                    comb.next(Excitation::tonal(libm::sinf(turn), drive), &mut memory)
                })
                .collect();
            let step = |range: core::ops::Range<usize>| {
                samples[range]
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).abs())
                    .fold(0.0_f32, f32::max)
            };
            let (before, change) = (step(30_000..40_000), step(39_999..41_000));
            assert!(change < 2.5 * before, "{from} to {to}: {change}, {before}");
        }
    }

    /// Also when it turns again before the fade is over.
    #[test]
    fn a_wave_that_turns_over_has_odd_partials_only_and_does_not_click() {
        for sample_rate in SAMPLE_RATES {
            for frequency_hz in [11.0, 27.5, 440.0, 1_760.0, 4_186.0, 11_175.0] {
                let settings = CombSettings {
                    inverts: true,
                    ratio: 1.5,
                    ..settings(frequency_hz)
                };
                let samples = struck(&settings, sample_rate);
                let cents = cents_off(&samples, frequency_hz, sample_rate);
                assert!(
                    cents.abs() <= 3.0,
                    "{sample_rate} {frequency_hz} Hz: {cents} cents"
                );
            }
        }
        let turned = CombSettings {
            inverts: true,
            ..settings(200.0)
        };
        let samples = struck(&turned, 48_000.0);
        // Half a period later the wave is upside down.
        let (mut same, mut power) = (0.0, 0.0);
        for pair in samples[4_800..].windows(121) {
            same += pair[0] * pair[120];
            power += pair[0] * pair[0];
        }
        assert!(same < -0.95 * power, "{same} {power}");

        let mut comb = CombResonator::new(48_000.0, LOWEST_HZ);
        let mut memory = memory(48_000.0);
        let drive = Drive {
            burst: 0.0,
            held: 0.5,
        };
        let mut samples = Vec::new();
        for index in 0..48_000 {
            let turns = [20_000, 20_096, 20_128, 30_000];
            let is_over = turns.iter().filter(|turn| **turn <= index).count() % 2 == 1;
            if index % 32 == 0 {
                let settings = CombSettings {
                    cutoff_hz: 400.0,
                    inverts: is_over,
                    ..settings(200.0)
                };
                comb.set(&settings, 32);
            }
            let turn = core::f32::consts::TAU * 200.0 * index as f32 / 48_000.0;
            samples.push(comb.next(Excitation::tonal(libm::sinf(turn), drive), &mut memory));
        }
        let step = |range: core::ops::Range<usize>| {
            samples[range]
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0_f32, f32::max)
        };
        let (before, change) = (step(15_000..20_000), step(20_000..48_000));
        assert!(change < 1.5 * before, "{change}, {before}");
    }

    #[test]
    fn an_offset_does_not_stay() {
        let mut comb = CombResonator::new(48_000.0, LOWEST_HZ);
        comb.set(&settings(1_000.0), 0);
        let mut memory = memory(48_000.0);
        let drive = Drive {
            burst: 0.0,
            held: 1.0,
        };
        let held = Excitation::tonal(1.0, drive);
        let samples: Vec<f32> = (0..48_000).map(|_| comb.next(held, &mut memory)).collect();
        let mean = samples[47_040..].iter().sum::<f32>() / 960.0;
        assert!(mean.abs() < 0.001, "{mean}");
    }

    #[test]
    fn cleared_combs_ignore_what_their_memory_holds() {
        let mut comb = CombResonator::new(48_000.0, LOWEST_HZ);
        comb.set(&settings(110.0), 0);
        let mut memory = memory(48_000.0);
        memory.fill(1.0);
        strike(48_000.0, |input| comb.next(input, &mut memory));
        comb.clear();
        for _ in 0..memory.len() {
            assert_eq!(comb.next(Excitation::default(), &mut memory), 0.0);
        }
    }

    #[test]
    fn short_memory_never_panics() {
        for length in 0..16 {
            let mut comb = CombResonator::new(48_000.0, LOWEST_HZ);
            comb.set(&settings(20.0), 0);
            let mut memory = vec![0.0; length];
            let samples = strike(48_000.0, |input| comb.next(input, &mut memory));
            assert!(samples.iter().all(|sample| sample.is_finite()));
        }
    }

    fn struck(settings: &CombSettings, sample_rate: f32) -> Vec<f32> {
        let mut comb = CombResonator::new(sample_rate, LOWEST_HZ);
        comb.set(settings, 0);
        let mut memory = memory(sample_rate);
        strike(sample_rate, |input| comb.next(input, &mut memory))
    }

    fn memory(sample_rate: f32) -> Vec<f32> {
        vec![0.0; CombResonator::memory_len(sample_rate, LOWEST_HZ)]
    }

    fn settings(frequency_hz: f32) -> CombSettings {
        CombSettings {
            frequency_hz,
            ratio: 1.0,
            inverts: false,
            cutoff_hz: 32.0 * frequency_hz,
            ring_seconds: 5.0,
            driven_ring_seconds: 5.0,
            burst_seconds: 0.001,
        }
    }
}
