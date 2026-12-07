//! Four-stage transistor ladder in the Moog style.
//!
//! Each stage follows the large-signal ladder equation used by Huovilainen
//! and by D'Angelo and Valimaki, `dy/dt = wc * (tanh(s*x) - tanh(s*y)) / s`,
//! and the resonance loop feeds the last stage back into the first stage's
//! input pair, `x0 = in - k*y4`. The same five saturations therefore set the
//! drive, compress the resonance and limit self-oscillation.
//!
//! Every sample is one linear zero-delay solve: each `tanh(v)` is replaced by
//! `tanh(v)/v * v`, with the gain taken at the operating point extrapolated
//! from the previous two samples. It is built from the published equations
//! and is not fitted to an instrument.

use crate::{
    dsp::filter::{
        BankModel, FilterBankFrame, FilterFrame,
        resampler::Resampler,
        tpt_stage::{
            NoiseFloor, StageCoefficients, V, commit_tpt_output, predict, push, saturation_gain,
            smooth_ramp,
        },
    },
    math::WideF32,
};

/// Resonance where the loop gain reaches 4 and the four-pole mode starts to
/// oscillate: the same knob position as the OTA models.
const OSCILLATION_ONSET: f32 = 0.9365;
/// Loop gain at onset: four identical stages are each 3 dB down and 45
/// degrees late at the cutoff.
const ONSET_LOOP_GAIN: f32 = 4.0;
/// Above onset the loop gain is `4 + d*y/(y + y0)`, with `y` the distance
/// above onset, so the oscillation reaches its level just past onset.
const ABOVE_ONSET_GAIN: f32 = 0.6;
const ABOVE_ONSET_KNEE: f32 = 0.02;
/// Highest loop gain of the two-pole mode, which resonates without
/// oscillating.
const TWO_POLE_MAX_LOOP_GAIN: f32 = 3.6;
/// Share of the loop's bass loss restored at the input. A ladder's passband
/// drops as resonance rises; half of that drop is kept.
const RESONANCE_BASS_COMP: f32 = 0.5;
/// Saturation scale of the five ladder nodes: one full-scale oscillator
/// drives the input pair into mild saturation.
const NODE_SENSITIVITY: f32 = 0.25;
/// Noise floor that starts self-oscillation from silence, -100 dBFS.
const NOISE_FLOOR: f32 = 1.0e-5;
/// Resonance from which the noise floor is injected.
const NOISE_RESONANCE_START: f32 = 0.8;
/// Default cutoff trim, in cents. The saturated stages slow the loop, so
/// full-level self-oscillation would run 40 cents below the cutoff, at every
/// pitch; the trim puts it on the cutoff.
const SELF_OSC_PITCH_TUNING_CENTS: f32 = 40.0;
/// A trim set by the caller fades in from this resonance to the onset.
const PITCH_TRIM_START: f32 = 0.6;
const STAGES: usize = 4;
/// The cascade input and the four stage outputs.
const NODES: usize = STAGES + 1;

/// Saturating transistor ladder.
pub(super) struct TransistorLadder<const N: usize> {
    self_osc_pitch_tuning_cents: f32,
    coefficients: StageCoefficients<N>,
    /// Trapezoidal integrator states.
    z: [V<N>; STAGES],
    /// The cascade input and each stage output at the previous two samples.
    nodes: [[V<N>; 2]; NODES],
    /// The resonance and pole count the cached loop gain was computed for.
    loop_gain_resonance: V<N>,
    loop_gain_poles: u8,
    loop_gain: V<N>,
    resampler: Resampler<N>,
    noise: NoiseFloor<N>,
}

impl<const N: usize> Default for TransistorLadder<N> {
    fn default() -> Self {
        Self {
            self_osc_pitch_tuning_cents: SELF_OSC_PITCH_TUNING_CENTS,
            coefficients: StageCoefficients::default(),
            z: [V::ZERO; STAGES],
            nodes: [[V::ZERO; 2]; NODES],
            loop_gain_resonance: V::splat(f32::NAN),
            loop_gain_poles: 0,
            loop_gain: V::ZERO,
            resampler: Resampler::default(),
            noise: NoiseFloor::default(),
        }
    }
}

impl<const N: usize> TransistorLadder<N> {
    fn reset(&mut self) {
        self.z = [V::ZERO; STAGES];
        self.nodes = [[V::ZERO; 2]; NODES];
        self.resampler.reset();
    }

