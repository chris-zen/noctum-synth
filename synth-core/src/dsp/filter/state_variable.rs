//! Saturating state-variable filter in the style of the Oberheim SEM.
//!
//! Two OTA integrators in a loop, each saturating on its input,
//! `dy/dt = wc * tanh(s*x) / s`, with resonance set by the damping of the
//! band-pass feedback. It resonates strongly but never oscillates, and its
//! passband stays at unity at every resonance. The four-pole mode follows the
//! resonant section with a flat two-pole section.
//!
//! Every sample is one linear zero-delay solve per section, with each
//! saturation gain taken at the operating point extrapolated from the
//! previous two samples. It follows Zavalishin's trapezoidal state-variable
//! form and is not fitted to an instrument.

use crate::{
    dsp::filter::{
        BankModel, FilterBankFrame, FilterFrame,
        resampler::Resampler,
        tpt_stage::{StageCoefficients, V, predict, push, saturation_gain},
    },
    math::WideF32,
};

/// Damping, `1/(2Q)`, at zero resonance: Q 0.5, two real poles at the cutoff.
const MAX_DAMPING: f32 = 1.0;
/// Damping at full resonance: Q 17.
#[cfg(test)]
const MIN_DAMPING: f32 = 0.03;
/// `log2(MIN_DAMPING / MAX_DAMPING)`: the damping falls this many octaves
/// across the knob.
const DAMPING_RANGE_OCTAVES: f32 = -5.058_894;
/// Damping of the flat second section of the four-pole mode: Q 0.71.
const FLAT_SECTION_DAMPING: f32 = core::f32::consts::FRAC_1_SQRT_2;
/// Saturation scale of the two integrator inputs: one full-scale oscillator
/// drives them into mild saturation.
const INTEGRATOR_SENSITIVITY: f32 = 0.25;
const STATES: usize = 4;

/// Saturating state-variable filter.
pub(super) struct StateVariable<const N: usize> {
    coefficients: StageCoefficients<N>,
    /// Trapezoidal integrator states: the resonant section's band and low,
    /// then the flat section's.
    z: [V<N>; STATES],
    /// The resonant section's high-pass and band-pass outputs at the previous
    /// two samples.
    high: [V<N>; 2],
    band: [V<N>; 2],
    /// The resonance the cached damping was computed for.
    damping_resonance: V<N>,
    damping: V<N>,
    resampler: Resampler<N>,
}

impl<const N: usize> Default for StateVariable<N> {
    fn default() -> Self {
        Self {
            coefficients: StageCoefficients::default(),
            z: [V::ZERO; STATES],
            high: [V::ZERO; 2],
            band: [V::ZERO; 2],
            damping_resonance: V::splat(f32::NAN),
            damping: V::ZERO,
            resampler: Resampler::default(),
        }
    }
}

impl<const N: usize> StateVariable<N> {
    fn reset(&mut self) {
        self.z = [V::ZERO; STATES];
        self.high = [V::ZERO; 2];
        self.band = [V::ZERO; 2];
        self.resampler.reset();
    }

    fn reset_lane(&mut self, lane: usize) {
        for value in self
            .z
            .iter_mut()
            .chain(&mut self.high)
            .chain(&mut self.band)
        {
            *value = value.replace_lane(lane, 0.0);
        }
        self.resampler.reset_lane(lane);
    }

    fn process(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        let factor = frame.oversampling.factor(frame.sample_rate);
        let rate = frame.sample_rate * factor as f32;
        let a = self
            .coefficients
            .coefficients(frame, rate, 0.0, no_pitch_trim);
        let damping = self.damping(frame.resonance_control.clamp(V::ZERO, V::splat(1.0)));

        if factor == 1 {
            return self.process_subsample(frame.poles, frame.input, damping, a);
        }

        let inputs = self.resampler.upsample(frame.input, factor);
        let mut outputs = [V::ZERO; 4];
        for (output, input) in outputs.iter_mut().zip(inputs).take(factor) {
            *output = self.process_subsample(frame.poles, input, damping, a);
        }
        self.resampler.downsample(outputs, factor)
    }

