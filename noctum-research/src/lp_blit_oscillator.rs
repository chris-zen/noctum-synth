//! Plan 13 Branch B: LP-BLIT oscillator (Kraft & Zölzer, DAFx-17).
//!
//! The sinc pulse of classic BLIT is replaced by the Hammerich pulse
//! `alpha*sin(w_c t)/sinh(alpha*w_c t)`, giving independent cutoff (N_h
//! harmonics) and stop-band roll-off (alpha). An alias-safety constraint
//! co-limits N_h and alpha. Saw / square / triangle are produced by Brandt's
//! second-order zero-DC leaky integrator (triangle = double integration with a
//! pitch-proportional second gain).
//!
//! Causality: the symmetric pulse is delayed by its half-length so the kernel is
//! causal; the delay is reported as `latency_samples`. Per-pulse area
//! normalization is deliberately NOT used (it modulates the train at the
//! impulse-grid beat frequency, which the leaky integrator's large near-DC gain
//! amplifies); a single global pulse-area constant is used instead.

use crate::registry::{ResearchError, ResearchRenderCase};
use noctum_core::dsp::{Waveform, oscillator::analog_oscillator::pulse_width_from_shape};

// Support is shortened from the actual edge rate when necessary so static
// cases leave endpoint headroom in this fixed pool.
const MAX_IMPULSES: usize = 192;
pub(crate) const MAX_LP_BLIT_LATENCY_SAMPLES: u32 = 4_096;

#[derive(Debug, Clone, Copy)]
struct Impulse {
    age: f32,
    sign: f32,
    omega_c: f32,
    alpha: f32,
    half: f32,
    inv_area: f32,
}

const EMPTY_IMPULSE: Impulse = Impulse {
    age: 0.0,
    sign: 0.0,
    omega_c: 0.0,
    alpha: 0.0,
    half: 0.0,
    inv_area: 0.0,
};

#[derive(Debug, Clone, Copy)]
struct LeakyIntegrator {
    gamma: f32,
    gain: f32,
    y1: f32,
    y2: f32,
    x1: f32,
}

impl LeakyIntegrator {
    fn new(sample_rate_hz: f32, cutoff_hz: f32, gain: f32) -> Self {
        Self {
            gamma: libm::expf(-core::f32::consts::TAU * cutoff_hz / sample_rate_hz),
            gain,
            y1: 0.0,
            y2: 0.0,
            x1: 0.0,
        }
    }

    fn reset(&mut self) {
        self.y1 = 0.0;
        self.y2 = 0.0;
        self.x1 = 0.0;
    }