    fn reset_lane(&mut self, lane: usize) {
        for value in self.z.iter_mut().chain(self.nodes.iter_mut().flatten()) {
            *value = value.replace_lane(lane, 0.0);
        }
        self.resampler.reset_lane(lane);
    }

    fn process(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        let factor = frame.oversampling.factor(frame.sample_rate);
        let rate = frame.sample_rate * factor as f32;
        let a = self.coefficients.coefficients(
            frame,
            rate,
            self.self_osc_pitch_tuning_cents,
            pitch_trim_weight,
        );
        let resonance = frame.resonance_control.clamp(V::ZERO, V::splat(1.0));
        let k = self.loop_gain(frame.poles, resonance);
        let input = frame.input
            + self
                .noise
                .sample(resonance, NOISE_RESONANCE_START, NOISE_FLOOR);

        if factor == 1 {
            return self.process_subsample(frame.poles, input, k, a);
        }

        let inputs = self.resampler.upsample(input, factor);
        let mut outputs = [V::ZERO; 4];
        for (output, input) in outputs.iter_mut().zip(inputs).take(factor) {
            *output = self.process_subsample(frame.poles, input, k, a);
        }
        self.resampler.downsample(outputs, factor)
    }

    /// The loop gain, recomputed only when the resonance or the pole count
    /// changes.
    #[inline(always)]
    fn loop_gain(&mut self, poles: u8, resonance: V<N>) -> V<N> {
        if resonance != self.loop_gain_resonance || poles != self.loop_gain_poles {
            self.loop_gain_resonance = resonance;
            self.loop_gain_poles = poles;
            self.loop_gain = if poles == 2 {
                resonance * V::splat(TWO_POLE_MAX_LOOP_GAIN)
            } else {
                four_pole_loop_gain(resonance)
            };
        }
        self.loop_gain
    }

    /// One zero-delay solve of the loop.
    ///
    /// With `a = G/(1 + G)`, `b = 1 - a` and `n/d` the saturation gain at a
    /// node, stage `i` in the scaled outputs `c = y/d` is
    /// `c_i = (a*n_(i-1)*c_(i-1) + b*z_i) / p_i`, with `p_i = b*d_i + a*n_i`
    /// and `c` of the cascade input `u/d_u`. The two-pole mode keeps the
    /// four-stage loop and takes its output after the second stage.
    #[inline(always)]
    fn process_subsample(&mut self, poles: u8, input: V<N>, k: V<N>, a: V<N>) -> V<N> {
        let b = V::splat(1.0) - a;
        let gains: [(V<N>, V<N>); NODES] = core::array::from_fn(|node| {
            saturation_gain(predict(self.nodes[node]) * V::splat(NODE_SENSITIVITY))
        });
        let (input_numerator, input_denominator) = gains[0];
        // Each stage's `alpha` multiplies the previous scaled output and
        // `sigma` carries its state; the first stage's `alpha` also takes the
        // cascade input's `1/d_u`.
        let mut alpha = [V::ZERO; STAGES];
        let mut sigma = [V::ZERO; STAGES];
        for stage in 0..STAGES {
            let (numerator, denominator) = gains[stage + 1];
            let p = b * denominator + a * numerator;
            if stage == 0 {
                let reciprocal = V::splat(1.0) / (p * input_denominator);
                alpha[0] = a * input_numerator * reciprocal;
                sigma[0] = b * self.z[0] * input_denominator * reciprocal;
            } else {
                let reciprocal = V::splat(1.0) / p;
                alpha[stage] = a * gains[stage].0 * reciprocal;
                sigma[stage] = b * self.z[stage] * reciprocal;
            }
        }

        // The last stage's output as an affine function of the cascade
        // input, y3 = d3*(gain*u + offset).
        let last_denominator = gains[STAGES].1;
        let gain = alpha[0] * alpha[1] * alpha[2] * alpha[3] * last_denominator;
        let offset = (alpha[3] * (alpha[2] * (alpha[1] * sigma[0] + sigma[1]) + sigma[2])
            + sigma[3])
            * last_denominator;
        let compensated = input * (V::splat(1.0) + k * V::splat(RESONANCE_BASS_COMP));
        let u = (compensated - k * offset) / (V::splat(1.0) + k * gain);

        let mut scaled = u;
        let mut outputs = [V::ZERO; STAGES];
        for stage in 0..STAGES {
            scaled = alpha[stage] * scaled + sigma[stage];
            outputs[stage] = scaled * gains[stage + 1].1;
            commit_tpt_output(&mut self.z[stage], outputs[stage]);
            push(&mut self.nodes[stage + 1], outputs[stage]);
        }
        push(&mut self.nodes[0], u);
        if poles == 2 { outputs[1] } else { outputs[3] }
    }
}