    /// The damping, falling geometrically with the knob so the peak grows by
    /// the same number of decibels per step. Recomputed only when the
    /// resonance changes.
    #[inline(always)]
    fn damping(&mut self, resonance: V<N>) -> V<N> {
        if resonance != self.damping_resonance {
            self.damping_resonance = resonance;
            self.damping =
                (resonance * V::splat(DAMPING_RANGE_OCTAVES)).exp2() * V::splat(MAX_DAMPING);
        }
        self.damping
    }

    #[inline(always)]
    fn process_subsample(&mut self, poles: u8, input: V<N>, damping: V<N>, a: V<N>) -> V<N> {
        let b = V::splat(1.0) - a;
        let low = self.resonant_section(input, damping, a, b);
        if poles == 2 {
            low
        } else {
            self.flat_section(low, a, b)
        }
    }

    /// With `g = a/b` and the integrator gains `g*n0/d0` and `g*n1/d1`, the
    /// section is `hp = in - (2R + g1)*bp_state - lp_state` over
    /// `1 + g0*(2R + g1)`. Scaled by `b^2*d0*d1` that is
    /// `numerator/denominator` below, which shares one division with
    /// `1/(b*d0)` and `1/(b*d1)`.
    #[inline(always)]
    fn resonant_section(&mut self, input: V<N>, damping: V<N>, a: V<N>, b: V<N>) -> V<N> {
        let sensitivity = V::splat(INTEGRATOR_SENSITIVITY);
        let (n0, d0) = saturation_gain(predict(self.high) * sensitivity);
        let (n1, d1) = saturation_gain(predict(self.band) * sensitivity);
        let [s0, s1] = [self.z[0], self.z[1]];
        let bd0 = b * d0;
        let bd1 = b * d1;
        let damping_term = damping * V::splat(2.0) * bd1 + a * n1;
        let numerator = bd0 * (bd1 * (input - s1) - damping_term * s0);
        let denominator = bd0 * bd1 + a * n0 * damping_term;
        let reciprocal = V::splat(1.0) / (denominator * bd0 * bd1);

        let high_over_bd0 = numerator * reciprocal * bd1;
        let band_input = a * n0 * high_over_bd0;
        let band = band_input + s0;
        let low_input = a * n1 * band * reciprocal * denominator * bd0;
        let low = low_input + s1;
        self.z[0] = band + band_input;
        self.z[1] = low + low_input;
        push(&mut self.high, high_over_bd0 * bd0);
        push(&mut self.band, band);
        low
    }

    /// A linear two-pole low-pass at the same cutoff.
    #[inline(always)]
    fn flat_section(&mut self, input: V<N>, a: V<N>, b: V<N>) -> V<N> {
        let [s0, s1] = [self.z[2], self.z[3]];
        let damping_term = V::splat(2.0 * FLAT_SECTION_DAMPING) * b + a;
        let numerator = b * (b * (input - s1) - damping_term * s0);
        let denominator = b * b + a * damping_term;
        let reciprocal = V::splat(1.0) / (denominator * b);

        let band_input = a * numerator * reciprocal;
        let band = band_input + s0;
        let low_input = a * band * reciprocal * denominator;
        let low = low_input + s1;
        self.z[2] = band + band_input;
        self.z[3] = low + low_input;
        low
    }
}

impl<const N: usize> BankModel<N> for StateVariable<N> {
    fn reset(&mut self) {
        StateVariable::reset(self);
    }

    fn reset_lane(&mut self, lane: usize) {
        StateVariable::reset_lane(self, lane);
    }

    fn invalidate_coefficients(&mut self) {
        self.coefficients.invalidate();
    }

    fn clear_oversampling_state(&mut self) {
        self.resampler.reset();
    }

    // The model does not oscillate, so it has no oscillation pitch to trim.
    fn set_self_osc_pitch_tuning_cents(&mut self, _cents: f32) {}

    fn self_osc_pitch_tuning_cents(&self) -> f32 {
        0.0
    }

    // With every model compiled in, the kernels stay separate functions behind the
    // dispatch; with a single model the kernel is inlined into its caller.
    #[cfg_attr(feature = "filter-all", inline(never))]
    #[cfg_attr(not(feature = "filter-all"), inline(always))]
    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        StateVariable::process(self, frame)
    }
}

