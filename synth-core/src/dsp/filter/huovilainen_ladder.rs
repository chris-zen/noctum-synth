//! Corrected-tuning Huovilainen nonlinear ladder reference.

use crate::{
    dsp::filter::{
        BankModel, FilterBankFrame, FilterFrame, MAX_CUTOFF_HZ, MIN_CUTOFF_HZ,
        SELF_OSC_RESONANCE_START, coefficient_cache::CoefficientCache,
    },
    math::{
        F32, WideF32,
        vector::{Vectorised, unrolled},
    },
};

type V<const N: usize> = Vectorised<WideF32, N>;

const TWO_POLE_MAX_RESONANCE: f32 = 1.5;
const FOUR_POLE_MAX_LINEAR_RESONANCE: f32 = 3.75;
const FOUR_POLE_SELF_OSC_START_RESONANCE: f32 = 4.07;
const FOUR_POLE_SELF_OSC_MAX_RESONANCE: f32 = 4.57;
const FOUR_POLE_MAX_EFFECTIVE_RESONANCE: f32 = 4.85;
const RESONANCE_BASS_COMP: f32 = 1.22;
const THERMAL_DRIVE: f32 = 0.238;
const SELF_OSC_MAKEUP_CORRECTION_SCALE: f32 = 4.0;
const SELF_OSC_MAX_OUTPUT_MAKEUP: f32 = 1.25;
const SELF_OSC_PITCH_TUNING_CENTS: f32 = 64.0;
const SELF_OSC_EXCITATION: f32 = 1.0e-7;
const RATIONAL_TANH_INPUT_LIMIT: f32 = 3.2;

#[derive(Clone, Copy, Debug, Default)]
struct StaticCoefficientCache {
    key: [u32; 2],
    tune: f32,
    amplitude_correction: f32,
}

/// Coefficients of one register, as cached.
#[derive(Clone, Copy, Default)]
struct Coefficients {
    tune: WideF32,
    amplitude_correction: WideF32,
}

/// Coefficients of every register.
#[derive(Clone, Copy)]
struct BankCoefficients<const N: usize> {
    tune: V<N>,
    amplitude_correction: V<N>,
}

/// Four Euler-integrated nonlinear ladder stages with a half-sample feedback delay.
pub(super) struct HuovilainenLadder<const N: usize> {
    self_osc_pitch_tuning_cents: f32,
    static_coefficient_cache: [StaticCoefficientCache; N],
    coefficient_cache: [CoefficientCache<Coefficients>; N],
    stage: [V<N>; 4],
    saturated_stage: [V<N>; 3],
    half_sample_feedback: V<N>,
}

impl<const N: usize> Default for HuovilainenLadder<N> {
    fn default() -> Self {
        Self {
            self_osc_pitch_tuning_cents: SELF_OSC_PITCH_TUNING_CENTS,
            static_coefficient_cache: [StaticCoefficientCache::default(); N],
            coefficient_cache: [CoefficientCache::default(); N],
            stage: [V::ZERO; 4],
            saturated_stage: [V::ZERO; 3],
            half_sample_feedback: V::ZERO,
        }
    }
}

impl<const N: usize> HuovilainenLadder<N> {
    fn reset(&mut self) {
        self.stage = [V::ZERO; 4];
        self.saturated_stage = [V::ZERO; 3];
        self.half_sample_feedback = V::ZERO;
    }

    fn reset_lane(&mut self, lane: usize) {
        for state in self
            .stage
            .iter_mut()
            .chain(self.saturated_stage.iter_mut())
            .chain(core::iter::once(&mut self.half_sample_feedback))
        {
            *state = state.replace_lane(lane, 0.0);
        }
    }

    fn process(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        // The paper recommends at least 2x, but the experiment's quality
        // setting is global: Off remains 1x and never changes with resonance.
        let factor = frame.oversampling.factor(frame.sample_rate);
        let processing_rate = frame.sample_rate * factor as f32;
        let coefficients = self.coefficients(frame, processing_rate);
        let mut output = V::ZERO;
        for _ in 0..factor {
            output = self.process_subsample(frame, &coefficients);
        }
        output
    }

