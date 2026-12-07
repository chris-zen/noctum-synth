//! Polyphase IIR half-band resampler for the filters' optional oversampling.
//!
//! Each 2x stage is a pair of allpass chains (Valenzuela and Constantinides),
//! the structure Laurent de Soras' HIIR uses. Up-sampling runs the input through
//! both chains to make the two output phases; down-sampling feeds one phase to
//! each chain and averages them. The response is flat in the audio band and the
//! images and aliases are attenuated by about 100 dB (first stage) and 70 dB or
//! more (second stage), instead of the zero-order hold and one- or two-pole
//! decimator the filters used before. The phase is not linear, as in an analog
//! anti-aliasing filter.
//!
//! Only oversampled runs use it: at 1x (the Daisy setting) nothing here runs.
//! Builds without `filter-oversampling` get a stateless stand-in instead,
//! since their filters never leave the base rate.

use crate::math::{WideF32, vector::Vectorised};

type V<const N: usize> = Vectorised<WideF32, N>;

#[cfg(feature = "filter-oversampling")]
/// First 2x stage: transition band 0.0417 of the doubled rate, 104 dB stop band.
/// At 48 kHz this passes 20 kHz flat and stops from 28 kHz.
const FIRST_STAGE_EVEN: [f32; 4] = [0.039_713_51, 0.295_352_83, 0.602_654_8, 0.845_266_9];
#[cfg(feature = "filter-oversampling")]
const FIRST_STAGE_ODD: [f32; 4] = [0.147_382_41, 0.454_002_2, 0.732_671_8, 0.948_280_9];
#[cfg(feature = "filter-oversampling")]
/// Second 2x stage: transition band 0.145 of the quadrupled rate. Everything
/// the first stage passes is in its pass band.
const SECOND_STAGE_EVEN: [f32; 3] = [0.041_942_25, 0.336_816_34, 0.832_733_1];
#[cfg(feature = "filter-oversampling")]
const SECOND_STAGE_ODD: [f32; 2] = [0.160_001, 0.559_124_4];

#[cfg(feature = "filter-oversampling")]
/// One chain of first-order allpass sections `(a + z^-1) / (1 + a z^-1)`.
///
/// Consecutive sections share a state: the previous output of one section is
/// the previous input of the next, so `S` sections keep `S + 1` values.
#[derive(Clone, Copy)]
struct AllpassChain<const N: usize, const S: usize, const STATES: usize> {
    previous: [V<N>; STATES],
}

#[cfg(feature = "filter-oversampling")]
impl<const N: usize, const S: usize, const STATES: usize> AllpassChain<N, S, STATES> {
    const ZERO: Self = Self {
        previous: [V::ZERO; STATES],
    };

    #[inline(always)]
    fn process(&mut self, input: V<N>, coefficients: &[f32; S]) -> V<N> {
        let mut value = input;
        for (section, &coefficient) in coefficients.iter().enumerate() {
            let output = (value - self.previous[section + 1]) * V::splat(coefficient)
                + self.previous[section];
            self.previous[section] = value;
            value = output;
        }
        self.previous[S] = value;
        value
    }

    fn reset_lane(&mut self, lane: usize) {
        for state in &mut self.previous {
            *state = state.replace_lane(lane, 0.0);
        }
    }
}

#[cfg(feature = "filter-oversampling")]
/// One 2x half-band stage, used for either direction.
#[derive(Clone, Copy)]
struct HalfbandStage<
    const N: usize,
    const EVEN: usize,
    const EVEN_STATES: usize,
    const ODD: usize,
    const ODD_STATES: usize,
> {
    even: AllpassChain<N, EVEN, EVEN_STATES>,
    odd: AllpassChain<N, ODD, ODD_STATES>,
}

#[cfg(feature = "filter-oversampling")]
impl<
    const N: usize,
    const EVEN: usize,
    const EVEN_STATES: usize,
    const ODD: usize,
    const ODD_STATES: usize,
> HalfbandStage<N, EVEN, EVEN_STATES, ODD, ODD_STATES>
{
    const ZERO: Self = Self {
        even: AllpassChain::ZERO,
        odd: AllpassChain::ZERO,
    };

    /// Two samples at the doubled rate, earlier first.
    #[inline(always)]
    fn upsample(&mut self, input: V<N>, even: &[f32; EVEN], odd: &[f32; ODD]) -> [V<N>; 2] {
        [self.even.process(input, even), self.odd.process(input, odd)]
    }

    /// One sample at the halved rate from two samples, earlier first.
    #[inline(always)]
    fn downsample(&mut self, input: [V<N>; 2], even: &[f32; EVEN], odd: &[f32; ODD]) -> V<N> {
        (self.even.process(input[1], even) + self.odd.process(input[0], odd)) * V::splat(0.5)
    }

    fn reset_lane(&mut self, lane: usize) {
        self.even.reset_lane(lane);
        self.odd.reset_lane(lane);
    }
}

