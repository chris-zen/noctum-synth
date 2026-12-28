//! `tanh` saturation followed by a one-pole tone filter.

use core::f32::consts::{LN_2, LOG2_E};
use noctum_placement::audio_rate;

use crate::math::F32;

use super::CachedOnePole;

/// Steps of the driven input smaller than this use `tanh` of the midpoint
/// instead of the antiderivative difference, which loses precision there.
/// The midpoint's error at this step is below 1e-5.
const ANTIDERIVATIVE_MIN_STEP: f32 = 1.0e-2;

/// Driven inputs beyond which `tanh`'s antiderivative is `|x| − ln 2` to
/// within float precision, so its exponential and logarithm are skipped.
const SATURATED_INPUT: f32 = 9.0;

/// Stereo `tanh` saturator with a one-pole low-pass after it.
///
/// The `tanh` is first-order antiderivative antialiased: each output is the
/// mean of `tanh` over the straight line between the last two driven inputs,
/// which suppresses the harmonics a high drive would fold below Nyquist, at
/// the cost of half a sample of delay and a gentle high-frequency roll-off.
#[derive(Default)]
pub struct Saturator {
    left: AntialiasedTanh,
    right: AntialiasedTanh,
    tone: CachedOnePole,
    tone_left: f32,
    tone_right: f32,
}

impl Saturator {
    /// Processes one frame. `drive` is the gain into `tanh`, and `tone_hz` the
    /// corner of the low-pass after it.
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        drive: f32,
        tone_hz: f32,
        sample_rate: f32,
    ) -> (f32, f32) {
        let tone = self.tone.coefficient(tone_hz, sample_rate);
        self.tone_left += (self.left.next(left * drive) - self.tone_left) * tone;
        self.tone_right += (self.right.next(right * drive) - self.tone_right) * tone;
        (self.tone_left, self.tone_right)
    }

    /// Clears the antialiasing history and the tone filter.
    pub fn clear(&mut self) {
        self.left = AntialiasedTanh::default();
        self.right = AntialiasedTanh::default();
        self.tone_left = 0.0;
        self.tone_right = 0.0;
    }
}

/// First-order antiderivative-antialiased `tanh` of one channel.
#[derive(Clone, Copy, Debug, Default)]
struct AntialiasedTanh {
    previous: f32,
    /// [`ln_cosh_remainder`] of `previous`.
    previous_remainder: f32,
}

impl AntialiasedTanh {
    #[inline]
    #[audio_rate]
    fn next(&mut self, input: f32) -> f32 {
        let remainder = ln_cosh_remainder(input);
        let step = input - self.previous;
        let output = if step.abs() < ANTIDERIVATIVE_MIN_STEP {
            F32(0.5 * (input + self.previous)).tanh().as_f32()
        } else {
            // (ln cosh x − ln cosh p) / (x − p), with ln cosh = |x| + remainder.
            // When x and p share a sign, |x| − |p| is exactly ±(x − p), so the
            // large parts cancel without rounding.
            (input.abs() - self.previous.abs() + (remainder - self.previous_remainder)) / step
        };
        self.previous = input;
        self.previous_remainder = remainder;
        output
    }
}

/// `ln cosh x − |x|`, between −ln 2 and 0: the part of `tanh`'s
/// antiderivative that is not the absolute value. Written with base-2
/// functions, which stay accurate on the fast-math build.
#[inline]
fn ln_cosh_remainder(input: f32) -> f32 {
    let magnitude = input.abs();
    if magnitude > SATURATED_INPUT {
        // ln(1 + e^(−2|x|)) is below 2e-8 here: the remainder is just −ln 2.
        return -LN_2;
    }
    let decay = F32(-2.0 * LOG2_E * magnitude).exp2();
    LN_2 * (F32(1.0 + decay.as_f32()).accurate_log2().as_f32() - 1.0)
}

#[cfg(test)]
mod tests {
    use crate::math::{F32, TAU};

    use super::AntialiasedTanh;