    fn process_subsample(
        &mut self,
        frame: &FilterBankFrame<N>,
        coefficients: &BankCoefficients<N>,
    ) -> V<N> {
        let amount = if frame.poles == 4 {
            self_oscillation_amount(frame.resonance_control)
        } else {
            V::ZERO
        };
        let feedback = if frame.poles == 2 {
            frame.shaped_resonance * V::splat(TWO_POLE_MAX_RESONANCE)
        } else {
            self_oscillation_feedback(
                frame.shaped_resonance * V::splat(FOUR_POLE_MAX_LINEAR_RESONANCE),
                amount,
            )
        } * coefficients.amplitude_correction;
        let feedback = if frame.poles == 4 {
            // The Euler ladder develops a strong sub-Nyquist limit cycle when
            // the published amplitude correction is combined with the
            // experiment's extended resonance range at high 1x cutoffs.
            feedback.min(V::splat(FOUR_POLE_MAX_EFFECTIVE_RESONANCE))
        } else {
            feedback
        };
        let compensated_input = if frame.poles == 4 {
            frame.input
                * (V::splat(1.0)
                    + frame.shaped_resonance
                        * V::splat(FOUR_POLE_MAX_LINEAR_RESONANCE * RESONANCE_BASS_COMP))
        } else {
            frame.input
        };
        let input = compensated_input - feedback * self.half_sample_feedback
            + self_oscillation_excitation(amount);
        let previous_tap = if frame.poles == 2 {
            self.stage[1]
        } else {
            self.stage[3]
        };

        // Huovilainen's serial cascade uses five saturation evaluations: the
        // differential input, the three new intermediate stages, and the old
        // fourth stage. Saturated intermediate states are cached between steps.
        let saturated_input = normalized_rational_tanh(input);
        let y0 = self.stage[0] + coefficients.tune * (saturated_input - self.saturated_stage[0]);
        let saturated_y0 = normalized_rational_tanh(y0);
        let y1 = self.stage[1] + coefficients.tune * (saturated_y0 - self.saturated_stage[1]);
        let saturated_y1 = normalized_rational_tanh(y1);
        let y2 = self.stage[2] + coefficients.tune * (saturated_y1 - self.saturated_stage[2]);
        let saturated_y2 = normalized_rational_tanh(y2);
        let y3 = self.stage[3]
            + coefficients.tune * (saturated_y2 - normalized_rational_tanh(self.stage[3]));

        self.stage = [y0, y1, y2, y3];
        self.saturated_stage = [saturated_y0, saturated_y1, saturated_y2];
        let output = if frame.poles == 2 { y1 } else { y3 };
        self.half_sample_feedback = (output + previous_tap) * V::splat(0.5);
        self.half_sample_feedback
            * self_oscillation_output_makeup(amount, coefficients.amplitude_correction)
    }

    /// The coefficients of every register, each from its own controls and cache.
    #[inline(always)]
    fn coefficients(
        &mut self,
        frame: &FilterBankFrame<N>,
        processing_rate: f32,
    ) -> BankCoefficients<N> {
        let registers: [Coefficients; N] = unrolled(|register| {
            self.register_coefficients(register, frame.register(register), processing_rate)
        });
        BankCoefficients {
            tune: V::from_registers(unrolled(|register| registers[register].tune)),
            amplitude_correction: V::from_registers(unrolled(|register| {
                registers[register].amplitude_correction
            })),
        }
    }

    #[inline(always)]
    fn register_coefficients(
        &mut self,
        register: usize,
        frame: FilterFrame,
        processing_rate: f32,
    ) -> Coefficients {
        if frame.static_cutoff {
            let coefficients = self.static_coefficients(register, &frame, processing_rate);
            return Coefficients {
                tune: WideF32::splat(coefficients.0),
                amplitude_correction: WideF32::splat(coefficients.1),
            };
        }

        if let Some(value) = self.coefficient_cache[register].lookup(&frame, processing_rate) {
            return value;
        }

        let max_cutoff = (processing_rate * 0.45).min(MAX_CUTOFF_HZ);
        let pitch_semitones = if frame.poles == 4 {
            smoothstep(self_oscillation_amount(V::<1>::from_registers([
                frame.resonance_control
            ]))) * V::splat(self.self_osc_pitch_tuning_cents / 100.0)
        } else {
            V::<1>::ZERO
        };
        let scale = ((V::<1>::from_registers([frame.cutoff_mod_semitones]) + pitch_semitones)
            * V::splat(1.0 / 12.0))
        .exp2();
        let (tune, amplitude_correction) = coefficients_from_cutoff(
            (V::<1>::splat(frame.cutoff_hz) * scale)
                .clamp(V::splat(MIN_CUTOFF_HZ), V::splat(max_cutoff)),
            processing_rate,
        );
        let value = Coefficients {
            tune: tune.registers()[0],
            amplitude_correction: amplitude_correction.registers()[0],
        };
        self.coefficient_cache[register].store(&frame, processing_rate, value)
    }

