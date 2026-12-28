//! Parts shared by the models built from trapezoidal one-pole stages whose
//! saturation is linearised at the previous samples' operating point: the
//! cached stage coefficient, the saturation curve, the operating-point
//! history and the noise floor that starts self-oscillation.

use crate::{
    dsp::filter::{
        FilterBankFrame, FilterFrame, MAX_CUTOFF_HZ, MIN_CUTOFF_HZ,
        coefficient_cache::CoefficientCache,
        coefficient_math::{PreparedCutoffModulation, modulated_tpt_coefficient},
    },
    math::{
        WideF32,
        vector::{F32Rows, Vectorised, unrolled},
    },
};

pub(super) type V<const N: usize> = Vectorised<WideF32, N>;

/// Saturation curve knee: `x(27 + x^2)/(27 + 9x^2)` reaches 1 with zero slope here.
const SATURATION_KNEE: f32 = 3.0;
/// Highest stage cutoff, as a share of the processing rate.
const MAX_CUTOFF_TO_RATE: f32 = 0.45;

#[derive(Clone, Copy, Default)]
struct StaticCoefficientCache {
    /// Sample rate, pitch trim in cents, and pole count.
    key: [u32; 3],
    /// The resonance bits of every lane, which set the trim.
    resonance: [u32; WideF32::LANES],
    value: WideF32,
}

/// The stage coefficient `a = G/(1 + G)`, with `G = tan(pi*fc/fs)`, cached per
/// register for static and for modulated cutoffs.
pub(super) struct StageCoefficients<const N: usize> {
    static_cache: [StaticCoefficientCache; N],
    modulated_cache: [CoefficientCache<WideF32>; N],
}

impl<const N: usize> Default for StageCoefficients<N> {
    fn default() -> Self {
        Self {
            static_cache: [StaticCoefficientCache::default(); N],
            modulated_cache: [CoefficientCache::default(); N],
        }
    }
}

impl<const N: usize> StageCoefficients<N> {
    /// The coefficient of every register. `trim_cents` is the pitch trim the
    /// model applies at full weight; `trim_weight` gives each lane's share of
    /// it from the register's frame.
    #[inline(always)]
    pub(super) fn coefficients(
        &mut self,
        frame: &FilterBankFrame<N>,
        rate: f32,
        trim_cents: f32,
        trim_weight: impl Fn(&FilterFrame) -> WideF32,
    ) -> V<N> {
        V::from_registers(unrolled(|register| {
            self.register_coefficients(
                frame.register(register),
                register,
                rate,
                trim_cents,
                &trim_weight,
            )
        }))
    }

    pub(super) fn invalidate(&mut self) {
        self.static_cache = [StaticCoefficientCache::default(); N];
        for cache in &mut self.modulated_cache {
            cache.invalidate();
        }
    }

    #[inline(always)]
    fn register_coefficients(
        &mut self,
        frame: FilterFrame,
        register: usize,
        rate: f32,
        trim_cents: f32,
        trim_weight: &impl Fn(&FilterFrame) -> WideF32,
    ) -> WideF32 {
        if frame.static_cutoff {
            return self.static_coefficient(&frame, register, rate, trim_cents, trim_weight);
        }
        if let Some(value) = self.modulated_cache[register].lookup(&frame, rate) {
            return value;
        }

        let trim = trim_semitones(&frame, trim_cents, trim_weight);
        let uniform_trim = V::<1>::from_registers([trim]).uniform_value();
        let modulation = PreparedCutoffModulation::new(
            frame.cutoff_mod_semitones + trim,
            frame
                .cutoff_mod_uniform_semitones
                .zip(uniform_trim)
                .map(|(semitones, trim)| semitones + trim),
        );
        let max_cutoff = (rate * MAX_CUTOFF_TO_RATE).min(MAX_CUTOFF_HZ);
        let value = modulated_tpt_coefficient(frame.cutoff_hz, modulation, max_cutoff, rate);
        self.modulated_cache[register].store(&frame, rate, value)
    }

