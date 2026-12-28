//! Four-stage OTA cascade with a saturating resonance loop, cut down for
//! small processors.
//!
//! It keeps the Analog OTA Cascade's resonance law, saturating resonance VCA,
//! two-pole mode and output stage, so the two models share one calibration.
//! To cost one division a sample it saturates only the first stage of the
//! cascade (the full model saturates all four) and keeps the resonance law
//! from the previous sample while the resonance holds still.

use crate::{
    dsp::filter::{
        BankModel, FilterBankFrame, FilterFrame, MAX_CUTOFF_HZ, MIN_CUTOFF_HZ,
        coefficient_cache::CoefficientCache,
        coefficient_math::{PreparedCutoffModulation, modulated_tpt_coefficient},
        resampler::Resampler,
    },
    math::{
        WideF32,
        vector::{F32Rows, Vectorised, unrolled},
    },
};

type V<const N: usize> = Vectorised<WideF32, N>;

/// Cubic term of the optional output stage, `y = x - a*x^3`. Fitted to the
/// third harmonic of the Peak's self-oscillation, which follows one curve of
/// output level for both slopes and every cutoff: -52 dBc at amplitude 0.97,
/// -40 dBc at 1.73 and -28 dBc at 2.98 (one oscillator is +-1). Two
/// oscillators and the sub reach that last level too, so it is off by default.
const OUTPUT_SATURATION: f32 = 0.012_26;
/// Input level where the cubic reaches its ceiling, `1/sqrt(3a)`; the output
/// holds there.
const OUTPUT_CLIP_INPUT: f32 = 5.214;
/// Even part of the output stage, `-d*|x|^3*(1 - q*x^2)^2`. Fitted to the
/// Peak's second harmonic, which rises to -40 dBc near amplitude 2.4 and
/// falls above it.
const OUTPUT_ASYMMETRY: f32 = 0.006_06;
/// `q` of the even part, which reaches zero at input `1/sqrt(q)`, about 4.2.
const OUTPUT_ASYMMETRY_FADE: f32 = 0.0557;
/// Resonance where the four-pole loop gain reaches 4 and the filter starts to
/// oscillate: between MIDI steps 118 and 119, where the Peak's filter starts.
const OSCILLATION_ONSET: f32 = 0.9365;
/// Below onset the four-pole loop gain is `4 - x^2 (a + b x) / (1 + c x^2)`,
/// with `x` the distance below onset. Fitted to the Peak's small-signal
/// resonant peaks: within 1 dB from step 0 (k 0.49) to step 116.
const LAW_A: f32 = 18.6;
const LAW_B: f32 = 6.82;
const LAW_C: f32 = 5.97;
/// Above onset the loop gain is `4 + d y / (y + y0)`, with `y` the distance
/// above onset: it jumps past 4 at onset, then grows slowly, so the
/// oscillation is full-level one step past onset and barely grows after it.
const ABOVE_ONSET_GAIN: f32 = 0.55;
const ABOVE_ONSET_KNEE: f32 = 0.007;
/// Two-pole damping, `1/(2Q)`, at zero resonance: the Peak's 2-pole is 3.9 dB
/// down at the cutoff. It falls in proportion to the distance below onset.
const TWO_POLE_DAMPING: f32 = 0.784;
/// Two-pole damping at and above onset, Q 25: the two-pole mode rings but,
/// as on the Rev2, does not oscillate.
const TWO_POLE_MIN_DAMPING: f32 = 0.02;
/// With two-pole self-oscillation on, the damping turns negative above onset,
/// `-d y / (y + y0)`, so the Peak's 2-pole oscillation starts at the same
/// step as its 4-pole but grows more slowly above it.
const TWO_POLE_ABOVE_ONSET_DAMPING: f32 = 0.04;
const TWO_POLE_ABOVE_ONSET_KNEE: f32 = 0.04;
/// The oscillating 2-pole's integrators barely saturate, so it needs less
/// pitch trim than the four-pole to oscillate at the same pitch, as the
/// Peak's two modes do.
const TWO_POLE_PITCH_OFFSET_CENTS: f32 = -9.0;
/// Share of the loop's bass loss restored at the input: all of it, so the
/// passband stays at unity as resonance rises. It follows the resonance VCA's
/// gain, so the passband also stays put when loud signals saturate the loop.
const RESONANCE_BASS_COMP: f32 = 1.0;
/// Stage saturation scale: one full-scale oscillator drives the first stage
/// into mild slew limiting.
const STAGE_SENSITIVITY: f32 = 0.035;
/// Resonance VCA saturation scale. It limits self-oscillation before the
/// stages do, which keeps the oscillation close to the cutoff pitch.
const FEEDBACK_SENSITIVITY: f32 = 0.2;
/// Saturation curve knee: `x(27 + x^2)/(27 + 9x^2)` reaches 1 with zero slope here.
const SATURATION_KNEE: f32 = 3.0;
/// Noise floor that starts self-oscillation from silence, about -120 dBFS.
const NOISE_FLOOR: f32 = 0.003;
/// Resonance from which the noise floor is injected; below it the loop decays
/// and the noise would only be an inaudible tail.
const NOISE_RESONANCE_START: f32 = 0.8;
/// The saturated first stage slows the loop, so full-level self-oscillation
/// runs this far below the cutoff, at every pitch. The Peak's runs 14 cents
/// below and the full model's 18.
#[cfg(test)]
const SATURATION_PITCH_DROP_CENTS: f32 = 10.0;
/// Default cutoff trim, in cents: none. The resonant peak then sits on the
/// cutoff at every resonance, as the Peak's does, so resonance and
/// oscillation meet a harmonic that sits on the cutoff instead of beating
/// against it.
const SELF_OSC_PITCH_TUNING_CENTS: f32 = 0.0;
/// A trim set by the caller fades in from this resonance to the oscillation
/// onset, so the cutoff of ordinary patches stays on the cutoff scale.
const PITCH_TRIM_START: f32 = 0.6;
const EXTRAPOLATE_OPERATING_POINT: bool = true;
const STAGES: usize = 4;