impl<const N: usize> BankModel<N> for TransistorLadder<N> {
    fn reset(&mut self) {
        TransistorLadder::reset(self);
    }

    fn reset_lane(&mut self, lane: usize) {
        TransistorLadder::reset_lane(self, lane);
    }

    fn invalidate_coefficients(&mut self) {
        self.coefficients.invalidate();
    }

    fn clear_oversampling_state(&mut self) {
        self.resampler.reset();
    }

    fn set_self_osc_pitch_tuning_cents(&mut self, cents: f32) {
        self.self_osc_pitch_tuning_cents = cents.clamp(-1200.0, 1200.0);
        self.coefficients.invalidate();
    }

    fn self_osc_pitch_tuning_cents(&self) -> f32 {
        self.self_osc_pitch_tuning_cents
    }

    // With every model compiled in, the kernels stay separate functions behind the
    // dispatch; with a single model the kernel is inlined into its caller.
    #[cfg_attr(feature = "filter-all", inline(never))]
    #[cfg_attr(not(feature = "filter-all"), inline(always))]
    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        TransistorLadder::process(self, frame)
    }
}

/// The four-pole loop gain: proportional to the knob up to onset, then a
/// small step past 4.
#[inline(always)]
fn four_pole_loop_gain<const N: usize>(resonance: V<N>) -> V<N> {
    let below = resonance.min(V::splat(OSCILLATION_ONSET));
    let above = (resonance - V::splat(OSCILLATION_ONSET)).max(V::ZERO);
    let excess = above * V::splat(ABOVE_ONSET_GAIN) / (above + V::splat(ABOVE_ONSET_KNEE));
    below * V::splat(ONSET_LOOP_GAIN / OSCILLATION_ONSET) + excess
}