    fn invalidate_coefficients(&mut self) {
        self.static_coefficient_cache = [StaticCoefficientCache::default(); N];
        for cache in &mut self.coefficient_cache {
            cache.invalidate();
        }
    }

    fn static_coefficients(
        &mut self,
        register: usize,
        frame: &FilterFrame,
        processing_rate: f32,
    ) -> (f32, f32) {
        let pitch_cents = if frame.poles == 4 {
            smoothstep(self_oscillation_amount(V::<1>::from_registers([
                frame.resonance_control
            ])))
            .lane(0)
                * self.self_osc_pitch_tuning_cents
        } else {
            0.0
        };
        let key = [processing_rate.to_bits(), pitch_cents.to_bits()];
        let cache = &self.static_coefficient_cache[register];
        if cache.key == key {
            return (cache.tune, cache.amplitude_correction);
        }

        let max_cutoff = (processing_rate * 0.45).min(MAX_CUTOFF_HZ);
        let cutoff = (frame.cutoff_hz * F32(pitch_cents / 1200.0).exp2().as_f32())
            .clamp(MIN_CUTOFF_HZ, max_cutoff);
        // The published correction polynomials use cutoff / sample rate.
        // Only the exponential contains the full 2*pi factor.
        let normalized = cutoff / processing_rate;
        let frequency_correction = frequency_correction_scalar(normalized);
        let tune = 1.0
            - F32(2.0)
                .powf(F32(-core::f32::consts::TAU
                    * normalized
                    * frequency_correction
                    * core::f32::consts::LOG2_E))
                .as_f32();
        let amplitude_correction = amplitude_correction_scalar(normalized);
        self.static_coefficient_cache[register] = StaticCoefficientCache {
            key,
            tune,
            amplitude_correction,
        };
        (tune, amplitude_correction)
    }
}

impl<const N: usize> BankModel<N> for HuovilainenLadder<N> {
    fn reset(&mut self) {
        HuovilainenLadder::reset(self);
    }

    fn reset_lane(&mut self, lane: usize) {
        HuovilainenLadder::reset_lane(self, lane);
    }

    fn invalidate_coefficients(&mut self) {
        HuovilainenLadder::invalidate_coefficients(self);
    }

    fn clear_oversampling_state(&mut self) {}

    fn set_self_osc_pitch_tuning_cents(&mut self, cents: f32) {
        self.self_osc_pitch_tuning_cents = cents.clamp(-1200.0, 1200.0);
        self.invalidate_coefficients();
    }

    fn self_osc_pitch_tuning_cents(&self) -> f32 {
        self.self_osc_pitch_tuning_cents
    }

    // With every model compiled in, the kernels stay separate functions behind the
    // dispatch; with a single model the kernel is inlined into its caller.
    #[cfg_attr(feature = "filter-all", inline(never))]
    #[cfg_attr(not(feature = "filter-all"), inline(always))]
    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        HuovilainenLadder::process(self, frame)
    }
}

fn coefficients_from_cutoff<const N: usize>(cutoff: V<N>, processing_rate: f32) -> (V<N>, V<N>) {
    let normalized = cutoff * V::splat(1.0 / processing_rate);
    let normalized2 = normalized * normalized;
    let frequency_correction = V::splat(1.873) * normalized2 * normalized
        + V::splat(0.4955) * normalized2
        - V::splat(0.6490) * normalized
        + V::splat(0.9988);
    let exponent = -V::splat(core::f32::consts::TAU * core::f32::consts::LOG2_E)
        * normalized
        * frequency_correction;
    let tune = V::splat(1.0) - exponent.exp2();
    let amplitude_correction =
        -V::splat(3.9364) * normalized2 + V::splat(1.8409) * normalized + V::splat(0.9968);
    (tune, amplitude_correction)
}

fn frequency_correction_scalar(normalized: f32) -> f32 {
    let normalized2 = normalized * normalized;
    1.873 * normalized2 * normalized + 0.4955 * normalized2 - 0.6490 * normalized + 0.9988
}