#[derive(Clone, Copy, Default)]
struct StaticCoefficientCache {
    /// Sample rate, pitch trim, and pole and two-pole oscillation bits. Cutoff changes explicitly
    /// invalidate the cache through the runtime wrapper.
    key: [u32; 3],
    /// The resonance bits of every lane, which set the trim.
    resonance: [u32; WideF32::LANES],
    value: WideF32,
}

/// Saturating OTA cascade, the analog-modelled default.
pub(in crate::dsp) struct OtaLite<const N: usize> {
    self_osc_pitch_tuning_cents: f32,
    static_coefficient_cache: [StaticCoefficientCache; N],
    coefficient_cache: [CoefficientCache<WideF32>; N],
    /// Trapezoidal integrator states.
    z: [V<N>; STAGES],
    /// The first stage's input difference at the previous two samples.
    first_difference: [V<N>; 2],
    /// The fed-back tap at the previous two samples.
    feedback_tap: [V<N>; 2],
    /// The resonance, pole count and two-pole oscillation the cached law
    /// below was computed for.
    law_resonance: V<N>,
    law_mode: (u8, bool),
    /// The four-pole loop gain or the two-pole damping.
    law: V<N>,
    resampler: Resampler<N>,
    noise_seed: F32Rows<u32, N>,
}

impl<const N: usize> Default for OtaLite<N> {
    fn default() -> Self {
        Self {
            self_osc_pitch_tuning_cents: SELF_OSC_PITCH_TUNING_CENTS,
            static_coefficient_cache: [StaticCoefficientCache::default(); N],
            coefficient_cache: [CoefficientCache::default(); N],
            z: [V::ZERO; STAGES],
            first_difference: [V::ZERO; 2],
            feedback_tap: [V::ZERO; 2],
            law_resonance: V::splat(f32::NAN),
            law_mode: (0, false),
            law: V::ZERO,
            resampler: Resampler::default(),
            // A seed per lane of a register, so a voice gets the same noise
            // in any grouping.
            noise_seed: F32Rows::from_fn(|element| {
                let lane = (element % WideF32::LANES) as u32;
                0x9e37_79b9u32.wrapping_mul(lane + 1) ^ 0x2545_f491
            }),
        }
    }
}

impl<const N: usize> OtaLite<N> {
    pub(in crate::dsp) fn reset(&mut self) {
        self.z = [V::ZERO; STAGES];
        self.first_difference = [V::ZERO; 2];
        self.feedback_tap = [V::ZERO; 2];
        self.clear_oversampling_state();
    }

    fn reset_lane(&mut self, lane: usize) {
        for value in self
            .z
            .iter_mut()
            .chain(&mut self.first_difference)
            .chain(&mut self.feedback_tap)
        {
            *value = value.replace_lane(lane, 0.0);
        }
        self.resampler.reset_lane(lane);
    }

    fn clear_oversampling_state(&mut self) {
        self.resampler.reset();
    }

    fn process(&mut self, frame: &FilterBankFrame<N>) -> V<N> {
        let factor = frame.oversampling.factor(frame.sample_rate);
        let rate = frame.sample_rate * factor as f32;
        let a = self.coefficients(frame, rate);
        let resonance = frame.resonance_control.clamp(V::ZERO, V::splat(1.0));
        let law = self.resonance_law(frame, resonance);
        let noise = self.noise(resonance);

        if factor == 1 {
            return self.process_subsample(frame, frame.input + noise, law, a);
        }

        let inputs = self.resampler.upsample(frame.input + noise, factor);
        let mut outputs = [V::ZERO; 4];
        for (output, input) in outputs.iter_mut().zip(inputs).take(factor) {
            *output = self.process_subsample(frame, input, law, a);
        }
        self.resampler.downsample(outputs, factor)
    }