/// The share of the pitch trim each lane gets: none in the two-pole mode,
/// which does not oscillate, and a fade up to the onset in the four-pole.
fn pitch_trim_weight(frame: &FilterFrame) -> WideF32 {
    if frame.poles != 4 {
        return WideF32::ZERO;
    }
    smooth_ramp(frame.resonance_control, PITCH_TRIM_START, OSCILLATION_ONSET)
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
    fn small_signal_response_is_a_four_pole_ladder() {
        // Without resonance the four stages are each 3 dB down at the cutoff.
        let at_cutoff = 20.0 * gain(1_000.0, 0.0, 1_000.0, 4, 0.001).log10();
        assert!((at_cutoff + 12.04).abs() < 0.2, "{at_cutoff:.2} dB");
        let octave = 20.0
            * (gain(125.0, 0.0, 2_000.0, 4, 0.001) / gain(125.0, 0.0, 1_000.0, 4, 0.001)).log10();
        assert!((-24.5..-22.0).contains(&octave), "{octave:.2} dB/octave");
    }

    #[test]
    fn two_pole_mode_rolls_off_at_twelve_db_per_octave() {
        let octave = 20.0
            * (gain(125.0, 0.0, 2_000.0, 2, 0.001) / gain(125.0, 0.0, 1_000.0, 2, 0.001)).log10();
        assert!((-12.5..-11.0).contains(&octave), "{octave:.2} dB/octave");
    }

    #[test]
    fn passband_keeps_half_of_the_ladder_bass_loss() {
        // The loop divides the passband by 1 + k; half of k is restored.
        for (resonance, k) in [(0.25, 1.068), (0.5, 2.136), (0.9, 3.844)] {
            let expected = 20.0 * ((1.0 + 0.5 * k) / (1.0 + k) as f32).log10();
            let measured = 20.0 * gain(2_000.0, resonance, 100.0, 4, 0.001).log10();
            assert!(
                (measured - expected).abs() < 0.3,
                "resonance {resonance}: {measured:.2} dB, expected {expected:.2} dB"
            );
        }
    }

    #[test]
    fn resonance_peak_is_audible_from_mid_knob_across_the_range() {
        for cutoff in [60.0, 250.0, 1_000.0, 4_000.0, 12_000.0] {
            let peak = 20.0
                * (gain(cutoff, 0.5, cutoff, 4, 0.001)
                    / gain(cutoff, 0.5, cutoff * 0.25, 4, 0.001))
                .log10();
            assert!(peak > 3.0, "cutoff {cutoff}: peak {peak:.2} dB");
        }
    }

    #[test]
    fn distortion_rises_with_input_level() {
        let levels = [0.1, 0.5, 1.0, 2.0].map(|amplitude| passband_thd(amplitude, 0.0));
        assert!(
            levels.windows(2).all(|pair| pair[1] > pair[0]),
            "{levels:?}"
        );
        assert!(levels[0] < 0.001, "quiet input distorts: {levels:?}");
        assert!(
            (0.002..0.05).contains(&levels[2]),
            "one oscillator is not in mild saturation: {levels:?}"
        );
    }

    #[test]
    fn loud_input_compresses_the_resonance() {
        let quiet = gain(1_000.0, 0.8, 1_000.0, 4, 0.01);
        let loud = gain(1_000.0, 0.8, 1_000.0, 4, 1.0);
        assert!(loud < quiet * 0.8, "quiet {quiet:.2}, loud {loud:.2}");
    }

    #[test]
    fn self_oscillation_tracks_cutoff() {
        for cutoff in [65.406, 261.63, 1_046.5, 2_093.0] {
            let tail = free_run(cutoff, 1.0, 4, 2.0);
            let cents = 1200.0 * (crossing_pitch(&tail) / cutoff).log2();
            assert!(cents.abs() < 15.0, "cutoff {cutoff}: {cents:.1} cents");
            let level = rms(&tail);
            assert!((0.4..2.0).contains(&level), "cutoff {cutoff}: rms {level}");
        }
    }

    #[test]
    fn self_oscillation_starts_near_the_top_of_the_knob() {
        assert!(rms(&free_run(1_000.0, 117.0 / 127.0, 4, 2.0)) < 0.01);
        assert!(rms(&free_run(1_000.0, 121.0 / 127.0, 4, 2.0)) > 0.2);
    }

    #[test]
    fn two_pole_mode_resonates_without_oscillating() {
        let peak = 20.0
            * (gain(1_000.0, 1.0, 1_000.0, 2, 0.001) / gain(1_000.0, 1.0, 250.0, 2, 0.001)).log10();
        assert!(peak > 12.0, "peak {peak:.2} dB");
        assert!(rms(&free_run(1_000.0, 1.0, 2, 2.0)) < 0.01);
    }

    #[test]
    fn resonance_sweep_has_no_large_steps() {
        let mut filter = configured(1_000.0, 0.0, 4);
        let mut phase = 0.0f32;
        let mut previous = 0.0f32;
        let mut worst = 0.0f32;
        for step in 0..=127 {
            filter.set_resonance(step as f32 / 127.0);
            for _ in 0..2_000 {
                phase = (phase + 110.0 / SAMPLE_RATE).fract();
                let output = process(&mut filter, phase * 2.0 - 1.0);
                worst = worst.max((output - previous).abs());
                previous = output;
            }
        }
        // A full-scale saw steps by 2 at its reset.
        assert!(worst < 4.0, "largest sample step {worst}");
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

    fn passband_thd(amplitude: f32, resonance: f32) -> f32 {
        let (fundamental, harmonics) = sine_analysis(
            FilterOversampling::Off,
            4_000.0,
            resonance,
            220.0,
            4,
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

    /// The last half of a run with no input.
    fn free_run(cutoff: f32, resonance: f32, poles: u8, seconds: f32) -> Vec<f32> {
        let mut filter = configured(cutoff, resonance, poles);
        let frames = (SAMPLE_RATE * seconds) as usize;
        let samples: Vec<f32> = (0..frames).map(|_| process(&mut filter, 0.0)).collect();
        samples[frames / 2..].to_vec()
    }

    fn configured(cutoff: f32, resonance: f32, poles: u8) -> Filter {
        let mut filter = Filter::new(FilterType::TransistorLadder);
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

    fn crossing_pitch(samples: &[f32]) -> f32 {
        let crossings: Vec<f32> = samples
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
            .map(|(index, pair)| index as f32 + pair[0] / (pair[0] - pair[1]))
            .collect();
        let (Some(first), Some(last)) = (crossings.first(), crossings.last()) else {
            return 0.0;
        };
        (crossings.len() - 1) as f32 * SAMPLE_RATE / (last - first)
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }
}
