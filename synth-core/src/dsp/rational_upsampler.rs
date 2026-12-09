//! Stereo polyphase FIR upsamplers for rational ratios: 3:2 and 4:3.
//!
//! The DSP renders at `M/L` of the output rate (2/3 or 3/4) and these
//! reconstruct the output, as [`super::upsampler`] does for 2:1. Each output
//! frame is one polyphase branch of a linear-phase low-pass designed at `L`
//! times the input rate (Parks-McClellan, 16 taps per branch): 16
//! multiply-accumulates per channel per output frame.
//!
//! At a 48 kHz output: 3:2 renders at 32 kHz, is flat within ±0.06 dB to 12 kHz,
//! −3 dB at 14.3 kHz, and attenuates the images of everything up to 12 kHz by
//! at least 73 dB; 4:3 renders at 36 kHz, −3 dB at 16.9 kHz, images at least
//! 70 dB down. Group delay: 23.5 samples at 96 kHz (0.24 ms) and 31.5 samples
//! at 144 kHz (0.22 ms). Coefficients: `bench/2026-12-09-micro-4-32k/design_resampler.py`.

/// Taps per polyphase branch.
const TAPS: usize = 16;

/// 3:2 table: 48 taps at 3x the input rate, pass band to 12.5 kHz, stop band
/// from 19 kHz (for 32 kHz in), equiripple about unity gain.
#[rustfmt::skip]
const THREE_TO_TWO: [[f32; 16]; 3] = [
    [
        0.00038886842,
        0.007874579,
        -0.015394016,
        0.02817602,
        -0.046413973,
        0.07235857,
        -0.114716016,
        0.22963676,
        0.90781546,
        -0.084087,
        0.01957621,
        0.0016800116,
        -0.00901912,
        0.009951731,
        -0.007909441,
        0.006718977,
    ],
    [
        0.0031725587,
        0.002645165,
        -0.009627713,
        0.023756202,
        -0.04884855,
        0.093840875,
        -0.19061148,
        0.6291553,
        0.6291553,
        -0.19061148,
        0.093840875,
        -0.04884855,
        0.023756202,
        -0.009627713,
        0.002645165,
        0.0031725587,
    ],
    [
        0.006718977,
        -0.007909441,
        0.009951731,
        -0.00901912,
        0.0016800116,
        0.01957621,
        -0.084087,
        0.90781546,
        0.22963676,
        -0.114716016,
        0.07235857,
        -0.046413973,
        0.02817602,
        -0.015394016,
        0.007874579,
        0.00038886842,
    ],
];
/// 4:3 table: 64 taps at 4x the input rate, pass band to 15 kHz, stop band
/// from 22 kHz (for 36 kHz in), equiripple about unity gain.
#[rustfmt::skip]
const FOUR_TO_THREE: [[f32; 16]; 4] = [
    [
        -0.0011846724,
        0.009057472,
        -0.010105557,
        0.016510226,
        -0.02550141,
        0.039558638,
        -0.06576007,
        0.14391337,
        0.9658293,
        -0.09588982,
        0.041737236,
        -0.020976448,
        0.010066314,
        -0.0038833444,
        0.0011746491,
        0.0045664078,
    ],
    [
        -0.00084414706,
        0.011624167,
        -0.018393435,
        0.032610413,
        -0.054903906,
        0.092368506,
        -0.16937849,
        0.46800914,
        0.77728695,
        -0.19786523,
        0.0997517,
        -0.056583527,
        0.032123454,
        -0.017142424,
        0.00932362,
        0.0008668228,
    ],
    [
        0.0008668228,
        0.00932362,
        -0.017142424,
        0.032123454,
        -0.056583527,
        0.0997517,
        -0.19786523,
        0.77728695,
        0.46800914,
        -0.16937849,
        0.092368506,
        -0.054903906,
        0.032610413,
        -0.018393435,
        0.011624167,
        -0.00084414706,
    ],
    [
        0.0045664078,
        0.0011746491,
        -0.0038833444,
        0.010066314,
        -0.020976448,
        0.041737236,
        -0.09588982,
        0.9658293,
        0.14391337,
        -0.06576007,
        0.039558638,
        -0.02550141,
        0.016510226,
        -0.010105557,
        0.009057472,
        -0.0011846724,
    ],
];
/// Reverses each branch so that tap `j` lines up with the `j`th oldest of the
/// newest `TAPS` input frames.
const fn oldest_first<const L: usize>(table: &[[f32; TAPS]]) -> [[f32; TAPS]; L] {
    let mut out = [[0.0; TAPS]; L];
    let mut phase = 0;
    while phase < L {
        let mut tap = 0;
        while tap < TAPS {
            out[phase][tap] = table[phase][TAPS - 1 - tap];
            tap += 1;
        }
        phase += 1;
    }
    out
}