fn no_pitch_trim(_frame: &FilterFrame) -> WideF32 {
    WideF32::ZERO
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::{
        dsp::filter::{Filter, FilterOversampling, FilterType},
        math::WideF32,
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    #[test]
    fn damping_range_matches_the_damping_limits() {
        let octaves = (super::MIN_DAMPING / super::MAX_DAMPING).log2();
        assert!((octaves - super::DAMPING_RANGE_OCTAVES).abs() < 1.0e-5);
    }

    #[test]
    fn slopes_are_twelve_and_twenty_four_db_per_octave() {
        for (poles, range) in [(2, -12.5..-11.0), (4, -24.5..-22.0)] {
            let octave = 20.0
                * (gain(125.0, 0.0, 2_000.0, poles, 0.001)
                    / gain(125.0, 0.0, 1_000.0, poles, 0.001))
                .log10();
            assert!(
                range.contains(&octave),
                "{poles}-pole: {octave:.2} dB/octave"
            );
        }
    }

    #[test]
    fn passband_stays_at_unity_at_every_resonance() {
        for poles in [2, 4] {
            for resonance in [0.0, 0.5, 1.0] {
                let passband = 20.0 * gain(4_000.0, resonance, 100.0, poles, 0.001).log10();
                assert!(
                    passband.abs() < 0.1,
                    "{poles}-pole, resonance {resonance}: {passband:.2} dB"
                );
            }
        }
    }

    #[test]
    fn resonance_peak_follows_the_damping() {
        // A two-pole's gain at its cutoff is Q, 1/(2R): -6 dB at zero
        // resonance, +24.4 dB at full resonance and halfway in decibels
        // at mid-knob.
        for (resonance, expected) in [(0.0, -6.02), (0.5, 9.21), (1.0, 24.44)] {
            let peak = 20.0 * gain(1_000.0, resonance, 1_000.0, 2, 0.001).log10();
            assert!(
                (peak - expected).abs() < 0.3,
                "resonance {resonance}: {peak:.2} dB, expected {expected:.2} dB"
            );
        }
    }

    #[test]
    fn four_pole_peak_matches_the_two_pole_less_the_flat_section() {
        // The flat section is 3 dB down at the cutoff.
        for cutoff in [250.0, 1_000.0, 8_000.0] {
            let two = 20.0 * gain(cutoff, 0.7, cutoff, 2, 0.001).log10();
            let four = 20.0 * gain(cutoff, 0.7, cutoff, 4, 0.001).log10();
            assert!(
                (two - four - 3.01).abs() < 0.3,
                "cutoff {cutoff}: two-pole {two:.2} dB, four-pole {four:.2} dB"
            );
        }
    }

    #[test]
    fn distortion_at_the_cutoff_rises_with_input_level() {
        // The integrators see little of a passband signal, so the model
        // saturates around its cutoff and stays clean below it.
        let levels = [0.1, 0.5, 1.0, 2.0].map(|amplitude| cutoff_thd(amplitude, 0.5));
        assert!(
            levels.windows(2).all(|pair| pair[1] > pair[0]),
            "{levels:?}"
        );
        assert!(levels[0] < 0.001, "quiet input distorts: {levels:?}");
        assert!(
            (0.0005..0.05).contains(&levels[2]),
            "one oscillator is not in mild saturation: {levels:?}"
        );
    }

    #[test]
    fn full_resonance_rings_but_never_oscillates() {
        for poles in [2, 4] {
            let mut filter = configured(1_000.0, 1.0, poles);
            let ringing: Vec<f32> = (0..SAMPLE_RATE as usize)
                .map(|index| process(&mut filter, if index == 0 { 1.0 } else { 0.0 }))
                .collect();
            assert!(rms(&ringing[..2_400]) > 0.01, "{poles}-pole does not ring");
            assert!(
                rms(&ringing[ringing.len() - 2_400..]) < 1.0e-4,
                "{poles}-pole keeps ringing"
            );
        }
    }

    #[test]
    fn a_loud_saw_on_the_resonance_stays_bounded() {
        let mut filter = configured(880.0, 1.0, 2);
        let mut phase = 0.0f32;
        let mut peak = 0.0f32;
        for _ in 0..SAMPLE_RATE as usize {
            phase = (phase + 220.0 / SAMPLE_RATE).fract();
            peak = peak.max(process(&mut filter, 2.0 * (phase * 2.0 - 1.0)).abs());
        }
        assert!(peak.is_finite() && peak < 12.0, "peak {peak}");
    }

    #[test]
    fn oversampling_keeps_the_small_signal_response() {
        for (cutoff, frequency) in [(1_000.0, 1_000.0), (8_000.0, 8_000.0)] {
            let off = gain_with(FilterOversampling::Off, cutoff, 0.5, frequency, 4, 0.001);
            let x2 = gain_with(FilterOversampling::X2, cutoff, 0.5, frequency, 4, 0.001);
            let difference = 20.0 * (x2 / off).log10();
            assert!(
                difference.abs() < 0.5,
                "cutoff {cutoff}: {difference:.2} dB"
            );
        }
    }

    fn cutoff_thd(amplitude: f32, resonance: f32) -> f32 {
        let (fundamental, harmonics) = sine_analysis(
            FilterOversampling::Off,
            1_000.0,
            resonance,
            1_000.0,
            2,
            amplitude,
        );
        harmonics / fundamental
    }

    fn gain(cutoff: f32, resonance: f32, frequency: f32, poles: u8, amplitude: f32) -> f32 {
        gain_with(
            FilterOversampling::Off,
            cutoff,
            resonance,
            frequency,
            poles,
            amplitude,
        )
    }

    fn gain_with(
        oversampling: FilterOversampling,
        cutoff: f32,
        resonance: f32,
        frequency: f32,
        poles: u8,
        amplitude: f32,
    ) -> f32 {
        sine_analysis(oversampling, cutoff, resonance, frequency, poles, amplitude).0 / amplitude
    }

    /// The fundamental's amplitude and the root sum of harmonics 2 to 8.
    fn sine_analysis(
        oversampling: FilterOversampling,
        cutoff: f32,
        resonance: f32,
        frequency: f32,
        poles: u8,
        amplitude: f32,
    ) -> (f32, f32) {
        let mut filter = configured(cutoff, resonance, poles);
        filter.set_oversampling(oversampling);
        let settle = (SAMPLE_RATE * 0.5) as usize;
        let measure = (40.0 * SAMPLE_RATE / frequency).round() as usize;
        let step = core::f64::consts::TAU * f64::from(frequency) / f64::from(SAMPLE_RATE);
        let samples: Vec<f32> = (0..settle + measure)
            .map(|index| {
                let input = amplitude * (step * index as f64).sin() as f32;
                process(&mut filter, input)
            })
            .skip(settle)
            .collect();
        let component = |order: usize| {
            let (mut sine, mut cosine) = (0.0f64, 0.0f64);
            for (index, sample) in samples.iter().enumerate() {
                let phase = step * order as f64 * (settle + index) as f64;
                sine += f64::from(*sample) * phase.sin();
                cosine += f64::from(*sample) * phase.cos();
            }
            (2.0 * (sine * sine + cosine * cosine).sqrt() / samples.len() as f64) as f32
        };
        let harmonics = (2..=8)
            .filter(|order| frequency * (*order as f32) < SAMPLE_RATE * 0.5)
            .map(|order| component(order).powi(2))
            .sum::<f32>()
            .sqrt();
        (component(1), harmonics)
    }

    fn configured(cutoff: f32, resonance: f32, poles: u8) -> Filter {
        let mut filter = Filter::new(FilterType::StateVariable);
        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(poles);
        filter.set_oversampling(FilterOversampling::Off);
        filter
    }

    fn process(filter: &mut Filter, input: f32) -> f32 {
        filter
            .process(
                WideF32::splat(input),
                WideF32::splat(60.0),
                WideF32::ZERO,
                WideF32::splat(1.0),
                WideF32::ZERO,
                WideF32::ZERO,
                WideF32::ZERO,
                WideF32::ZERO,
                SAMPLE_RATE,
            )
            .to_array()[0]
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }
}