    /// The four-pole loop gain or the two-pole damping, recomputed only when
    /// the resonance or the mode changes.
    #[inline(always)]
    fn resonance_law(&mut self, frame: &FilterBankFrame<N>, resonance: V<N>) -> V<N> {
        let mode = (frame.poles, frame.two_pole_self_oscillation);
        if resonance != self.law_resonance || mode != self.law_mode {
            self.law_resonance = resonance;
            self.law_mode = mode;
            self.law = if frame.poles == 2 {
                two_pole_damping(resonance, frame.two_pole_self_oscillation)
            } else {
                four_pole_loop_gain(resonance)
            };
        }
        self.law
    }

    #[inline(always)]
    fn process_subsample(
        &mut self,
        frame: &FilterBankFrame<N>,
        input: V<N>,
        law: V<N>,
        a: V<N>,
    ) -> V<N> {
        let output = if frame.poles == 2 {
            self.process_two_pole(input, law, a)
        } else {
            self.process_four_pole(input, law, a)
        };
        if frame.output_saturation {
            output_stage(output)
        } else {
            output
        }
    }

    /// One zero-delay solve of the loop. `a = G/(1 + G)` is the linear stage
    /// coefficient; the first stage's is `a*n/p`, with `n/d` its OTA gain at
    /// the predicted input difference and `p = (1 - a)*d + a*n`. The loop's
    /// denominator and `p` share one division.
    #[inline(always)]
    fn process_four_pole(&mut self, input: V<N>, k: V<N>, a: V<N>) -> V<N> {
        self.four_pole_taps(input, k, a)[STAGES - 1]
    }

    /// [`Self::process_four_pole`] with the output of every stage. A
    /// resonator, which tunes the loop itself, runs the filter through this.
    #[inline(always)]
    pub(in crate::dsp) fn four_pole_taps(
        &mut self,
        input: V<N>,
        k: V<N>,
        a: V<N>,
    ) -> [V<N>; STAGES] {
        let b = V::splat(1.0) - a;
        let (n, d) = saturation_gain(predict(self.first_difference) * V::splat(STAGE_SENSITIVITY));
        let an = a * n;
        let p = b * d + an;
        let first_state = self.z[0] * b * d;
        let [s1, s2, s3] = [self.z[1] * b, self.z[2] * b, self.z[3] * b];
        let a2 = a * a;
        let a3 = a2 * a;
        // The cascade output is y3 = (a3*an*u + a3*first_state)/p + rest.
        let rest = a * (a * s1 + s2) + s3;

        let (feedback_numerator, feedback_denominator) = feedback_gain(predict(self.feedback_tap));
        let feedback = k * feedback_numerator;
        let compensated = input * (feedback_denominator + feedback * V::splat(RESONANCE_BASS_COMP));
        let numerator = compensated * p - feedback * (a3 * first_state + rest * p);
        let denominator = feedback_denominator * p + feedback * a3 * an;
        let reciprocal = V::splat(1.0) / (denominator * p);
        let u = numerator * reciprocal * p;

        let y0 = (an * u + first_state) * reciprocal * denominator;
        let y1 = a * y0 + s1;
        let y2 = a * y1 + s2;
        let y3 = a * y2 + s3;
        push(&mut self.first_difference, u - y0);
        for (z, y) in self.z.iter_mut().zip([y0, y1, y2, y3]) {
            commit_tpt_output(z, y);
        }
        push(&mut self.feedback_tap, y3);
        [y0, y1, y2, y3]
    }

    /// A state-variable two-pole. Resonance is negative damping fed back
    /// through the same saturating VCA as the four-pole loop, and the first
    /// integrator saturates on its input. With `g = a/b`, the first
    /// integrator's gain `g*n/d` and the VCA's `fn/fd`, the high-pass output
    /// is `numerator/denominator` below; it shares one division with `1/b`
    /// and `1/d`.
    #[inline(always)]
    fn process_two_pole(&mut self, input: V<N>, damping: V<N>, a: V<N>) -> V<N> {
        let b = V::splat(1.0) - a;
        let (n, d) = saturation_gain(predict(self.first_difference) * V::splat(STAGE_SENSITIVITY));
        let (feedback_numerator, feedback_denominator) = feedback_gain(predict(self.feedback_tap));
        // (2R + g) * b * fd, with 2R = 2*(D - (D - damping)*fn/fd).
        let damping_term = (V::splat(TWO_POLE_DAMPING) * feedback_denominator
            - (V::splat(TWO_POLE_DAMPING) - damping) * feedback_numerator)
            * V::splat(2.0)
            * b
            + a * feedback_denominator;
        let [s0, s1] = [self.z[0], self.z[1]];
        let bd = b * d;
        let numerator = bd * (b * feedback_denominator * (input - s1) - damping_term * s0);
        let denominator = bd * b * feedback_denominator + a * n * damping_term;
        let reciprocal = V::splat(1.0) / (denominator * bd);

        // hp = numerator/denominator, bp = g*n/d*hp + s0, lp = g*bp + s1.
        let high_over_bd = numerator * reciprocal;
        let band_input = a * n * high_over_bd;
        let band = band_input + s0;
        let low_input = a * band * reciprocal * denominator * d;
        let low = low_input + s1;
        self.z[0] = band + band_input;
        self.z[1] = low + low_input;
        push(&mut self.first_difference, high_over_bd * bd);
        push(&mut self.feedback_tap, band);
        low
    }