/// Stereo `L`:`M` upsampler (`L` output frames for every `M` input frames).
pub(crate) struct RationalUpsampler<const L: usize, const M: usize> {
    /// Each input sample is written twice, `TAPS` apart, so the newest `TAPS`
    /// samples are always one contiguous run, oldest first.
    left: [f32; 2 * TAPS],
    right: [f32; 2 * TAPS],
    /// Index of the oldest of the newest `TAPS` samples.
    start: usize,
    /// Position of the current output between input frames, in `1/L` steps.
    phase: usize,
    needs_input: bool,
}

impl<const L: usize, const M: usize> Default for RationalUpsampler<L, M> {
    fn default() -> Self {
        Self {
            left: [0.0; 2 * TAPS],
            right: [0.0; 2 * TAPS],
            start: 0,
            phase: 0,
            needs_input: true,
        }
    }
}

impl<const L: usize, const M: usize> RationalUpsampler<L, M> {
    const WEIGHTS: [[f32; TAPS]; L] = oldest_first::<L>(match (L, M) {
        (3, 2) => &THREE_TO_TWO,
        (4, 3) => &FOUR_TO_THREE,
        _ => panic!("no coefficient table for this ratio"),
    });

    /// The DSP rate for a given output rate.
    pub(crate) fn input_rate(output_rate: f32) -> f32 {
        output_rate * M as f32 / L as f32
    }

    pub(crate) const fn needs_input(&self) -> bool {
        self.needs_input
    }

    pub(crate) fn submit(&mut self, frame: (f32, f32)) {
        let start = self.start % TAPS;
        self.left[start] = frame.0;
        self.left[start + TAPS] = frame.0;
        self.right[start] = frame.1;
        self.right[start + TAPS] = frame.1;
        self.start = (start + 1) % TAPS;
        self.needs_input = false;
    }

    #[inline]
    pub(crate) fn output(&self) -> (f32, f32) {
        let weights = &Self::WEIGHTS[self.phase % L];
        let start = self.start % TAPS;
        let left = &self.left[start..start + TAPS];
        let right = &self.right[start..start + TAPS];
        // Two accumulators per channel halve the dependent multiply-add chain.
        let (mut left_even, mut left_odd, mut right_even, mut right_odd) = (0.0, 0.0, 0.0, 0.0);
        for pair in 0..TAPS / 2 {
            let (even, odd) = (2 * pair, 2 * pair + 1);
            left_even += left[even] * weights[even];
            left_odd += left[odd] * weights[odd];
            right_even += right[even] * weights[even];
            right_odd += right[odd] * weights[odd];
        }
        (left_even + left_odd, right_even + right_odd)
    }