    fn process(&mut self, x: f32) -> f32 {
        let g = self.gamma;
        let y = self.gain * (x - self.x1) + 2.0 * g * self.y1 - g * g * self.y2;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

pub(crate) struct LpBlitOscillator {
    sample_rate_hz: f32,
    frequency_hz: f32,
    requested_harmonics: f32,
    alpha: f32,
    waveform: Waveform,

    harmonics: f32,
    cutoff_hz: f32,
    eff_alpha: f32,
    pulse_half: f32,
    pulse_inv_area: f32,

    phase: f32,
    width: f32,
    impulses: [Impulse; MAX_IMPULSES],
    impulse_count: usize,
    dropped_impulses: u32,

    integrator: LeakyIntegrator,
    integrator2: LeakyIntegrator,
}

const MIN_ALPHA: f32 = 0.05;
const INTEGRATOR_CUTOFF_HZ: f32 = 10.0;

fn tail_argument(floor_db: f32) -> f32 {
    let epsilon = libm::powf(10.0, -floor_db / 20.0);
    let arg = (1.0 - 2.0 * epsilon).clamp(-1.0 + 1.0e-12, 1.0 - 1.0e-12);
    0.5 * libm::logf((1.0 + arg) / (1.0 - arg))
}

fn resolve(frequency_hz: f32, harmonics: f32, alpha: f32, fs: f32, floor_db: f32) -> (f32, f32) {
    let nyquist = fs * 0.5;
    let max_cutoff = nyquist * 0.99;
    let alpha = alpha.max(MIN_ALPHA);
    let mut cutoff = (harmonics * frequency_hz).min(max_cutoff);
    let x = tail_argument(floor_db);
    let alpha_safe = if cutoff > 0.0 {
        (nyquist / cutoff - 1.0) / (4.0 * x)
    } else {
        f32::INFINITY
    };
    let mut alpha = if alpha > alpha_safe {
        alpha_safe.max(MIN_ALPHA)
    } else {
        alpha
    };
    let min_alpha_limit = nyquist / (1.0 + 4.0 * MIN_ALPHA * x);
    if cutoff > min_alpha_limit {
        cutoff = min_alpha_limit;
        alpha = MIN_ALPHA;
    }
    (cutoff, alpha)
}

impl LpBlitOscillator {
    pub(crate) fn new(sample_rate_hz: f32) -> Self {
        let (cutoff, eff_alpha) = resolve(220.0, 16.0, 0.8, sample_rate_hz, 60.0);
        let mut oscillator = Self {
            sample_rate_hz,
            frequency_hz: 220.0,
            requested_harmonics: 16.0,
            alpha: 0.8,
            waveform: Waveform::Saw,
            harmonics: cutoff / 220.0,
            cutoff_hz: cutoff,
            eff_alpha,
            pulse_half: 0.0,
            pulse_inv_area: 0.0,
            phase: 0.0,
            width: 0.5,
            impulses: [EMPTY_IMPULSE; MAX_IMPULSES],
            impulse_count: 0,
            dropped_impulses: 0,
            integrator: LeakyIntegrator::new(sample_rate_hz, INTEGRATOR_CUTOFF_HZ, 2.0),
            integrator2: LeakyIntegrator::new(
                sample_rate_hz,
                INTEGRATOR_CUTOFF_HZ,
                4.0 * 220.0 / sample_rate_hz,
            ),
        };
        oscillator.update_kernel();
        oscillator
    }

    fn clear_state(&mut self) {
        self.impulse_count = 0;
        self.dropped_impulses = 0;
        self.integrator.reset();
        self.integrator2.reset();
    }

    pub(crate) fn configure(&mut self, case: ResearchRenderCase) -> Result<(), ResearchError> {
        self.sample_rate_hz = case.sample_rate_hz;
        self.frequency_hz = case.frequency_hz;
        self.waveform = case.waveform;
        if !matches!(
            case.waveform,
            Waveform::Saw | Waveform::Triangle | Waveform::Pulse
        ) {
            return Err(ResearchError::UnsupportedEvent);
        }
        self.width = pulse_width_from_shape(case.shape);
        self.update_params();
        self.integrator = LeakyIntegrator::new(case.sample_rate_hz, INTEGRATOR_CUTOFF_HZ, 2.0);
        self.integrator2 = LeakyIntegrator::new(
            case.sample_rate_hz,
            INTEGRATOR_CUTOFF_HZ,
            4.0 * case.frequency_hz / case.sample_rate_hz,
        );
        self.clear_state();
        if case.reset_phase {
            self.phase = 0.0;
        }
        Ok(())
    }

    fn update_params(&mut self) {
        let (cutoff, eff_alpha) = resolve(
            self.frequency_hz,
            self.requested_harmonics,
            self.alpha,
            self.sample_rate_hz,
            60.0,
        );
        self.cutoff_hz = cutoff;
        self.eff_alpha = eff_alpha;
        self.harmonics = cutoff / self.frequency_hz;
        self.integrator2.gain = 4.0 * self.frequency_hz / self.sample_rate_hz;
        self.update_kernel();
    }

    fn update_kernel(&mut self) {
        let omega_c = core::f32::consts::TAU * self.cutoff_hz / self.sample_rate_hz;
        let decay = 120.0 * core::f32::consts::LN_10 / 20.0;
        let half = decay / (self.eff_alpha * omega_c).max(1.0e-9);
        let phase_increment = self.frequency_hz / self.sample_rate_hz;
        // A pulse waveform produces at most two edges per cycle. Limit support
        // from the actual edge rate, with endpoint headroom, so every valid
        // static case fits the fixed impulse pool even near 0.49 * fs.
        let pool_half = (MAX_IMPULSES as f32 - 8.0) / (4.0 * phase_increment.max(1.0e-9));
        self.pulse_half = half
            .clamp(4.0, MAX_LP_BLIT_LATENCY_SAMPLES as f32)
            .min(pool_half.max(4.0));

        // Integral of alpha*sin(w*t)/sinh(alpha*w*t). Because the resolved
        // spectrum is below Nyquist, its sampled area equals the continuous
        // area to the alias-safety floor. The 120 dB taper changes it by less
        // than that floor and avoids a frequency-dependent normalization loop.
        let area = core::f32::consts::PI / omega_c.max(1.0e-9)
            * libm::tanhf(core::f32::consts::PI / (2.0 * self.eff_alpha));
        self.pulse_inv_area = if area.abs() > 1.0e-12 {
            1.0 / area
        } else {
            0.0
        };
    }

    pub(crate) fn reset(&mut self, reset_phase: bool) {
        self.clear_state();
        if reset_phase {
            self.phase = 0.0;
        }
    }

    pub(crate) fn set_frequency(&mut self, frequency_hz: f32) {
        self.frequency_hz = frequency_hz;
        // Existing pulses must retain their old kernel. Flushing them avoids
        // stale long tails and bounds a low-to-high pitch transition; the
        // leaky-integrator state is deliberately preserved for continuity.
        self.impulse_count = 0;
        self.update_params();
    }

    pub(crate) fn set_shape(&mut self, shape: f32) {
        let next_width = pulse_width_from_shape(shape);
        if self.waveform == Waveform::Pulse {
            let was_high = self.phase < self.width;
            let is_high = self.phase < next_width;
            if was_high != is_high {
                self.push_impulse(0.0, if is_high { 1.0 } else { -1.0 });
            }
        }
        self.width = next_width;
    }

    pub(crate) fn set_parameter(&mut self, id: &str, value: f32) -> Result<(), ResearchError> {
        match id {
            "harmonics" => {
                if !value.is_finite() || !(1.0..=64.0).contains(&value) {
                    return Err(ResearchError::InvalidParameterValue);
                }
                self.requested_harmonics = value;
                self.impulse_count = 0;
                self.update_params();
                Ok(())
            }
            "alpha" => {
                if !value.is_finite() || !(0.01..=10.0).contains(&value) {
                    return Err(ResearchError::InvalidParameterValue);
                }
                self.alpha = value;
                self.impulse_count = 0;
                self.update_params();
                Ok(())
            }
            _ => Err(ResearchError::UnknownParameter),
        }
    }

    pub(crate) fn parameter_value(&self, id: &str) -> Option<f32> {
        match id {
            "harmonics" => Some(self.requested_harmonics),
            "alpha" => Some(self.alpha),
            _ => None,
        }
    }

    fn pulse(omega_c: f32, alpha: f32, t: f32) -> f32 {
        let x = alpha * omega_c * t;
        if x.abs() < 1.0e-4 {
            let wt = omega_c * t;
            return 1.0 - (1.0 + alpha * alpha) * wt * wt / 6.0;
        }
        alpha * libm::sinf(omega_c * t) / libm::sinhf(x)
    }

    fn taper(t: f32, half: f32) -> f32 {
        let edge = (t / half).abs();
        if edge <= 0.75 {
            1.0
        } else if edge >= 1.0 {
            0.0
        } else {
            0.5 * (1.0 + libm::cosf(core::f32::consts::PI * (edge - 0.75) / 0.25))
        }
    }

    fn push_impulse(&mut self, fractional_offset: f32, sign: f32) {
        if self.impulse_count < MAX_IMPULSES {
            self.impulses[self.impulse_count] = Impulse {
                age: -fractional_offset,
                sign,
                omega_c: core::f32::consts::TAU * self.cutoff_hz / self.sample_rate_hz,
                alpha: self.eff_alpha,
                half: self.pulse_half,
                inv_area: self.pulse_inv_area,
            };
            self.impulse_count += 1;
        } else {
            self.dropped_impulses = self.dropped_impulses.saturating_add(1);
        }
    }

    fn prune(&mut self) {
        let mut write = 0;
        for read in 0..self.impulse_count {
            if self.impulses[read].age <= 2.0 * self.impulses[read].half + 2.0 {
                self.impulses[write] = self.impulses[read];
                write += 1;
            }
        }
        self.impulse_count = write;
    }

    fn train(&self) -> f32 {
        let mut acc = 0.0;
        for i in 0..self.impulse_count {
            let imp = self.impulses[i];
            // Causal pulse: the symmetric kernel is delayed by `half`, with
            // support from event age zero through `2 * half`.
            let t = imp.age - imp.half;
            if t < -imp.half || t > imp.half {
                continue;
            }
            acc += imp.sign
                * Self::pulse(imp.omega_c, imp.alpha, t)
                * Self::taper(t, imp.half)
                * imp.inv_area;
        }
        acc
    }

    pub(crate) fn next_sample(&mut self) -> f32 {
        let fs = self.sample_rate_hz;
        let dt = self.frequency_hz / fs;
        let bipolar = matches!(self.waveform, Waveform::Triangle | Waveform::Pulse);
        let falling_phase = if self.waveform == Waveform::Pulse {
            self.width
        } else {
            0.5
        };

        let prev_phase = self.phase;
        let unwrapped = prev_phase + dt;
        let mut next_phase = unwrapped;

        // Record impulses crossed in this step (pulse-width edge and wrap).
        if bipolar && prev_phase < falling_phase && unwrapped >= falling_phase {
            let frac = (falling_phase - prev_phase) / dt;
            self.push_impulse(frac, -1.0);
        }
        if unwrapped >= 1.0 {
            let frac = (1.0 - prev_phase) / dt;
            self.push_impulse(frac, 1.0);
            next_phase = unwrapped - 1.0;
            // A narrow pulse can rise at wrap and fall again in this same
            // sample. Both edges must enter the train or the integrator
            // accumulates an unmatched positive impulse every cycle.
            if bipolar && next_phase >= falling_phase {
                let falling_frac = (1.0 + falling_phase - prev_phase) / dt;
                self.push_impulse(falling_frac, -1.0);
            }
        }

        let mut train = self.train();
        if !bipolar {
            train -= self.frequency_hz / fs; // remove analytic DC
        }

        let out1 = self.integrator.process(train);
        let output = if self.waveform == Waveform::Triangle {
            self.integrator2.process(out1)
        } else {
            out1
        };

        self.phase = next_phase;
        for impulse in &mut self.impulses[..self.impulse_count] {
            impulse.age += 1.0;
        }
        self.prune();
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worst_case_resolved_pulse_support_fits_fixed_pool() {
        for frequency_hz in [110.0, 23_500.0] {
            let mut oscillator = LpBlitOscillator::new(48_000.0);
            oscillator
                .configure(ResearchRenderCase {
                    waveform: Waveform::Pulse,
                    sample_rate_hz: 48_000.0,
                    frequency_hz,
                    shape: 0.8,
                    warmup_samples: 0,
                    render_samples: 1,
                    seed: 0,
                    reset_phase: true,
                })
                .unwrap();
            oscillator.set_parameter("harmonics", 1.0).unwrap();
            oscillator.set_parameter("alpha", 0.01).unwrap();
            let mut maximum_count = 0;
            for _ in 0..48_000 {
                assert!(oscillator.next_sample().is_finite());
                maximum_count = maximum_count.max(oscillator.impulse_count);
            }
            assert!(maximum_count < MAX_IMPULSES, "pool reached {maximum_count}");
            assert_eq!(oscillator.dropped_impulses, 0, "{frequency_hz} Hz");
        }
    }
}