    /// A noise floor near the oscillation onset, so the loop can start from silence.
    fn noise(&mut self, resonance: V<N>) -> V<N> {
        let start = V::splat(NOISE_RESONANCE_START);
        let enabled = resonance.gt(start);
        if !enabled.any() {
            return V::ZERO;
        }
        // Seeds advance per register, so a voice's noise does not depend on
        // the other registers of its bank.
        let register_enabled: [bool; N] = core::array::from_fn(|register| {
            (0..WideF32::LANES).any(|lane| enabled.lane(register * WideF32::LANES + lane))
        });
        let noise = V::from_fn(|element| {
            if !register_enabled[element / WideF32::LANES] {
                return 0.0;
            }
            let seed = self.noise_seed[element]
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            self.noise_seed[element] = seed;
            ((seed >> 8) as f32) * (2.0 / 16_777_216.0) - 1.0
        });
        V::select(enabled, noise * V::splat(NOISE_FLOOR), V::ZERO)
    }

    /// The stage coefficient `a = G/(1 + G)`, with `G = tan(pi*fc/fs)`, of every register.
    #[inline(always)]
    fn coefficients(&mut self, frame: &FilterBankFrame<N>, rate: f32) -> V<N> {
        V::from_registers(unrolled(|register| {
            self.register_coefficients(frame.register(register), register, rate)
        }))
    }

    #[inline(always)]
    fn register_coefficients(&mut self, frame: FilterFrame, register: usize, rate: f32) -> WideF32 {
        if frame.static_cutoff {
            return self.static_coefficient(&frame, register, rate);
        }
        if let Some(value) = self.coefficient_cache[register].lookup(&frame, rate) {
            return value;
        }

        let trim = self.pitch_trim_semitones(&frame);
        let uniform_trim = V::<1>::from_registers([trim]).uniform_value();
        let modulation = PreparedCutoffModulation::new(
            frame.cutoff_mod_semitones + trim,
            frame
                .cutoff_mod_uniform_semitones
                .zip(uniform_trim)
                .map(|(semitones, trim)| semitones + trim),
        );
        let max_cutoff = (rate * 0.45).min(MAX_CUTOFF_HZ);
        let value = modulated_tpt_coefficient(frame.cutoff_hz, modulation, max_cutoff, rate);
        self.coefficient_cache[register].store(&frame, rate, value)
    }

    fn static_coefficient(&mut self, frame: &FilterFrame, register: usize, rate: f32) -> WideF32 {
        let key = [
            rate.to_bits(),
            self.self_osc_pitch_tuning_cents.to_bits(),
            u32::from(frame.poles) | u32::from(frame.two_pole_self_oscillation) << 8,
        ];
        let resonance = frame.resonance_control.to_array().map(f32::to_bits);
        let trim = V::<1>::from_registers([self.pitch_trim_semitones(frame)]);
        let cache = &mut self.static_coefficient_cache[register];
        if cache.key == key && cache.resonance == resonance {
            return cache.value;
        }

        let max_cutoff = (rate * 0.45).min(MAX_CUTOFF_HZ);
        let cutoff = (V::<1>::splat(frame.cutoff_hz) * (trim * V::splat(1.0 / 12.0)).exp2())
            .clamp(V::splat(MIN_CUTOFF_HZ), V::splat(max_cutoff));
        let g = (cutoff * V::splat(core::f32::consts::PI / rate)).tan();
        let value = (g / (V::splat(1.0) + g)).registers()[0];
        *cache = StaticCoefficientCache {
            key,
            resonance,
            value,
        };
        value
    }

    /// The pitch trim, in semitones per lane. It moves the cutoff of a mode
    /// that oscillates, as resonance approaches oscillation, so the Peak's
    /// 2-pole oscillates at the same pitch as its 4-pole.
    fn pitch_trim_semitones(&self, frame: &FilterFrame) -> WideF32 {
        if frame.poles != 4 && !frame.two_pole_self_oscillation {
            return WideF32::ZERO;
        }
        let amount = ((V::<1>::from_registers([frame.resonance_control])
            - V::splat(PITCH_TRIM_START))
            * V::splat(1.0 / (OSCILLATION_ONSET - PITCH_TRIM_START)))
        .clamp(V::ZERO, V::splat(1.0));
        let weight = amount * amount * (V::splat(3.0) - V::splat(2.0) * amount);
        let offset = if frame.poles == 2 {
            TWO_POLE_PITCH_OFFSET_CENTS
        } else {
            0.0
        };
        (weight * V::splat((self.self_osc_pitch_tuning_cents + offset) / 100.0)).registers()[0]
    }

    fn invalidate_coefficients(&mut self) {
        self.static_coefficient_cache = [StaticCoefficientCache::default(); N];
        for cache in &mut self.coefficient_cache {
            cache.invalidate();
        }
    }
}