    pub(crate) fn advance(&mut self) {
        self.phase += M;
        if self.phase >= L {
            self.phase -= L;
            self.needs_input = true;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    use super::RationalUpsampler;

    type ThreeToTwo = RationalUpsampler<3, 2>;
    type FourToThree = RationalUpsampler<4, 3>;

    const OUTPUT_RATE: f64 = 48_000.0;

    /// Renders `seconds` of a sine through the upsampler; returns the output
    /// after the first half (the filter has settled long before).
    fn upsample_sine<const L: usize, const M: usize>(frequency: f64, seconds: f64) -> Vec<f32> {
        let input_rate = OUTPUT_RATE * M as f64 / L as f64;
        let mut upsampler = RationalUpsampler::<L, M>::default();
        let frames = (OUTPUT_RATE * seconds) as usize;
        let mut input_index = 0usize;
        let mut output = Vec::with_capacity(frames);
        for _ in 0..frames {
            if upsampler.needs_input() {
                let value = (core::f64::consts::TAU * frequency * input_index as f64 / input_rate)
                    .sin() as f32;
                upsampler.submit((value, -value));
                input_index += 1;
            }
            output.push(upsampler.output().0);
            upsampler.advance();
        }
        output.split_off(frames / 2)
    }

    /// Amplitude of `frequency` over a window of whole cycles.
    fn amplitude(samples: &[f32], frequency: f64) -> f64 {
        let step = core::f64::consts::TAU * frequency / OUTPUT_RATE;
        let (sin_sum, cos_sum) = samples.iter().enumerate().fold(
            (0.0f64, 0.0f64),
            |(sin_sum, cos_sum), (index, &value)| {
                let phase = step * index as f64;
                (
                    sin_sum + f64::from(value) * phase.sin(),
                    cos_sum + f64::from(value) * phase.cos(),
                )
            },
        );
        2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / samples.len() as f64
    }

    fn db(value: f64) -> f64 {
        20.0 * value.log10()
    }

    /// Output frequencies a tone at `frequency` (input rate `L/M` below 48 kHz)
    /// images to inside the output band.
    fn images(frequency: f64, input_rate: f64) -> Vec<f64> {
        let mut images = Vec::new();
        for k in 1..8 {
            for candidate in [
                k as f64 * input_rate - frequency,
                k as f64 * input_rate + frequency,
            ] {
                // Fold to the output band.
                let folded = candidate.rem_euclid(OUTPUT_RATE);
                let folded = if folded > OUTPUT_RATE / 2.0 {
                    OUTPUT_RATE - folded
                } else {
                    folded
                };
                if (folded - frequency).abs() > 1.0 && folded > 1.0 && !images.contains(&folded) {
                    images.push(folded);
                }
            }
        }
        images
    }

    fn check_response<const L: usize, const M: usize>(
        flat_to: f64,
        ripple_db: f64,
        minus_3db_above: f64,
        image_floor_db: f64,
    ) {
        let input_rate = OUTPUT_RATE * M as f64 / L as f64;
        // One second: every test frequency is a whole number of cycles in the
        // half-second window.
        for frequency in [
            100.0, 1_000.0, 5_000.0, 8_000.0, 10_000.0, 12_000.0, flat_to,
        ] {
            let output = upsample_sine::<L, M>(frequency, 1.0);
            let gain = db(amplitude(&output, frequency));
            assert!(
                gain.abs() < ripple_db,
                "{L}:{M} {frequency} Hz: gain {gain:.3} dB"
            );
            for image in images(frequency, input_rate) {
                let level = db(amplitude(&output, image));
                assert!(
                    level < image_floor_db,
                    "{L}:{M} {frequency} Hz: image at {image} Hz is {level:.1} dB"
                );
            }
        }
        let output = upsample_sine::<L, M>(minus_3db_above, 1.0);
        let gain = db(amplitude(&output, minus_3db_above));
        assert!(
            gain > -3.0,
            "{L}:{M} {minus_3db_above} Hz: gain {gain:.2} dB"
        );
    }

    #[test]
    fn three_to_two_is_flat_to_12_khz_and_rejects_images() {
        check_response::<3, 2>(12_000.0, 0.07, 14_000.0, -70.0);
    }

    #[test]
    fn four_to_three_is_flat_to_14_khz_and_rejects_images() {
        check_response::<4, 3>(14_000.0, 0.09, 16_500.0, -68.0);
    }

    #[test]
    fn three_to_two_renders_two_frames_for_every_three_outputs() {
        let mut upsampler = ThreeToTwo::default();
        let pattern: Vec<bool> = (0..6)
            .map(|_| {
                let needs = upsampler.needs_input();
                if needs {
                    upsampler.submit((0.0, 0.0));
                }
                upsampler.advance();
                needs
            })
            .collect();
        assert_eq!(pattern, [true, false, true, true, false, true]);
    }

    #[test]
    fn four_to_three_renders_three_frames_for_every_four_outputs() {
        let mut upsampler = FourToThree::default();
        let renders = (0..400)
            .filter(|_| {
                let needs = upsampler.needs_input();
                if needs {
                    upsampler.submit((0.0, 0.0));
                }
                upsampler.advance();
                needs
            })
            .count();
        assert_eq!(renders, 300);
    }

    #[test]
    fn dc_is_within_the_pass_band_ripple_on_every_phase_and_channels_stay_apart() {
        fn check<const L: usize, const M: usize>() {
            let mut upsampler = RationalUpsampler::<L, M>::default();
            for index in 0..200 {
                if upsampler.needs_input() {
                    upsampler.submit((1.0, -0.5));
                }
                let (left, right) = upsampler.output();
                upsampler.advance();
                if index > 40 {
                    assert!((left - 1.0).abs() < 0.01, "{L}:{M} left={left}");
                    assert!((right + 0.5).abs() < 0.005, "{L}:{M} right={right}");
                }
            }
        }
        check::<3, 2>();
        check::<4, 3>();
    }

    #[test]
    fn input_rates() {
        assert_eq!(ThreeToTwo::input_rate(48_000.0), 32_000.0);
        assert_eq!(FourToThree::input_rate(48_000.0), 36_000.0);
    }
}