    extern crate std;

    const SAMPLE_RATE: usize = 48_000;
    const FUNDAMENTAL_HZ: usize = 5_000;
    const DRIVE: f32 = 41.0;

    #[test]
    fn antialiasing_suppresses_folded_harmonics() {
        let input: std::vec::Vec<f32> = (0..SAMPLE_RATE)
            .map(|n| {
                DRIVE
                    * F32(TAU * (FUNDAMENTAL_HZ * n) as f32 / SAMPLE_RATE as f32)
                        .sin()
                        .as_f32()
            })
            .collect();
        let naive: std::vec::Vec<f32> = input.iter().map(|x| F32(*x).tanh().as_f32()).collect();
        let mut tanh = AntialiasedTanh::default();
        let antialiased: std::vec::Vec<f32> = input.iter().map(|x| tanh.next(*x)).collect();

        let naive_aliases = aliased_power(&naive);
        let antialiased_aliases = aliased_power(&antialiased);
        let reduction_db = 10.0 * (naive_aliases / antialiased_aliases).log10();
        assert!(reduction_db > 15.0, "aliases reduced by {reduction_db} dB");

        let fundamental = power_at(&antialiased, FUNDAMENTAL_HZ) / power_at(&naive, FUNDAMENTAL_HZ);
        assert!(
            (0.7..1.0).contains(&fundamental),
            "fundamental power ratio {fundamental}"
        );
    }

    #[test]
    fn output_is_the_mean_of_tanh_over_each_step() {
        // The fast-math base-2 functions leave about 1e-6 of error in the
        // antiderivative, which the division by the step magnifies.
        const TOLERANCE: f64 = if cfg!(feature = "fast-math") {
            1.0e-4
        } else {
            2.0e-5
        };
        let step = 0.016;
        let mut tanh = AntialiasedTanh::default();
        let mut previous = -8.0f32;
        tanh.next(previous);
        for n in 1..1_000 {
            let input = -8.0 + step * n as f32;
            let output = tanh.next(input);
            let (x, p) = (f64::from(input), f64::from(previous));
            let expected = (x.cosh().ln() - p.cosh().ln()) / (x - p);
            assert!(
                (f64::from(output) - expected).abs() < TOLERANCE,
                "{input}: {output} vs {expected}"
            );
            previous = input;
        }
    }

    #[test]
    fn stays_exact_for_large_steady_inputs() {
        let mut tanh = AntialiasedTanh::default();
        tanh.next(100.0);
        assert_eq!(tanh.next(100.5), 1.0);
        // The mean of tanh from 100.5 to −100 is (100 − 100.5) / (−200.5).
        assert!((tanh.next(-100.0) - 0.5 / 200.5).abs() < 1.0e-6);
    }

    /// Power of the odd harmonics above Nyquist at the frequencies they fold
    /// to, where they are most audible: below 8 kHz, and not on a harmonic.
    /// Folds near Nyquist are reduced much less, by about 5 dB.
    fn aliased_power(signal: &[f32]) -> f64 {
        let nyquist = SAMPLE_RATE / 2;
        (1..60)
            .step_by(2)
            .map(|k| k * FUNDAMENTAL_HZ)
            .filter(|harmonic| *harmonic > nyquist)
            .map(|harmonic| {
                let folded = harmonic % SAMPLE_RATE;
                if folded > nyquist {
                    SAMPLE_RATE - folded
                } else {
                    folded
                }
            })
            .filter(|folded| *folded < 8_000 && folded % FUNDAMENTAL_HZ != 0)
            .map(|folded| power_at(signal, folded))
            .sum()
    }

    /// Goertzel power at an integer frequency; the signal is one second long.
    fn power_at(signal: &[f32], hz: usize) -> f64 {
        let coefficient = 2.0 * (core::f64::consts::TAU * hz as f64 / SAMPLE_RATE as f64).cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for sample in signal {
            let s0 = f64::from(*sample) + coefficient * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - coefficient * s1 * s2
    }
}