impl<const N: usize> BankModel<N> for OtaLite<N> {
    fn reset(&mut self) {
        OtaLite::reset(self);
    }

    fn reset_lane(&mut self, lane: usize) {
        OtaLite::reset_lane(self, lane);
    }

    fn invalidate_coefficients(&mut self) {
        OtaLite::invalidate_coefficients(self);
    }

    fn clear_oversampling_state(&mut self) {
        OtaLite::clear_oversampling_state(self);
    }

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
        OtaLite::process(self, frame)
    }
}

/// The stage after the filter: a cubic soft clip with a small even part.
///
/// It sits outside the resonance loop, so it colours the output without
/// changing the response. The even part fades out before the clip's ceiling.
#[inline(always)]
fn output_stage<const N: usize>(input: V<N>) -> V<N> {
    let limit = V::splat(OUTPUT_CLIP_INPUT);
    let x = input.clamp(-limit, limit);
    let x2 = x * x;
    let taper = (V::splat(1.0) - x2 * V::splat(OUTPUT_ASYMMETRY_FADE)).max(V::ZERO);
    let odd = x * (V::splat(1.0) - x2 * V::splat(OUTPUT_SATURATION));
    odd - x2 * x.abs() * taper * taper * V::splat(OUTPUT_ASYMMETRY)
}

/// `tanh(x)/x` as a numerator and denominator, from the rational
/// `x(27 + x^2)/(27 + 9x^2)`, which saturates at 1 with zero slope at the knee.
#[inline(always)]
fn saturation_gain<const N: usize>(x: V<N>) -> (V<N>, V<N>) {
    let knee = V::splat(SATURATION_KNEE);
    let clamped = x.clamp(-knee, knee);
    let x2 = clamped * clamped;
    let numerator = V::splat(27.0) + x2;
    let beyond_knee = (x.abs() * V::splat(1.0 / SATURATION_KNEE)).max(V::splat(1.0));
    let denominator = (V::splat(27.0) + V::splat(9.0) * x2) * beyond_knee;
    (numerator, denominator)
}

/// The four-pole loop gain: the Peak-fitted law below onset, rising linearly
/// above it.
#[inline(always)]
fn four_pole_loop_gain<const N: usize>(resonance: V<N>) -> V<N> {
    let below = (V::splat(OSCILLATION_ONSET) - resonance).max(V::ZERO);
    let above = (resonance - V::splat(OSCILLATION_ONSET)).max(V::ZERO);
    let below2 = below * below;
    let loss = below2 * (V::splat(LAW_A) + V::splat(LAW_B) * below)
        / (V::splat(1.0) + V::splat(LAW_C) * below2);
    let excess = above * V::splat(ABOVE_ONSET_GAIN) / (above + V::splat(ABOVE_ONSET_KNEE));
    V::splat(4.0) - loss + excess
}

/// The two-pole damping, `1/(2Q)`: negative above onset when the mode may
/// self-oscillate.
#[inline(always)]
fn two_pole_damping<const N: usize>(resonance: V<N>, self_oscillates: bool) -> V<N> {
    let distance = V::splat(1.0) - resonance * V::splat(1.0 / OSCILLATION_ONSET);
    let damping = distance * V::splat(TWO_POLE_DAMPING);
    if !self_oscillates {
        return damping.max(V::splat(TWO_POLE_MIN_DAMPING));
    }
    let above = (resonance - V::splat(OSCILLATION_ONSET)).max(V::ZERO);
    let excess = above * V::splat(TWO_POLE_ABOVE_ONSET_DAMPING)
        / (above + V::splat(TWO_POLE_ABOVE_ONSET_KNEE));
    damping.max(V::ZERO) - excess
}

/// The resonance VCA's relative gain, `f(x)/x`, as a numerator and
/// denominator, from `f(x) = x(1 + x^2)/(1 + x^2 + |x|^3)`. Its cubic knee is
/// harder than `tanh`: the Peak's resonance barely compresses until it nears
/// the oscillation level, then compresses hard.
#[inline(always)]
fn feedback_gain<const N: usize>(tap: V<N>) -> (V<N>, V<N>) {
    let x = tap * V::splat(FEEDBACK_SENSITIVITY);
    let x2 = x * x;
    let numerator = V::splat(1.0) + x2;
    (numerator, numerator + x2 * x.abs())
}

/// The operating point at this sample, extrapolated from the last two.
#[inline(always)]
fn predict<const N: usize>(history: [V<N>; 2]) -> V<N> {
    if EXTRAPOLATE_OPERATING_POINT {
        history[0] + history[0] - history[1]
    } else {
        history[0]
    }
}

#[inline(always)]
fn push<const N: usize>(history: &mut [V<N>; 2], value: V<N>) {
    *history = [value, history[0]];
}

#[inline(always)]
fn commit_tpt_output<const N: usize>(z: &mut V<N>, y: V<N>) {
    *z = y + (y - *z);
}