    fn static_coefficient(
        &mut self,
        frame: &FilterFrame,
        register: usize,
        rate: f32,
        trim_cents: f32,
        trim_weight: &impl Fn(&FilterFrame) -> WideF32,
    ) -> WideF32 {
        let key = [rate.to_bits(), trim_cents.to_bits(), u32::from(frame.poles)];
        let resonance = frame.resonance_control.to_array().map(f32::to_bits);
        let cache = &mut self.static_cache[register];
        if cache.key == key && cache.resonance == resonance {
            return cache.value;
        }

        let trim = V::<1>::from_registers([trim_semitones(frame, trim_cents, trim_weight)]);
        let max_cutoff = (rate * MAX_CUTOFF_TO_RATE).min(MAX_CUTOFF_HZ);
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
}

/// A noise floor that lets a loop start oscillating from silence.
pub(super) struct NoiseFloor<const N: usize> {
    seed: F32Rows<u32, N>,
}

impl<const N: usize> Default for NoiseFloor<N> {
    fn default() -> Self {
        Self {
            // A seed per lane of a register, so a voice gets the same noise
            // in any grouping.
            seed: F32Rows::from_fn(|element| {
                let lane = (element % WideF32::LANES) as u32;
                0x9e37_79b9u32.wrapping_mul(lane + 1) ^ 0x2545_f491
            }),
        }
    }
}

impl<const N: usize> NoiseFloor<N> {
    /// Noise of the given level in the lanes whose resonance is above `start`.
    pub(super) fn sample(&mut self, resonance: V<N>, start: f32, level: f32) -> V<N> {
        let enabled = resonance.gt(V::splat(start));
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
            let seed = self.seed[element]
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            self.seed[element] = seed;
            ((seed >> 8) as f32) * (2.0 / 16_777_216.0) - 1.0
        });
        V::select(enabled, noise * V::splat(level), V::ZERO)
    }
}

/// `tanh(x)/x` as a numerator and denominator, from the rational
/// `x(27 + x^2)/(27 + 9x^2)`, which saturates at 1 with zero slope at the knee.
#[inline(always)]
pub(super) fn saturation_gain<const N: usize>(x: V<N>) -> (V<N>, V<N>) {
    let knee = V::splat(SATURATION_KNEE);
    let clamped = x.clamp(-knee, knee);
    let x2 = clamped * clamped;
    let numerator = V::splat(27.0) + x2;
    let beyond_knee = (x.abs() * V::splat(1.0 / SATURATION_KNEE)).max(V::splat(1.0));
    let denominator = (V::splat(27.0) + V::splat(9.0) * x2) * beyond_knee;
    (numerator, denominator)
}

/// The operating point at this sample, extrapolated from the last two.
#[inline(always)]
pub(super) fn predict<const N: usize>(history: [V<N>; 2]) -> V<N> {
    history[0] + history[0] - history[1]
}

#[inline(always)]
pub(super) fn push<const N: usize>(history: &mut [V<N>; 2], value: V<N>) {
    *history = [value, history[0]];
}

/// Stores a trapezoidal integrator's state from its output.
#[inline(always)]
pub(super) fn commit_tpt_output<const N: usize>(z: &mut V<N>, y: V<N>) {
    *z = y + (y - *z);
}

/// A weight that rises smoothly from 0 at `start` to 1 at `end`.
#[inline(always)]
pub(super) fn smooth_ramp(value: WideF32, start: f32, end: f32) -> WideF32 {
    let amount = ((V::<1>::from_registers([value]) - V::splat(start))
        * V::splat(1.0 / (end - start)))
    .clamp(V::ZERO, V::splat(1.0));
    (amount * amount * (V::splat(3.0) - V::splat(2.0) * amount)).registers()[0]
}

fn trim_semitones(
    frame: &FilterFrame,
    trim_cents: f32,
    trim_weight: &impl Fn(&FilterFrame) -> WideF32,
) -> WideF32 {
    if trim_cents == 0.0 {
        return WideF32::ZERO;
    }
    (V::<1>::from_registers([trim_weight(frame)]) * V::splat(trim_cents / 100.0)).registers()[0]
}