#[cfg(feature = "filter-oversampling")]
type FirstStage<const N: usize> = HalfbandStage<N, 4, 5, 4, 5>;
#[cfg(feature = "filter-oversampling")]
type SecondStage<const N: usize> = HalfbandStage<N, 3, 4, 2, 3>;

#[cfg(feature = "filter-oversampling")]
#[derive(Clone, Copy)]
struct Stages<const N: usize> {
    up_first: FirstStage<N>,
    up_second: SecondStage<N>,
    down_first: FirstStage<N>,
    down_second: SecondStage<N>,
}

#[cfg(feature = "filter-oversampling")]
impl<const N: usize> Stages<N> {
    const ZERO: Self = Self {
        up_first: FirstStage::ZERO,
        up_second: SecondStage::ZERO,
        down_first: FirstStage::ZERO,
        down_second: SecondStage::ZERO,
    };

    fn reset_lane(&mut self, lane: usize) {
        self.up_first.reset_lane(lane);
        self.up_second.reset_lane(lane);
        self.down_first.reset_lane(lane);
        self.down_second.reset_lane(lane);
    }

    #[inline(always)]
    fn upsample(&mut self, input: V<N>, factor: usize) -> [V<N>; 4] {
        let [first, second] = self
            .up_first
            .upsample(input, &FIRST_STAGE_EVEN, &FIRST_STAGE_ODD);
        if factor == 2 {
            return [first, second, V::ZERO, V::ZERO];
        }
        let [a, b] = self
            .up_second
            .upsample(first, &SECOND_STAGE_EVEN, &SECOND_STAGE_ODD);
        let [c, d] = self
            .up_second
            .upsample(second, &SECOND_STAGE_EVEN, &SECOND_STAGE_ODD);
        [a, b, c, d]
    }

    #[inline(always)]
    fn downsample(&mut self, samples: [V<N>; 4], factor: usize) -> V<N> {
        let pair = if factor == 2 {
            [samples[0], samples[1]]
        } else {
            [
                self.down_second.downsample(
                    [samples[0], samples[1]],
                    &SECOND_STAGE_EVEN,
                    &SECOND_STAGE_ODD,
                ),
                self.down_second.downsample(
                    [samples[2], samples[3]],
                    &SECOND_STAGE_EVEN,
                    &SECOND_STAGE_ODD,
                ),
            ]
        };
        self.down_first
            .downsample(pair, &FIRST_STAGE_EVEN, &FIRST_STAGE_ODD)
    }
}

/// Up- and down-sampler for 2x and 4x oversampling of a vector of lanes.
///
/// Without `filter-oversampling` it holds nothing: the filters then never ask
/// for more than one sample per base-rate sample.
#[derive(Clone, Copy)]
pub(super) struct Resampler<const N: usize> {
    #[cfg(feature = "filter-oversampling")]
    stages: Stages<N>,
}

impl<const N: usize> Default for Resampler<N> {
    fn default() -> Self {
        Self {
            #[cfg(feature = "filter-oversampling")]
            stages: Stages::ZERO,
        }
    }
}

impl<const N: usize> Resampler<N> {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn reset_lane(&mut self, lane: usize) {
        #[cfg(feature = "filter-oversampling")]
        self.stages.reset_lane(lane);
        #[cfg(not(feature = "filter-oversampling"))]
        let _ = lane;
    }

    /// `factor` samples at the oversampled rate (2 or 4; the rest are zero).
    #[inline(always)]
    pub(super) fn upsample(&mut self, input: V<N>, factor: usize) -> [V<N>; 4] {
        #[cfg(feature = "filter-oversampling")]
        return self.stages.upsample(input, factor);
        #[cfg(not(feature = "filter-oversampling"))]
        {
            let _ = factor;
            [input, V::ZERO, V::ZERO, V::ZERO]
        }
    }

    /// One sample at the base rate from the first `factor` samples (2 or 4).
    #[inline(always)]
    pub(super) fn downsample(&mut self, samples: [V<N>; 4], factor: usize) -> V<N> {
        #[cfg(feature = "filter-oversampling")]
        return self.stages.downsample(samples, factor);
        #[cfg(not(feature = "filter-oversampling"))]
        {
            let _ = factor;
            samples[0]
        }
    }
}

#[cfg(all(test, feature = "filter-oversampling"))]
mod tests {
    extern crate std;
    use std::vec::Vec;

    use crate::math::WideF32;