// The tests play the model as a voice filter, which it is not beside another one.
#[cfg(all(
    test,
    any(
        feature = "filter-all",
        not(any(
            feature = "filter-cascaded-svf",
            feature = "filter-ota-cascade",
            feature = "filter-transistor-ladder",
            feature = "filter-state-variable",
        )),
    ),
))]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::{
        dsp::filter::{Filter, FilterOversampling, FilterType},
        math::WideF32,
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    #[test]
    fn saturation_gain_matches_tanh_shape() {
        for step in 0..=60 {
            let x = step as f32 * 0.1;
            let (numerator, denominator) = super::saturation_gain(super::V::<1>::splat(x));
            let value = x * numerator.lane(0) / denominator.lane(0);
            let expected = (x as f64).tanh() as f32;
            assert!(
                (value - expected).abs() < 0.025,
                "x={x} value={value} tanh={expected}"
            );
        }
    }

    #[test]
    fn distortion_rises_with_input_level() {
        let mut previous = 0.0;
        for amplitude in [0.063, 0.25, 0.5, 1.0, 2.0, 4.0] {
            let thd = passband_thd(amplitude, 0.0);
            assert!(
                thd > previous,
                "amplitude={amplitude} thd={thd} previous={previous}"
            );
            previous = thd;
        }
        // The Peak's saw harmonics did not move with level, so one full-level
        // oscillator stays clean; overdriven inputs saturate the stages.
        assert!(passband_thd(1.0, 0.0) < 0.001);
        assert!(passband_thd(4.0, 0.0) > 0.005);
    }

    #[test]
    fn distortion_does_not_depend_on_the_resonance_knob_alone() {
        // Quiet signals stay clean at high resonance.
        assert!(passband_thd(0.02, 0.8) < 0.002);
    }

    #[test]
    fn resonance_peak_is_audible_from_mid_knob_across_the_range() {
        for cutoff in [60.0, 250.0, 1_000.0, 4_000.0, 12_000.0] {
            let peak = gain(cutoff, 0.5, cutoff, 4) / gain(cutoff, 0.5, cutoff * 0.25, 4);
            let peak_db = 20.0 * peak.log10();
            assert!(peak_db > 3.0, "cutoff={cutoff} peak={peak_db:.2} dB");
        }
    }

    #[test]
    fn small_signal_peaks_follow_the_peak_law() {
        // The Peak's resonant peaks over its passband at MIDI steps 64, 89 and 102.
        for (step, expected_db) in [(64.0f32, 8.8f32), (89.0, 17.0), (102.0, 27.2)] {
            let resonance = step / 127.0;
            let passband = gain(1_000.0, resonance, 250.0, 4);
            let peak = (0..60)
                .map(|index| gain(1_000.0, resonance, 700.0 * 1.0075f32.powi(index), 4))
                .fold(0.0f32, f32::max);
            let peak_db = 20.0 * (peak / passband).log10();
            assert!(
                (peak_db - expected_db).abs() < 1.5,
                "step={step} peak={peak_db:.2} dB expected={expected_db}"
            );
        }
    }

    #[test]
    fn two_pole_resonance_peaks_near_the_cutoff_without_oscillating() {
        // The Peak's 2-pole is 3.9 dB down at the cutoff with no resonance.
        let open_db =
            20.0 * (gain(1_000.0, 0.0, 1_000.0, 2) / gain(1_000.0, 0.0, 100.0, 2)).log10();
        assert!((open_db + 3.9).abs() < 0.5, "open={open_db:.2} dB");
        let peak = gain(1_000.0, 1.0, 1_000.0, 2);
        let above = gain(1_000.0, 1.0, 1_100.0, 2);
        let below = gain(1_000.0, 1.0, 900.0, 2);
        assert!(peak > above && peak > below, "{below} {peak} {above}");
        assert!(
            peak > gain(1_000.0, 0.0, 1_000.0, 2) * 10.0,
            "resonant={peak}"
        );
        // Only the noise floor's ringing is left: an oscillation would be ~1.
        let tail = free_run(1_000.0, 1.0, 2, 1.0);
        assert!(rms(&tail) < 0.01, "two-pole tail rms {}", rms(&tail));
    }

    #[test]
    fn two_pole_self_oscillates_when_enabled() {
        // The Peak's 2-pole oscillates from MIDI step 119, at its 4-pole's
        // pitch and 4.7 dB below it.
        let mut quiet = configured(1_000.0, 117.0 / 127.0, 2);
        quiet.set_two_pole_self_oscillation(true);
        assert!(rms(&run_free(&mut quiet, 1.0)) < 0.1);

        let mut two_pole = configured(523.25, 1.0, 2);
        two_pole.set_two_pole_self_oscillation(true);
        let two_pole = run_free(&mut two_pole, 2.0);
        let four_pole = free_run(523.25, 1.0, 4, 2.0);
        let cents = 1200.0 * (crossing_pitch(&two_pole) / crossing_pitch(&four_pole)).log2();
        assert!(
            cents.abs() < 10.0,
            "two-pole is {cents:.1} cents from the four-pole"
        );
        let level_db = 20.0 * (rms(&two_pole) / rms(&four_pole)).log10();
        assert!(
            (-6.5..-3.0).contains(&level_db),
            "two-pole level {level_db:.1} dB"
        );
    }

    #[test]
    fn output_saturation_adds_the_peak_harmonics() {
        // The Peak at step 127, second and third harmonic: 4-pole -44.0 and
        // -27.5 dBc, 2-pole -42.1 and -40.1 dBc. Without the output stage the
        // third harmonic is below -50 dBc.
        assert!(harmonic_db(&free_run(523.25, 1.0, 4, 2.0), 3) < -50.0);
        for (poles, second, third) in [(4, -44.0, -27.5), (2, -42.1, -40.1)] {
            let mut filter = configured(523.25, 1.0, poles);
            filter.set_two_pole_self_oscillation(true);
            filter.set_output_saturation(true);
            let tail = run_free(&mut filter, 2.0);
            let measured = [harmonic_db(&tail, 2), harmonic_db(&tail, 3)];
            assert!(
                (measured[0] - second).abs() < 3.0 && (measured[1] - third).abs() < 3.0,
                "{poles}-pole second {:.1} dBc, third {:.1} dBc",
                measured[0],
                measured[1]
            );
        }
    }

    #[test]
    fn self_oscillation_tracks_cutoff() {
        for cutoff in [65.406, 130.81, 261.63, 523.25, 1_046.5] {
            let tail = free_run(cutoff, 1.0, 4, 2.0);
            let pitch = crossing_pitch(&tail);
            let cents = 1200.0 * (pitch / cutoff).log2() + super::SATURATION_PITCH_DROP_CENTS;
            assert!(
                cents.abs() < 15.0,
                "cutoff={cutoff} pitch={pitch} cents={cents:.1}"
            );
            // The Peak's oscillation peaks 9.5 dB above a full-level saw.
            let level = rms(&tail);
            assert!((1.6..2.8).contains(&level), "cutoff={cutoff} rms={level}");
        }
    }

    #[test]
    fn self_oscillation_locks_to_a_harmonic_on_the_cutoff() {
        // E3's sixth harmonic is 988.9 Hz. With the cutoff on it at full
        // resonance, the oscillation joins the harmonic; a detuned one beats
        // against it and the level flutters by more than 10%.
        let mut filter = configured(988.0, 1.0, 4);
        let mut phase = 0.0f32;
        let output: Vec<f32> = (0..(SAMPLE_RATE as usize * 3))
            .map(|_| {
                phase = (phase + 164.814 / SAMPLE_RATE).fract();
                process(&mut filter, 2.0 * phase - 1.0)
            })
            .collect();
        let levels: Vec<f32> = output[SAMPLE_RATE as usize..]
            .chunks(480)
            .map(rms)
            .collect();
        let mean = levels.iter().sum::<f32>() / levels.len() as f32;
        let spread = (levels
            .iter()
            .map(|level| (level - mean).powi(2))
            .sum::<f32>()
            / levels.len() as f32)
            .sqrt();
        assert!(spread / mean < 0.04, "level flutter {:.3}", spread / mean);
    }

    #[test]
    fn self_oscillation_starts_near_the_top_of_the_knob() {
        // The Peak first oscillates at MIDI step 119, at full level by 120.
        assert!(rms(&free_run(1_000.0, 117.0 / 127.0, 4, 1.0)) < 0.1);
        assert!(rms(&free_run(1_000.0, 119.0 / 127.0, 4, 1.0)) > 0.3);
        assert!(rms(&free_run(1_000.0, 120.0 / 127.0, 4, 1.0)) > 1.2);
    }

    #[test]
    fn resonance_sweep_has_no_large_steps() {
        // The second difference of a smooth signal is small; a click is not.
        // A full-level oscillation at 1 kHz alone reaches about 0.06.
        let mut filter = configured(1_000.0, 0.0, 4);
        let mut history = [0.0f32; 2];
        let mut largest = 0.0f32;
        for step in 0..=127 {
            filter.set_resonance(step as f32 / 127.0);
            for index in 0..480 {
                let input =
                    (core::f32::consts::TAU * 220.0 * index as f32 / SAMPLE_RATE).sin() * 0.5;
                let output = process(&mut filter, input);
                largest = largest.max((output - 2.0 * history[0] + history[1]).abs());
                history = [output, history[0]];
            }
        }
        assert!(largest < 0.15, "largest second difference {largest}");
    }

    #[test]
    fn silence_stays_silent_below_the_noise_floor_resonance() {
        let mut filter = configured(1_000.0, 0.7, 4);
        for _ in 0..4_800 {
            assert_eq!(process(&mut filter, 0.0), 0.0);
        }
    }

    #[test]
    fn oversampling_keeps_the_small_signal_response() {
        for (cutoff, frequency) in [(1_000.0, 250.0), (1_000.0, 1_000.0), (8_000.0, 8_000.0)] {
            let off = gain_with(cutoff, 0.6, frequency, 4, FilterOversampling::Off);
            let x4 = gain_with(cutoff, 0.6, frequency, 4, FilterOversampling::X4);
            assert!(
                // Bilinear compression of a peak near Nyquist accounts for
                // the 1x difference at 8 kHz.
                (off / x4 - 1.0).abs() < 0.15,
                "cutoff={cutoff} frequency={frequency} off={off} x4={x4}"
            );
        }
    }

    fn passband_thd(amplitude: f32, resonance: f32) -> f32 {
        let (fundamental, harmonics) = sine_analysis(
            1_000.0,
            resonance,
            250.0,
            amplitude,
            4,
            FilterOversampling::Off,
        );
        harmonics / fundamental
    }

    fn gain(cutoff: f32, resonance: f32, frequency: f32, poles: u8) -> f32 {
        gain_with(cutoff, resonance, frequency, poles, FilterOversampling::Off)
    }

    fn gain_with(
        cutoff: f32,
        resonance: f32,
        frequency: f32,
        poles: u8,
        oversampling: FilterOversampling,
    ) -> f32 {
        let amplitude = 1.0e-3;
        sine_analysis(cutoff, resonance, frequency, amplitude, poles, oversampling).0 / amplitude
    }

    /// Fundamental amplitude and the root sum of harmonics 2 to 8.
    fn sine_analysis(
        cutoff: f32,
        resonance: f32,
        frequency: f32,
        amplitude: f32,
        poles: u8,
        oversampling: FilterOversampling,
    ) -> (f32, f32) {
        let mut filter = configured(cutoff, resonance, poles);
        filter.set_oversampling(oversampling);
        let settle = 24_000;
        let cycles = (frequency * 0.25).ceil().max(8.0);
        let measure = (cycles * SAMPLE_RATE / frequency).round() as usize;
        let step = core::f64::consts::TAU * f64::from(frequency) / f64::from(SAMPLE_RATE);
        let mut output = Vec::with_capacity(measure);
        for index in 0..settle + measure {
            let value = process(&mut filter, (step * index as f64).sin() as f32 * amplitude);
            if index >= settle {
                output.push(value);
            }
        }
        let component = |order: usize| {
            let (sin_sum, cos_sum) = output.iter().enumerate().fold(
                (0.0f64, 0.0f64),
                |(sin_sum, cos_sum), (index, &sample)| {
                    let phase = step * order as f64 * (settle + index) as f64;
                    (
                        sin_sum + f64::from(sample) * phase.sin(),
                        cos_sum + f64::from(sample) * phase.cos(),
                    )
                },
            );
            2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / output.len() as f64
        };
        let harmonics = (2..=8)
            .filter(|order| frequency * (*order as f32) < SAMPLE_RATE * 0.5)
            .map(|order| component(order).powi(2))
            .sum::<f64>()
            .sqrt();
        (component(1) as f32, harmonics as f32)
    }

    fn free_run(cutoff: f32, resonance: f32, poles: u8, seconds: f32) -> Vec<f32> {
        run_free(&mut configured(cutoff, resonance, poles), seconds)
    }

    /// The second half of `seconds` of a kicked filter's free run.
    fn run_free(filter: &mut Filter, seconds: f32) -> Vec<f32> {
        for _ in 0..32 {
            let _ = process(filter, 0.1);
        }
        let frames = (SAMPLE_RATE * seconds) as usize;
        let mut samples = Vec::with_capacity(frames / 2);
        for frame in 0..frames {
            let output = process(filter, 0.0);
            assert!(output.is_finite());
            if frame >= frames / 2 {
                samples.push(output);
            }
        }
        samples
    }

    fn configured(cutoff: f32, resonance: f32, poles: u8) -> Filter {
        let mut filter = Filter::new(FilterType::OtaLite);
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
                WideF32::splat(69.0),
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
        match (crossings.first(), crossings.last()) {
            (Some(first), Some(last)) if crossings.len() > 1 => {
                (crossings.len() - 1) as f32 * SAMPLE_RATE / (last - first)
            }
            _ => 0.0,
        }
    }

    /// Level of a harmonic of the oscillation against its fundamental.
    fn harmonic_db(samples: &[f32], harmonic: u32) -> f32 {
        let pitch = f64::from(crossing_pitch(samples));
        let component = |multiple: f64| {
            let step = core::f64::consts::TAU * pitch * multiple / f64::from(SAMPLE_RATE);
            let length = samples.len() as f64;
            let (mut real, mut imaginary) = (0.0f64, 0.0f64);
            for (index, sample) in samples.iter().enumerate() {
                let position = index as f64;
                let window = 0.5 - 0.5 * (core::f64::consts::TAU * position / length).cos();
                let value = f64::from(*sample) * window;
                real += value * (step * position).cos();
                imaginary += value * (step * position).sin();
            }
            real.hypot(imaginary)
        };
        (20.0 * (component(f64::from(harmonic)) / component(1.0)).log10()) as f32
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }
}