fn amplitude_correction_scalar(normalized: f32) -> f32 {
    -3.9364 * normalized * normalized + 1.8409 * normalized + 0.9968
}

fn self_oscillation_amount<const N: usize>(resonance_control: V<N>) -> V<N> {
    ((resonance_control - V::splat(SELF_OSC_RESONANCE_START))
        / V::splat(1.0 - SELF_OSC_RESONANCE_START))
    .clamp(V::ZERO, V::splat(1.0))
}

fn self_oscillation_feedback<const N: usize>(linear: V<N>, amount: V<N>) -> V<N> {
    let transition = smoothstep(amount);
    let target = V::splat(FOUR_POLE_SELF_OSC_START_RESONANCE)
        + transition
            * V::splat(FOUR_POLE_SELF_OSC_MAX_RESONANCE - FOUR_POLE_SELF_OSC_START_RESONANCE);
    linear + (target - linear) * transition
}

fn self_oscillation_output_makeup<const N: usize>(
    amount: V<N>,
    amplitude_correction: V<N>,
) -> V<N> {
    let maximum_makeup = V::splat(1.0)
        + ((amplitude_correction - V::splat(0.9968)) * V::splat(SELF_OSC_MAKEUP_CORRECTION_SCALE))
            .clamp(V::ZERO, V::splat(SELF_OSC_MAX_OUTPUT_MAKEUP - 1.0));
    V::splat(1.0) + smoothstep(amount) * (maximum_makeup - V::splat(1.0))
}

fn self_oscillation_excitation<const N: usize>(amount: V<N>) -> V<N> {
    amount
        * amount
        * V::splat(SELF_OSC_EXCITATION)
        * V::from_registers(
            [WideF32::new(core::array::from_fn(|lane| {
                [1.0, -0.75, 0.5, -0.25][lane % 4]
            })); N],
        )
}

fn normalized_rational_tanh<const N: usize>(value: V<N>) -> V<N> {
    let x = (value * V::splat(THERMAL_DRIVE)).clamp(
        V::splat(-RATIONAL_TANH_INPUT_LIMIT),
        V::splat(RATIONAL_TANH_INPUT_LIMIT),
    );
    let x2 = x * x;
    let numerator = V::splat(135_135.0) + x2 * (V::splat(17_325.0) + x2 * (V::splat(378.0) + x2));
    let denominator = V::splat(135_135.0)
        + x2 * (V::splat(62_370.0) + x2 * (V::splat(3_150.0) + x2 * V::splat(28.0)));
    x * (numerator / denominator) / V::splat(THERMAL_DRIVE)
}