    use super::{Resampler, V};

    const SAMPLE_RATE: f32 = 48_000.0;
    /// A tenth of a second: a whole number of cycles of every test frequency.
    const MEASURED_SAMPLES: usize = 4_800;

    #[test]
    fn round_trip_is_flat_across_the_audio_band() {
        for factor in [2, 4] {
            for frequency in [50.0, 1_000.0, 10_000.0, 18_000.0, 20_000.0] {
                let gain = round_trip_gain(frequency, factor);
                assert!(
                    (gain - 1.0).abs() < 0.002,
                    "factor {factor}, {frequency} Hz: gain {gain}"
                );
            }
        }
    }

    #[test]
    fn upsampling_rejects_images() {
        for factor in [2, 4] {
            for frequency in [1_000.0, 10_000.0, 19_000.0] {
                let image = upsampled_image_level(frequency, factor);
                assert!(
                    image < 1.0e-4,
                    "factor {factor}, {frequency} Hz: image level {image}"
                );
            }
        }
    }

    #[test]
    fn downsampling_rejects_content_above_the_base_band() {
        for factor in [2, 4] {
            // Folds to 20 kHz, 14 kHz and 6 kHz at the base rate.
            for frequency in [28_000.0, 34_000.0, 42_000.0] {
                let alias = downsampled_alias_level(frequency, factor);
                assert!(
                    alias < 1.0e-4,
                    "factor {factor}, {frequency} Hz: alias level {alias}"
                );
            }
        }
    }

    #[test]
    fn lanes_are_independent() {
        let mut together = Resampler::<1>::default();
        let mut alone = Resampler::<1>::default();
        for index in 0..256 {
            let value = (index as f32 * 0.37).sin();
            let lanes = WideF32::new(core::array::from_fn(|lane| {
                if lane == 0 {
                    value
                } else {
                    -3.0 * value + lane as f32
                }
            }));
            let mixed = together.upsample(V::from_registers([lanes]), 4);
            let single = alone.upsample(V::splat(value), 4);
            let mixed = together.downsample(mixed, 4);
            let single = alone.downsample(single, 4);
            assert_eq!(mixed.lane(0).to_bits(), single.lane(0).to_bits());
        }
    }

    fn round_trip_gain(frequency: f32, factor: usize) -> f32 {
        let mut resampler = Resampler::<1>::default();
        let output: Vec<f32> = (0..2 * MEASURED_SAMPLES)
            .map(|index| {
                let input = sine(frequency, SAMPLE_RATE, index);
                let up = resampler.upsample(V::splat(input), factor);
                resampler.downsample(up, factor).lane(0)
            })
            .collect();
        amplitude(&output[MEASURED_SAMPLES..], frequency, SAMPLE_RATE)
    }

    fn upsampled_image_level(frequency: f32, factor: usize) -> f32 {
        let mut resampler = Resampler::<1>::default();
        let mut output = Vec::with_capacity(2 * MEASURED_SAMPLES * factor);
        for index in 0..2 * MEASURED_SAMPLES {
            let up = resampler.upsample(V::splat(sine(frequency, SAMPLE_RATE, index)), factor);
            output.extend(up[..factor].iter().map(|value| value.lane(0)));
        }
        let rate = SAMPLE_RATE * factor as f32;
        amplitude(
            &output[MEASURED_SAMPLES * factor..],
            SAMPLE_RATE - frequency,
            rate,
        )
    }

    fn downsampled_alias_level(frequency: f32, factor: usize) -> f32 {
        let mut resampler = Resampler::<1>::default();
        let rate = SAMPLE_RATE * factor as f32;
        let output: Vec<f32> = (0..2 * MEASURED_SAMPLES)
            .map(|index| {
                let up = core::array::from_fn(|phase| {
                    if phase < factor {
                        V::splat(sine(frequency, rate, index * factor + phase))
                    } else {
                        V::ZERO
                    }
                });
                resampler.downsample(up, factor).lane(0)
            })
            .collect();
        amplitude(
            &output[MEASURED_SAMPLES..],
            (SAMPLE_RATE - frequency).abs(),
            SAMPLE_RATE,
        )
    }

    fn sine(frequency: f32, rate: f32, index: usize) -> f32 {
        (core::f64::consts::TAU * f64::from(frequency) * index as f64 / f64::from(rate)).sin()
            as f32
    }

    /// Amplitude of `frequency` over a window of whole cycles.
    fn amplitude(samples: &[f32], frequency: f32, rate: f32) -> f32 {
        let step = core::f64::consts::TAU * f64::from(frequency) / f64::from(rate);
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
        (2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / samples.len() as f64) as f32
    }
}