fn smoothstep<const N: usize>(value: V<N>) -> V<N> {
    let value = value.clamp(V::ZERO, V::splat(1.0));
    value * value * (V::splat(3.0) - V::splat(2.0) * value)
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn published_correction_polynomials_match_reference_points() {
        assert!((frequency_correction_scalar(0.0) - 0.9988).abs() < 1.0e-7);
        assert!((amplitude_correction_scalar(0.0) - 0.9968).abs() < 1.0e-7);
        assert!((frequency_correction_scalar(0.25) - 0.896_784_4).abs() < 1.0e-6);
        assert!((amplitude_correction_scalar(0.25) - 1.211).abs() < 1.0e-6);
        assert!(amplitude_correction_scalar(0.45) > 1.0);
    }

    #[test]
    fn coefficient_mapping_uses_cutoff_over_processing_rate() {
        let (tune, amplitude_correction) =
            coefficients_from_cutoff(V::<1>::splat(12_000.0), 48_000.0);
        let expected_tune = 1.0 - libm::expf(-core::f32::consts::TAU * 0.25 * 0.896_784_4);
        assert!((tune.lane(0) - expected_tune).abs() < 1.0e-6);
        assert!((amplitude_correction.lane(0) - 1.211).abs() < 1.0e-6);
    }

    #[cfg(not(feature = "wide-1"))]
    #[test]
    #[cfg(feature = "wide-4")]
    fn rational_tanh_is_odd_bounded_and_monotonic() {
        let input = V::<1>::from_registers([WideF32::new(core::array::from_fn(|i| {
            [-3.2, -0.5, 0.5, 3.2][i % 4]
        }))]);
        let output = normalized_rational_tanh(input).registers()[0].to_array();
        assert!(output.windows(2).all(|pair| pair[1] > pair[0]));
        assert!((output[0] + output[3]).abs() < 1.0e-6);
        assert!((output[1] + output[2]).abs() < 1.0e-6);
        assert!(
            output
                .iter()
                .all(|value| value.abs() <= 1.0 / THERMAL_DRIVE)
        );
    }

    #[test]
    fn rational_tanh_matches_normalized_libm_reference() {
        let mut maximum_error = 0.0f32;
        for index in 0..=4096 {
            let fraction = index as f32 / 4096.0;
            let input = (-RATIONAL_TANH_INPUT_LIMIT + 2.0 * RATIONAL_TANH_INPUT_LIMIT * fraction)
                / THERMAL_DRIVE;
            let actual = normalized_rational_tanh(V::<1>::splat(input)).lane(0);
            let expected = libm::tanhf(input * THERMAL_DRIVE) / THERMAL_DRIVE;
            maximum_error = maximum_error.max((actual - expected).abs());
        }
        assert!(maximum_error < 1.0e-3, "maximum error={maximum_error}");
    }

    use crate::dsp::filter::{Filter, FilterOversampling, FilterType};
    use crate::math::WideF32;

    extern crate std;
    use std::vec::Vec;

    const SAMPLE_RATE: f32 = 48_000.0;
    const CUTOFF_HZ: f32 = 440.0;

    fn filter(
        filter_type: FilterType,
        cutoff: f32,
        resonance: f32,
        poles: u8,
        oversampling: FilterOversampling,
    ) -> Filter {
        let mut filter = Filter::new(filter_type);
        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(poles);
        filter.set_oversampling(oversampling);
        filter
    }

    fn process(filter: &mut Filter, input: WideF32, note: WideF32, sample_rate: f32) -> WideF32 {
        filter.process(
            input,
            note,
            WideF32::ZERO,
            WideF32::splat(1.0),
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            sample_rate,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn sine_gain(
        filter_type: FilterType,
        sample_rate: f32,
        frequency: f32,
        cutoff: f32,
        resonance: f32,
        poles: u8,
        oversampling: FilterOversampling,
        amplitude: f32,
    ) -> f32 {
        let mut filter = filter(filter_type, cutoff, resonance, poles, oversampling);
        let step = core::f32::consts::TAU * frequency / sample_rate;
        let frames = (sample_rate * 0.1) as usize;
        let mut phase = 0.0f32;
        for _ in 0..frames {
            let _ = process(
                &mut filter,
                WideF32::splat(phase.sin() * amplitude),
                WideF32::splat(69.0),
                sample_rate,
            );
            phase += step;
        }
        let mut sin_sum = 0.0;
        let mut cos_sum = 0.0;
        for _ in 0..frames {
            let sine = phase.sin();
            let output = process(
                &mut filter,
                WideF32::splat(sine * amplitude),
                WideF32::splat(69.0),
                sample_rate,
            )
            .to_array()[0];
            sin_sum += output * sine;
            cos_sum += output * phase.cos();
            phase += step;
        }
        2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / frames as f32 / amplitude
    }

    fn tail(
        filter_type: FilterType,
        cutoff: f32,
        resonance: f32,
        oversampling: FilterOversampling,
        kick: bool,
    ) -> Vec<f32> {
        let mut filter = filter(filter_type, cutoff, resonance, 4, oversampling);
        if kick {
            for _ in 0..128 {
                let _ = process(
                    &mut filter,
                    WideF32::splat(0.1),
                    WideF32::splat(69.0),
                    SAMPLE_RATE,
                );
            }
        }
        let mut samples = Vec::with_capacity(48_000);
        for _ in 0..48_000 {
            samples.push(
                process(
                    &mut filter,
                    WideF32::ZERO,
                    WideF32::splat(69.0),
                    SAMPLE_RATE,
                )
                .to_array()[0],
            );
        }
        samples
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn pitch(samples: &[f32]) -> f32 {
        let mut crossings = 0usize;
        let mut first = None;
        let mut last = None;
        for (index, pair) in samples.windows(2).enumerate() {
            if pair[0] <= 0.0 && pair[1] > 0.0 {
                crossings += 1;
                first.get_or_insert(index);
                last = Some(index);
            }
        }
        match (first, last) {
            (Some(first), Some(last)) if crossings > 1 => {
                (crossings - 1) as f32 * SAMPLE_RATE / (last - first) as f32
            }
            _ => 0.0,
        }
    }

    fn projected_amplitude(samples: &[f32], frequency: f32) -> f32 {
        let step = core::f32::consts::TAU * frequency / SAMPLE_RATE;
        let mut phase = 0.0f32;
        let mut sin_sum = 0.0;
        let mut cos_sum = 0.0;
        for &sample in samples {
            sin_sum += sample * phase.sin();
            cos_sum += sample * phase.cos();
            phase += step;
        }
        2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / samples.len() as f32
    }

    #[test]
    #[cfg(feature = "filter-distributed-newton")]
    fn huovilainen_is_available_with_corrected_response_and_slopes() {
        assert!(FilterType::HuovilainenLadder.is_implemented());
        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for (poles, expected) in [(2, 11.0..=12.5), (4, 22.0..=24.5)] {
                let lower = sine_gain(
                    FilterType::HuovilainenLadder,
                    sample_rate,
                    CUTOFF_HZ * 4.0,
                    CUTOFF_HZ,
                    0.0,
                    poles,
                    FilterOversampling::Off,
                    1.0e-4,
                );
                let upper = sine_gain(
                    FilterType::HuovilainenLadder,
                    sample_rate,
                    CUTOFF_HZ * 8.0,
                    CUTOFF_HZ,
                    0.0,
                    poles,
                    FilterOversampling::Off,
                    1.0e-4,
                );
                let slope = 20.0 * (lower / upper).log10();
                assert!(
                    expected.contains(&slope),
                    "sr={sample_rate} poles={poles} slope={slope}"
                );
            }

            for frequency in [CUTOFF_HZ * 0.5, CUTOFF_HZ, CUTOFF_HZ * 2.0] {
                let gain = |filter_type| {
                    sine_gain(
                        filter_type,
                        sample_rate,
                        frequency,
                        CUTOFF_HZ,
                        if frequency == CUTOFF_HZ { 0.65 } else { 0.0 },
                        4,
                        FilterOversampling::Off,
                        1.0e-4,
                    )
                };
                let ratio = gain(FilterType::HuovilainenLadder)
                    / gain(FilterType::DistributedNewtonTpt).max(1.0e-9);
                assert!(
                    (0.93..=1.05).contains(&ratio),
                    "sr={sample_rate} frequency={frequency} ratio={ratio}"
                );
            }
        }
    }

    #[test]
    #[cfg(feature = "filter-distributed-newton")]
    fn huovilainen_self_oscillation_is_tuned_and_harmonically_bounded() {
        for cutoff in [110.0, 220.0, 440.0, 880.0, 1760.0] {
            let baseline = tail(
                FilterType::DistributedNewtonTpt,
                cutoff,
                1.0,
                FilterOversampling::Off,
                true,
            );
            let candidate = tail(
                FilterType::HuovilainenLadder,
                cutoff,
                1.0,
                FilterOversampling::Off,
                true,
            );
            let baseline = &baseline[24_000..];
            let candidate = &candidate[24_000..];
            let baseline_rms = rms(baseline);
            let candidate_rms = rms(candidate);
            let baseline_pitch = pitch(baseline);
            let candidate_pitch = pitch(candidate);
            assert!(
                (candidate_rms / baseline_rms - 1.0).abs() < 0.08,
                "cutoff={cutoff} baseline={baseline_rms} candidate={candidate_rms}"
            );
            assert!(
                (candidate_pitch / baseline_pitch - 1.0).abs() < 0.02,
                "cutoff={cutoff} baseline={baseline_pitch} candidate={candidate_pitch}"
            );
            for harmonic in 2..=5 {
                let amplitude = projected_amplitude(candidate, candidate_pitch * harmonic as f32);
                assert!(
                    amplitude < 0.005,
                    "cutoff={cutoff} harmonic={harmonic} amplitude={amplitude}"
                );
            }
        }
    }

    #[test]
    #[cfg(not(feature = "fast-math"))]
    fn huovilainen_resonance_onset_and_global_oversampling_are_smooth() {
        let gains = [0.70, 0.71, 0.72, 0.74, 0.75, 0.76, 0.80].map(|resonance| {
            sine_gain(
                FilterType::HuovilainenLadder,
                SAMPLE_RATE,
                CUTOFF_HZ,
                CUTOFF_HZ,
                resonance,
                4,
                FilterOversampling::Auto,
                0.1,
            )
        });
        assert!(
            gains.windows(2).all(|pair| pair[1] > pair[0]),
            "gains={gains:?}"
        );
        let threshold_db = 20.0 * (gains[2] / gains[1]).log10();
        let reported_db = 20.0 * (gains[4] / gains[3]).log10();
        assert!(threshold_db < 0.75, "gains={gains:?} step={threshold_db}");
        assert!(reported_db < 0.8, "gains={gains:?} step={reported_db}");

        for (resonance, range) in [
            (0.85, 0.0..0.001),
            (0.90, 0.08..0.18),
            (0.95, 0.38..0.47),
            (1.00, 0.44..0.52),
        ] {
            let samples = tail(
                FilterType::HuovilainenLadder,
                CUTOFF_HZ,
                resonance,
                FilterOversampling::Off,
                true,
            );
            let level = rms(&samples[36_000..]);
            assert!(range.contains(&level), "resonance={resonance} rms={level}");
        }

        for mode in [
            FilterOversampling::Off,
            FilterOversampling::Auto,
            FilterOversampling::X2,
            FilterOversampling::X4,
        ] {
            let samples = tail(FilterType::HuovilainenLadder, CUTOFF_HZ, 1.0, mode, false);
            let level = rms(&samples[24_000..]);
            assert!((0.44..0.52).contains(&level), "mode={mode:?} rms={level}");
            assert!(
                samples
                    .iter()
                    .all(|sample| sample.is_finite() && sample.abs() < 1.0)
            );
        }
    }

    #[test]
    fn huovilainen_two_pole_decays_and_control_grid_stays_finite() {
        let mut two_pole = filter(
            FilterType::HuovilainenLadder,
            CUTOFF_HZ,
            1.0,
            2,
            FilterOversampling::X4,
        );
        for _ in 0..128 {
            let _ = process(
                &mut two_pole,
                WideF32::splat(0.1),
                WideF32::splat(69.0),
                SAMPLE_RATE,
            );
        }
        let mut first = 0.0;
        let mut last = 0.0;
        for frame in 0..24_000 {
            let output = process(
                &mut two_pole,
                WideF32::ZERO,
                WideF32::splat(69.0),
                SAMPLE_RATE,
            )
            .to_array()[0];
            if frame < 2_000 {
                first += output * output;
            } else if frame >= 22_000 {
                last += output * output;
            }
        }
        assert!(last < first * 1.0e-4, "first={first} last={last}");

        for sample_rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for mode in [
                FilterOversampling::Off,
                FilterOversampling::X2,
                FilterOversampling::X4,
            ] {
                for poles in [2, 4] {
                    for resonance in [0.0, 0.71, 0.9, 1.0] {
                        let mut filter = filter(
                            FilterType::HuovilainenLadder,
                            CUTOFF_HZ,
                            resonance,
                            poles,
                            mode,
                        );
                        filter.set_key_track(1.0);
                        filter.set_env_amount(1.0);
                        filter.set_audio_mod(1.0);
                        for frame in 0..256 {
                            let phase = frame as f32;
                            let output = filter.process(
                                WideF32::new(core::array::from_fn(|i| {
                                    [0.8, -0.8, 0.25, -0.25][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [24.0, 60.0, 96.0, 120.0][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [0.0, 0.33, 0.66, 1.0][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [0.0, 0.33, 0.66, 1.0][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [phase.sin(), phase.cos(), -phase.sin(), -phase.cos()][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [-48.0, -12.0, 12.0, 48.0][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [-0.2, -0.05, 0.05, 0.2][i % 4]
                                })),
                                WideF32::new(core::array::from_fn(|i| {
                                    [-0.25, 0.0, 0.25, 0.5][i % 4]
                                })),
                                sample_rate,
                            );
                            assert!(
                                output
                                    .to_array()
                                    .iter()
                                    .all(|value| value.is_finite() && value.abs() < 10.0)
                            );
                        }
                    }
                }
            }
        }
    }

    #[cfg(not(feature = "wide-1"))]
    #[test]
    fn huovilainen_reset_key_tracking_and_lanes_are_independent() {
        let make = || {
            filter(
                FilterType::HuovilainenLadder,
                CUTOFF_HZ,
                0.95,
                4,
                FilterOversampling::X2,
            )
        };
        let mut mixed = make();
        let mut low = make();
        let mut high = make();
        for frame in 0..512 {
            let input = WideF32::splat((frame as f32 * 0.037).sin() * 0.1);
            let render = |filter: &mut Filter, resonance_mod| {
                filter.process(
                    input,
                    WideF32::splat(69.0),
                    WideF32::ZERO,
                    WideF32::splat(1.0),
                    WideF32::ZERO,
                    WideF32::ZERO,
                    resonance_mod,
                    WideF32::ZERO,
                    SAMPLE_RATE,
                )
            };
            let mixed_output = render(
                &mut mixed,
                WideF32::new(core::array::from_fn(|i| [-0.25, 0.05, -0.25, 0.05][i % 4])),
            )
            .to_array();
            let low_output = render(&mut low, WideF32::splat(-0.25)).to_array();
            let high_output = render(&mut high, WideF32::splat(0.05)).to_array();
            assert!((mixed_output[0] - low_output[0]).abs() < 1.0e-12);
            assert!((mixed_output[1] - high_output[1]).abs() < 1.0e-12);
        }
        mixed.reset_lane(2);
        let mut fresh = make();
        let reset = process(
            &mut mixed,
            WideF32::splat(0.1),
            WideF32::splat(69.0),
            SAMPLE_RATE,
        )
        .to_array();
        let fresh_output = process(
            &mut fresh,
            WideF32::splat(0.1),
            WideF32::splat(69.0),
            SAMPLE_RATE,
        )
        .to_array();
        assert_eq!(reset[2], fresh_output[2]);
        mixed.reset();
        fresh.reset();
        assert_eq!(
            process(
                &mut mixed,
                WideF32::splat(0.1),
                WideF32::splat(69.0),
                SAMPLE_RATE
            ),
            process(
                &mut fresh,
                WideF32::splat(0.1),
                WideF32::splat(69.0),
                SAMPLE_RATE
            )
        );

        let notes = [24.0, 36.0, 48.0, 60.0];
        let pitches: Vec<f32> = notes
            .iter()
            .copied()
            .map(|note| {
                let mut tracked = filter(
                    FilterType::HuovilainenLadder,
                    110.0,
                    1.0,
                    4,
                    FilterOversampling::Off,
                );
                tracked.set_key_track(1.0);
                let mut samples = Vec::with_capacity(24_000);
                for frame in 0..48_000 {
                    let output = process(
                        &mut tracked,
                        WideF32::ZERO,
                        WideF32::splat(note),
                        SAMPLE_RATE,
                    )
                    .to_array()[0];
                    assert!(output.is_finite() && output.abs() < 1.0);
                    if frame >= 24_000 {
                        samples.push(output);
                    }
                }
                pitch(&samples)
            })
            .collect();
        for pitch in &pitches {
            assert!(*pitch > 0.0, "failed to measure self-osc pitch");
        }
        for window in pitches.windows(2) {
            let ratio = window[1] / window[0];
            assert!(
                (ratio / 2.0 - 1.0).abs() < 0.05,
                "octave ratio out of range: {} / {} = {ratio}",
                window[1],
                window[0]
            );
        }
    }

    #[test]
    fn huovilainen_long_running_self_oscillation_stays_bounded() {
        let mut filter = filter(
            FilterType::HuovilainenLadder,
            CUTOFF_HZ,
            1.0,
            4,
            FilterOversampling::Off,
        );
        let mut energy = 0.0;
        for frame in 0..192_000 {
            let input = if frame < 24_000 { 0.1 } else { 0.0 };
            let output = process(
                &mut filter,
                WideF32::splat(input),
                WideF32::splat(69.0),
                SAMPLE_RATE,
            )
            .to_array()[0];
            assert!(output.is_finite() && output.abs() < 1.0);
            if frame >= 168_000 {
                energy += output * output;
            }
        }
        assert!((energy / 24_000.0).sqrt() > 0.44);
    }

    #[test]
    fn huovilainen_high_cutoff_feedback_stays_bounded() {
        for cutoff in [6_600.0, 12_000.0, 18_000.0, 20_000.0] {
            let samples = tail(
                FilterType::HuovilainenLadder,
                cutoff,
                1.0,
                FilterOversampling::Off,
                true,
            );
            let level = rms(&samples[36_000..]);
            assert!(
                samples
                    .iter()
                    .all(|sample| sample.is_finite() && sample.abs() < 1.7),
                "cutoff={cutoff} level={level}"
            );
            assert!(
                (0.05..1.3).contains(&level),
                "cutoff={cutoff} level={level}"
            );
        }
    }
}
