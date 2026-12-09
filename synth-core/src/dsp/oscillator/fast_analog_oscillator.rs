//! An experimental copy of [`super::analog_oscillator`] for cost work on
//! Cortex-M7, kept apart so the proven oscillator stays untouched and
//! selectable. It must sound like the original; see `plans/osc-opt/`.

use super::analog_oscillator::OscillatorStep;
use crate::math::vector::unrolled;
use crate::{
    DEFAULT_SAMPLE_RATE,
    dsp::{
        oscillator::blep::{
            BandlimitingMethod, PulseBlepState, blep_pulse, blep_pulse_prepared, blep_saw,
            table_points_per_side_lane,
        },
        rng::DspRng,
    },
    math::{
        F32, WideF32,
        vector::{F32Rows, VMask, Vectorised},
    },
    profiling::{RenderContext, RenderStage},
};

use super::analog_oscillator::{
    MAX_PHASE_INC, MAX_PULSE_WIDTH, MIN_PHASE_INC, MIN_PULSE_WIDTH, REV2_SHAPE_MOD_CENTER, Waveform,
};
const MAX_SLOP_CENTS: f32 = 14.0;
const MAX_POLYBLAMP2_PHASE_INC: f32 = 0.25;
const MIN_POLYBLAMP2_PHASE_INC: f32 = 1.0e-12;
/// Correction-only crossfade length; requested pitch and phase change immediately.
const CORRECTION_TRANSITION_SAMPLES: u8 = 24;
/// Smaller within-tier changes track directly; table-support tier changes always crossfade.
const CORRECTION_STEP_RELATIVE_THRESHOLD: f32 = 0.01;

const LANES: usize = WideF32::LANES;

/// `N` registers of per-element values.
type VecF32<const N: usize> = Vectorised<WideF32, N>;

/// Per-element comparison mask for conditional updates (`select` true branch).
type LaneMask<const N: usize> = VMask<WideF32, N>;

fn to_rows<const N: usize>(values: VecF32<N>) -> F32Rows<f32, N> {
    F32Rows::from_rows(unrolled(|register| values.registers()[register].to_array()))
}

fn from_rows<const N: usize>(rows: F32Rows<f32, N>) -> VecF32<N> {
    Vectorised::from_registers(rows.into_rows().map(WideF32::new))
}

/// Number of BLEP table entries per side of the edge.
const TABLE_SIDE: usize = 2048;
/// Last index of one side, as the lookup scales `t ∈ [0, 1)` by it.
const TABLE_SIDE_SCALE: f32 = (TABLE_SIDE - 1) as f32;

include!("blep_table.rs");

/// Full scale of the 16-bit table: the residual stays within `[-1, 1]`.
const TABLE_Q15: f32 = 32_767.0;

/// The BLEP table in 16 bits (8 KB instead of 16 KB of cache), rounded once.
/// Its quantisation, 1.5e-5, is about 96 dB below the edge it corrects.
static BLEP_TABLE_I16: [i16; 2 * TABLE_SIDE] = {
    let mut table = [0i16; 2 * TABLE_SIDE];
    let mut index = 0;
    while index < 2 * TABLE_SIDE {
        let value = BLEP_TABLE_PIRKLE[index] * TABLE_Q15;
        table[index] = (if value >= 0.0 { value + 0.5 } else { value - 0.5 }) as i16;
        index += 1;
    }
    table
};

/// One cycle of phase in the Q32 accumulator.
const PHASE_ONE: f32 = 4_294_967_296.0;

/// A phase in `[0, 1)` as Q32 (one cycle is 2^32), the accumulator format.
#[inline(always)]
fn phase_to_q32(phase: f32) -> u32 {
    (phase * PHASE_ONE) as u64 as u32
}

/// A Q32 phase as `f32` in `[0, 1)`: the top 24 bits convert exactly, so the
/// result never rounds up to 1.
#[inline(always)]
fn phase_from_q32(phase: u32) -> f32 {
    (phase >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// A signed phase offset in `(-1, 1)` as a Q32 step that wraps.
#[inline(always)]
fn offset_to_q32(offset: f32) -> u32 {
    ((offset * PHASE_ONE) as i64) as u32
}

/// Per-element quantities that depend only on the phase increment, prepared
/// on the control tick so that a sample needs no divide.
#[derive(Clone, Copy)]
struct IncrementTerms<const N: usize> {
    /// Table BLEP correction width per side, `phase_inc * points`.
    window: F32Rows<f32, N>,
    /// `(TABLE_SIDE - 1) / window`: phase distance to table index.
    table_scale: F32Rows<f32, N>,
    /// `1 / phase_inc` (0 when stopped), for the sync offset and polyBLAMP.
    inverse: F32Rows<f32, N>,
    /// The phase increment in Q32.
    increment_q32: F32Rows<u32, N>,
    /// The window in Q32, and the phase above which the left side of the
    /// edge begins, `2^32 - window` (`u32::MAX` when stopped: no correction).
    window_q32: F32Rows<u32, N>,
    left_q32: F32Rows<u32, N>,
    /// `(TABLE_SIDE - 1) * 2^32 / window`: a Q32 phase distance times this,
    /// shifted down by 32, is the table index.
    index_scale: F32Rows<u32, N>,
}

impl<const N: usize> IncrementTerms<N> {
    fn new(phase_inc: VecF32<N>) -> Self {
        let phase_inc = to_rows(phase_inc);
        let mut terms = Self {
            window: F32Rows::splat(0.0),
            table_scale: F32Rows::splat(0.0),
            inverse: F32Rows::splat(0.0),
            increment_q32: F32Rows::splat(0),
            window_q32: F32Rows::splat(0),
            left_q32: F32Rows::splat(u32::MAX),
            index_scale: F32Rows::splat(0),
        };
        for element in 0..VecF32::<N>::LEN {
            let inc = phase_inc[element];
            let window = inc * table_points_per_side_lane(inc) as f32;
            terms.window[element] = window;
            terms.increment_q32[element] = phase_to_q32(inc);
            let window_q32 = phase_to_q32(window);
            if window > 0.0 && window_q32 > 0 {
                terms.table_scale[element] = TABLE_SIDE_SCALE / window;
                terms.inverse[element] = 1.0 / inc;
                terms.window_q32[element] = window_q32;
                terms.left_q32[element] = window_q32.wrapping_neg();
                terms.index_scale[element] =
                    ((TABLE_SIDE_SCALE as f64 * f64::from(PHASE_ONE)) / f64::from(window_q32)) as u32;
            }
        }
        terms
    }
}

/// The table BLEP residual of the saw's falling edge, as
/// `blep::table_blep_falling_correction_lane` computes it, on a Q32 phase: integer edge tests, the index from
/// one 32x32 multiply, and the 16-bit table.
#[inline(always)]
fn falling_correction_q32(phase: u32, window: u32, left: u32, scale: u32) -> f32 {
    if phase > left {
        // Distance to the edge, (1 - phase), as Q32; index (SIDE - 1) - d * scale.
        let distance = phase.wrapping_neg();
        let index = (TABLE_SIDE - 1) - ((u64::from(distance) * u64::from(scale)) >> 32) as usize;
        -f32::from(BLEP_TABLE_I16[index.min(TABLE_SIDE - 1)]) * (1.0 / TABLE_Q15)
    } else if phase < window {
        let index = ((u64::from(phase) * u64::from(scale)) >> 32) as usize + TABLE_SIDE;
        -f32::from(BLEP_TABLE_I16[index.min(2 * TABLE_SIDE - 1)]) * (1.0 / TABLE_Q15)
    } else {
        0.0
    }
}

/// The naive saw `2 * phase - 1` of a Q32 phase: the phase less half a cycle,
/// read as a signed Q31 number.
#[inline(always)]
fn naive_saw_q32(phase: u32) -> f32 {
    (phase.wrapping_sub(1 << 31) as i32) as f32 * (1.0 / 2_147_483_648.0)
}

#[inline(always)]
fn table_saw_q32(phase: u32, terms: (u32, u32, u32)) -> f32 {
    naive_saw_q32(phase) + falling_correction_q32(phase, terms.0, terms.1, terms.2)
}

/// The pulse on a Q32 phase: the second edge's phase is a wrapping subtract.
#[inline(always)]
fn table_pulse_q32(phase: u32, edge: u32, terms: (u32, u32, u32)) -> f32 {
    let naive = if phase >= edge { 1.0 } else { -1.0 };
    let shifted = phase.wrapping_sub(edge);
    naive + falling_correction_q32(phase, terms.0, terms.1, terms.2)
        - falling_correction_q32(shifted, terms.0, terms.1, terms.2)
}

/// [`polyblamp2_triangle`] for one element with the prepared `1 / dt`.
#[inline(always)]
fn polyblamp2_triangle_element(phase: f32, dt: f32, inverse_dt: f32) -> f32 {
    let naive = naive_triangle_scalar(phase);
    if !(dt > 0.0 && dt < MAX_POLYBLAMP2_PHASE_INC) {
        return naive;
    }
    let midpoint_phase = if phase >= 0.5 {
        phase - 0.5
    } else {
        phase + 0.5
    };
    naive + 8.0 * polyblamp2_corner_element(phase, dt, inverse_dt)
        - 8.0 * polyblamp2_corner_element(midpoint_phase, dt, inverse_dt)
}

#[inline(always)]
fn polyblamp2_corner_element(phase_from_corner: f32, dt: f32, inverse_dt: f32) -> f32 {
    let distance = if phase_from_corner < dt {
        phase_from_corner
    } else if phase_from_corner > 1.0 - dt {
        1.0 - phase_from_corner
    } else {
        return 0.0;
    };
    let t = 1.0 - distance * inverse_dt;
    t * t * t * dt * (1.0 / 3.0)
}

/// A virtual-analog oscillator using BLEP/PolyBLEP waveform generation, one
/// independent voice per element of a vector of `N` registers.
///
/// It renders what [`super::AnalogOscillator`] renders, with the work that
/// does not change from sample to sample moved to the control tick: pitch
/// drift ("slop") advances there by the samples rendered since the last tick,
/// and the phase increment, BLEP windows and reciprocals are prepared there.
/// A sample then needs no divide and no per-element search of BLEP tiers.
///
/// Parameter setters stage requests. `update_control` prepares them; `render_audio`
/// reads only applied controls. Phase/reset/sync methods are immediate events.
pub struct FastAnalogOscillator<const N: usize> {
    requested: RequestedParams<N>,
    applied: AppliedParams<N>,
    dirty: DirtyFlags,
    sample_rate: f32,
    inverse_sample_rate: f32,
    /// Phase in Q32: one cycle is 2^32, so it wraps by itself.
    phase: F32Rows<u32, N>,
    /// Phase at the start of the last rendered sample, for the sync offset.
    last_phase: F32Rows<u32, N>,
    phase_inc: VecF32<N>,
    terms: IncrementTerms<N>,
    phase_inc_rows: F32Rows<f32, N>,
    correction_from_phase_inc: VecF32<N>,
    correction_transition_remaining: F32Rows<u8, N>,
    /// One bit per element, set while its `correction_transition_remaining` is non-zero.
    correction_transition_mask: u32,
    pulse_blep: PulseBlepState<N>,
    /// Pulse width and the phase of its rising edge, `1 - width`, per element.
    pulse_width: F32Rows<f32, N>,
    pulse_edge: F32Rows<f32, N>,
    pulse_edge_q32: F32Rows<u32, N>,
    /// Saw/triangle morph: phase shift of the second copy and its blend.
    morph_shift: F32Rows<f32, N>,
    morph_shift_q32: F32Rows<u32, N>,
    morph_amount: F32Rows<f32, N>,
    morph_active: bool,
    shape_rows: F32Rows<f32, N>,
    /// Whether any element is enabled; a muted oscillator skips its waveform.
    audible: bool,
    /// Samples rendered since slop last advanced.
    pending_slop_samples: u32,
    effective_frequency_hz: VecF32<N>,
    last_output: VecF32<N>,
    triangle_integrator: VecF32<N>,
    slop: OscSlopState<N>,
}

impl<const N: usize> Default for FastAnalogOscillator<N> {
    fn default() -> Self {
        const {
            assert!(
                N * LANES <= u32::BITS as usize,
                "the correction mask holds one bit per element"
            )
        };
        let requested = RequestedParams::default();
        let applied = AppliedParams::new(requested);
        let mut oscillator = Self {
            requested,
            dirty: DirtyFlags::default(),
            sample_rate: DEFAULT_SAMPLE_RATE,
            inverse_sample_rate: 1.0 / DEFAULT_SAMPLE_RATE,
            phase: F32Rows::splat(0),
            last_phase: F32Rows::splat(0),
            phase_inc: VecF32::ZERO,
            terms: IncrementTerms::new(VecF32::ZERO),
            phase_inc_rows: F32Rows::splat(0.0),
            correction_from_phase_inc: VecF32::ZERO,
            correction_transition_remaining: F32Rows::splat(0),
            correction_transition_mask: 0,
            pulse_blep: PulseBlepState::new(VecF32::splat(0.5)),
            pulse_width: F32Rows::splat(0.5),
            pulse_edge: F32Rows::splat(0.5),
            pulse_edge_q32: F32Rows::splat(1 << 31),
            morph_shift: F32Rows::splat(0.0),
            morph_shift_q32: F32Rows::splat(0),
            morph_amount: F32Rows::splat(0.0),
            morph_active: false,
            shape_rows: F32Rows::splat(REV2_SHAPE_MOD_CENTER),
            audible: true,
            pending_slop_samples: 0,
            effective_frequency_hz: VecF32::ZERO,
            last_output: VecF32::ZERO,
            triangle_integrator: VecF32::splat(-1.0),
            slop: OscSlopState::new(),
            applied,
        };
        oscillator.prepare_shape();
        oscillator
    }
}

impl<const N: usize> FastAnalogOscillator<N> {
    /// Creates an oscillator running at `sample_rate` with default settings.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            inverse_sample_rate: 1.0 / sample_rate,
            ..Default::default()
        }
    }

    /// Selects saw/pulse edge correction and the triangle bandlimiting path.
    pub fn set_bandlimiting_method(&mut self, method: BandlimitingMethod) {
        if self.requested.method != method {
            self.requested.method = method;
            self.dirty.waveform = true;
        }
    }

    /// Creates an oscillator with seeded drift and the configured bandlimiting default.
    ///
    /// Element `i` is voice `first_voice + i` of the pool and draws its drift from
    /// the random stream (`role`) of that voice, so it sounds the same whichever
    /// block and register it sits in.
    pub fn new_engine_seeded(sample_rate: f32, first_voice: usize, role: usize) -> Self {
        let mut oscillator = Self::new(sample_rate);
        oscillator.slop = OscSlopState::new_seeded(first_voice, role);
        #[cfg(feature = "oscillator-polyblep")]
        oscillator.set_bandlimiting_method(BandlimitingMethod::PolyBlep);
        let mut ctx = crate::create_render_context!();
        oscillator.update_control(&mut ctx);
        oscillator
    }

    /// Stages the requested waveform for the next control update.
    pub fn set_waveform(&mut self, waveform: Waveform) {
        if self.requested.waveform != waveform {
            self.requested.waveform = waveform;
            self.dirty.waveform = true;
        }
    }

    /// Sets the waveform shape/morph amount of every element, clamped to `[0, 1]`.
    pub fn set_shape(&mut self, shape: f32) {
        self.set_shape_lanes(VecF32::splat(shape));
    }

    pub fn set_shape_lanes(&mut self, shape: VecF32<N>) {
        let shape = shape.clamp(VecF32::ZERO, VecF32::splat(1.0));
        if self.requested.shape != shape {
            self.requested.shape = shape;
            self.dirty.shape = true;
        }
    }

    /// Enables or mutes all elements uniformly.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.set_enabled_mask(VecF32::splat(if enabled { 1.0 } else { 0.0 }));
    }

    /// Sets a per-element enable gain mask, clamped to `[0, 1]`.
    pub fn set_enabled_mask(&mut self, mask: VecF32<N>) {
        let mask = mask.clamp(VecF32::ZERO, VecF32::splat(1.0));
        if self.requested.enabled_mask != mask {
            self.requested.enabled_mask = mask;
            self.dirty.gain = true;
        }
    }

    /// Sets the phase of all elements, wrapped into `[0, 1)`.
    pub fn set_phase(&mut self, phase: VecF32<N>) {
        let phase = phase.wrap01();
        let rows = to_rows(phase);
        self.phase = F32Rows::from_fn(|element| phase_to_q32(rows[element]));
        self.triangle_integrator = naive_triangle(phase);
    }

    /// Resets one element to its waveform-appropriate starting phase.
    pub fn start_phase_lane(&mut self, lane: usize) {
        let start_phase = 0.0;
        self.phase[lane] = phase_to_q32(start_phase);
        let tri = naive_triangle_scalar(start_phase);
        self.triangle_integrator = self.triangle_integrator.replace_lane(lane, tri);
    }

    /// Applies oscillator-sync resets at sub-sample positions from the master.
    ///
    /// The slave phase is set to where it would be at the end of the current
    /// sample after resetting at `subsample_offset` and advancing for the
    /// remaining part of the sample.
    pub fn hard_sync_reset(&mut self, reset: LaneMask<N>, subsample_offset: VecF32<N>) {
        let one = VecF32::splat(1.0);
        let remaining = (one - subsample_offset).clamp(VecF32::ZERO, one);
        let synced_phase = self.phase_inc * remaining;

        let synced = to_rows(synced_phase);
        for element in 0..VecF32::<N>::LEN {
            if reset.lane(element) {
                self.phase[element] = phase_to_q32(synced[element]);
            }
        }
        self.triangle_integrator = VecF32::select(
            reset,
            naive_triangle(synced_phase),
            self.triangle_integrator,
        );
    }

    /// Sub-sample position of each element's wrap within the last rendered
    /// sample, in `[0, 1)`, for hard sync; 0 where it did not wrap.
    pub fn wrap_subsample_offset(&self, wrapped: LaneMask<N>) -> VecF32<N> {
        let offset = F32Rows::from_fn(|element| {
            ((1.0 - phase_from_q32(self.last_phase[element])) * self.terms.inverse[element])
                .clamp(0.0, 1.0)
        });
        VecF32::select(wrapped, from_rows(offset), VecF32::ZERO)
    }

    /// Sets the intended (pre-slop) frequency per element and refreshes the
    /// applied on the next explicit control update.
    pub fn set_frequency(&mut self, frequency: VecF32<N>) {
        let frequency = sanitize_frequency(frequency, self.sample_rate);
        if self.requested.frequency_hz != frequency {
            self.requested.frequency_hz = frequency;
            self.dirty.pitch = true;
        }
    }

    /// Returns the current effective (slop-drifted) frequency per element.
    pub fn frequency_hz(&self) -> VecF32<N> {
        self.effective_frequency_hz
    }

    /// Sets the normalized pitch-drift ("slop") amount per element in `[0, 1]`.
    pub fn set_slop_lanes(&mut self, amount: VecF32<N>) {
        let amount = amount.clamp(VecF32::ZERO, VecF32::splat(1.0));
        if self.requested.slop != amount {
            self.requested.slop = amount;
            self.dirty.slop = true;
        }
    }

    /// Triggers oscillator-local note-on behavior for one element.
    ///
    /// This reseeds that element's slop state and optionally resets its phase.
    /// It does not set note pitch, velocity, gate state, or voice-level note state.
    pub fn trigger_lane(&mut self, lane: usize, reset_phase: bool) {
        self.slop.trigger_lane(lane);
        if reset_phase {
            self.start_phase_lane(lane);
        }
        self.refresh_effective_frequency();
    }

    /// Applies requested controls and the drift of the samples rendered since
    /// the last tick. Call once per control tick.
    pub fn update_control(&mut self, ctx: &mut RenderContext<'_>) {
        let drift = self.pending_slop_samples != 0 && self.slop.is_enabled();
        if !self.dirty.any() && !drift {
            self.pending_slop_samples = 0;
            return;
        }
        crate::profiler_begin!(ctx, RenderStage::OscillatorControl);
        if drift {
            self.slop
                .advance_by(self.pending_slop_samples, self.sample_rate);
        }
        self.pending_slop_samples = 0;
        let waveform_changed = self.dirty.waveform
            && (self.applied.waveform != self.requested.waveform
                || self.applied.method != self.requested.method);
        if waveform_changed {
            self.applied.waveform = self.requested.waveform;
            self.applied.method = self.requested.method;
            self.clear_correction_transition();
            if matches!(self.applied.waveform, Waveform::Triangle | Waveform::SawTri) {
                self.triangle_integrator = naive_triangle(self.phase_f32());
            }
        }
        if self.dirty.shape {
            self.applied.shape = self.requested.shape;
            self.applied.shape_offset = shape_mod_offset_lanes(self.requested.shape);
            self.applied.morph_amount = self.applied.shape_offset.abs();
            self.applied.pulse_width = self.requested.shape.clamp(
                VecF32::splat(MIN_PULSE_WIDTH),
                VecF32::splat(MAX_PULSE_WIDTH),
            );
            self.pulse_blep.set_width(self.applied.pulse_width);
            self.prepare_shape();
        }
        if self.dirty.gain {
            self.applied.enabled_mask = self.requested.enabled_mask;
            let was_audible = self.audible;
            self.audible = self.applied.enabled_mask != VecF32::ZERO;
            if self.audible && !was_audible {
                self.triangle_integrator = naive_triangle(self.phase_f32());
            }
        }
        let slop_changed = self.dirty.slop && self.applied.slop != self.requested.slop;
        if slop_changed {
            self.applied.slop = self.requested.slop;
            self.slop.set_amount_lanes(self.applied.slop);
        }
        if self.dirty.pitch || slop_changed || drift {
            self.applied.intended_frequency_hz = self.requested.frequency_hz;
            self.refresh_effective_frequency();
        }
        if waveform_changed
            && self.applied.waveform == Waveform::Pulse
            && self.applied.method == BandlimitingMethod::Blep
        {
            self.pulse_blep.set_phase_inc(self.phase_inc);
        }
        self.dirty = DirtyFlags::default();
        crate::profiler_end!(ctx, RenderStage::OscillatorControl);
    }

    /// Current effective normalized phase increment, including drift.
    pub fn phase_increment(&self) -> VecF32<N> {
        self.phase_inc
    }

    /// Renders one sample from applied controls, including phase-wrap metadata.
    ///
    /// The step's `subsample_offset` is left at zero: a hard-sync master asks
    /// for it with [`Self::wrap_subsample_offset`], so no other oscillator
    /// pays its divide.
    pub fn render_audio(&mut self, ctx: &mut RenderContext<'_>) -> OscillatorStep<N> {
        self.pending_slop_samples = self.pending_slop_samples.wrapping_add(1);
        let phi = self.phase;
        let mut wrapped = [[false; LANES]; N];
        for element in 0..VecF32::<N>::LEN {
            let next = phi[element].wrapping_add(self.terms.increment_q32[element]);
            // The accumulator wraps on its own; a carry is a cycle's end.
            wrapped[element / LANES][element % LANES] = next < phi[element];
            self.phase[element] = next;
        }
        self.last_phase = phi;
        let wrapped = LaneMask::from_fn(|element| wrapped[element / LANES][element % LANES]);

        crate::profiler_begin!(ctx, RenderStage::OscillatorWaveform);
        let output = if !self.audible {
            VecF32::ZERO
        } else if self.applied.method == BandlimitingMethod::Blep
            && self.correction_transition_mask == 0
        {
            self.table_waveform(&phi)
        } else {
            let phi = F32Rows::from_fn(|element| phase_from_q32(phi[element]));
            self.reference_waveform(from_rows(phi), wrapped)
        };
        crate::profiler_end!(ctx, RenderStage::OscillatorWaveform);
        OscillatorStep {
            output: output * self.applied.enabled_mask,
            wrapped,
            subsample_offset: VecF32::ZERO,
        }
    }

    /// The table BLEP waveforms, from prepared per-element terms.
    #[inline(always)]
    fn table_waveform(&mut self, phi: &F32Rows<u32, N>) -> VecF32<N> {
        let terms = &self.terms;
        let edge = |element: usize| {
            (
                terms.window_q32[element],
                terms.left_q32[element],
                terms.index_scale[element],
            )
        };
        let output = match self.applied.waveform {
            Waveform::Saw => F32Rows::from_fn(|element| {
                let phase = phi[element];
                let raw = table_saw_q32(phase, edge(element));
                if self.morph_active {
                    let shifted = phase.wrapping_add(self.morph_shift_q32[element]);
                    let shifted = table_saw_q32(shifted, edge(element));
                    raw + (shifted - raw) * self.morph_amount[element]
                } else {
                    raw
                }
            }),
            Waveform::Pulse => F32Rows::from_fn(|element| {
                table_pulse_q32(phi[element], self.pulse_edge_q32[element], edge(element))
            }),
            Waveform::Triangle => F32Rows::from_fn(|element| {
                let (dt, inverse) = (self.phase_inc_rows[element], terms.inverse[element]);
                let phase = phi[element];
                let raw = polyblamp2_triangle_element(phase_from_q32(phase), dt, inverse);
                if self.morph_active {
                    let shifted = phase.wrapping_add(self.morph_shift_q32[element]);
                    let shifted = polyblamp2_triangle_element(phase_from_q32(shifted), dt, inverse);
                    raw + (shifted - raw) * self.morph_amount[element]
                } else {
                    raw
                }
            }),
            Waveform::SawTri => F32Rows::from_fn(|element| {
                let phase = phi[element];
                let saw = table_saw_q32(phase, edge(element));
                let tri = polyblamp2_triangle_element(
                    phase_from_q32(phase),
                    self.phase_inc_rows[element],
                    terms.inverse[element],
                );
                saw + (tri - saw) * self.shape_rows[element]
            }),
        };
        let output = from_rows(output);
        self.last_output = output;
        output
    }

    /// The phase as `f32` in `[0, 1)`.
    fn phase_f32(&self) -> VecF32<N> {
        from_rows(F32Rows::from_fn(|element| phase_from_q32(self.phase[element])))
    }

    /// The copied general path: polyBLEP, and the crossfade of a BLEP
    /// correction change after a large pitch step.
    fn reference_waveform(&mut self, phi: VecF32<N>, wrapped: LaneMask<N>) -> VecF32<N> {
        let raw = self.sample_waveform(phi);
        let current_output = self.apply_shape_morph(phi, raw);
        let output = if let Some((previous_phase_inc, blend)) = self.correction_transition_step() {
            self.previous_correction_output(phi, previous_phase_inc)
                .map(|previous| previous + (current_output - previous) * blend)
                .unwrap_or(current_output)
        } else {
            current_output
        };
        self.last_output = output;
        self.align_triangle_integrator_after_wrap(wrapped);
        output
    }

    /// Prepares the per-element pulse, morph and blend terms of the shape.
    fn prepare_shape(&mut self) {
        let width = to_rows(self.applied.pulse_width);
        let offset = to_rows(self.applied.shape_offset);
        let amount = to_rows(self.applied.morph_amount);
        self.pulse_width = width;
        self.pulse_edge = F32Rows::from_fn(|element| 1.0 - width[element]);
        self.pulse_edge_q32 = F32Rows::from_fn(|element| phase_to_q32(1.0 - width[element]));
        self.morph_shift = F32Rows::from_fn(|element| offset[element] * 0.5);
        self.morph_shift_q32 = F32Rows::from_fn(|element| offset_to_q32(offset[element] * 0.5));
        self.morph_amount = amount;
        self.morph_active = self.applied.morph_amount != VecF32::ZERO;
        self.shape_rows = to_rows(self.applied.shape);
    }

    /// Evaluates the band-limited base waveform at phase `phi`.
    fn sample_waveform(&mut self, phi: VecF32<N>) -> VecF32<N> {
        match self.applied.waveform {
            Waveform::Saw => blep_saw(phi, self.phase_inc, self.applied.method),
            Waveform::SawTri => {
                let saw = blep_saw(phi, self.phase_inc, self.applied.method);
                let tri = self.triangle(phi);
                saw + (tri - saw) * self.applied.shape
            }
            Waveform::Triangle => self.triangle(phi),
            Waveform::Pulse => {
                blep_pulse_prepared(phi, self.phase_inc, &self.pulse_blep, self.applied.method)
            }
        }
    }

    fn triangle(&mut self, phi: VecF32<N>) -> VecF32<N> {
        if self.applied.method == BandlimitingMethod::PolyBlep {
            let square = blep_pulse(
                phi,
                self.phase_inc,
                VecF32::splat(0.5),
                BandlimitingMethod::PolyBlep,
            );
            self.triangle_integrator = (self.triangle_integrator
                - square * self.phase_inc * VecF32::splat(4.0))
            .clamp(VecF32::splat(-1.2), VecF32::splat(1.2));
            self.triangle_integrator
        } else {
            polyblamp2_triangle(phi, self.phase_inc)
        }
    }

    /// Morphs saw/triangle timbre by crossfading `raw` with a phase-shifted
    /// copy of the same waveform; other waveforms pass through unchanged.
    fn apply_shape_morph(&self, phi: VecF32<N>, raw: VecF32<N>) -> VecF32<N> {
        if !matches!(self.applied.waveform, Waveform::Saw | Waveform::Triangle) {
            return raw;
        }
        let offset = self.applied.shape_offset;
        let amount = self.applied.morph_amount;
        if amount == VecF32::ZERO {
            return raw;
        }
        let shifted_phi = (phi + offset * VecF32::splat(0.5)).wrap01();
        let shifted = self.sample_waveform_at(shifted_phi);
        raw + (shifted - raw) * amount
    }

    fn sample_waveform_at(&self, phi: VecF32<N>) -> VecF32<N> {
        match self.applied.waveform {
            Waveform::Saw => blep_saw(phi, self.phase_inc, self.applied.method),
            Waveform::Triangle => polyblamp2_triangle(phi, self.phase_inc),
            _ => self.last_output,
        }
    }

    fn previous_correction_output(
        &self,
        phi: VecF32<N>,
        phase_inc: VecF32<N>,
    ) -> Option<VecF32<N>> {
        match self.applied.waveform {
            Waveform::Saw => {
                let raw = blep_saw(phi, phase_inc, self.applied.method);
                let offset = self.applied.shape_offset;
                let amount = self.applied.morph_amount;
                if amount == VecF32::ZERO {
                    return Some(raw);
                }
                let shifted_phi = (phi + offset * VecF32::splat(0.5)).wrap01();
                let shifted = blep_saw(shifted_phi, phase_inc, self.applied.method);
                Some(raw + (shifted - raw) * amount)
            }
            Waveform::Pulse => Some(blep_pulse(
                phi,
                phase_inc,
                self.pulse_blep.width(),
                self.applied.method,
            )),
            Waveform::SawTri | Waveform::Triangle => None,
        }
    }

    fn correction_transition_step(&mut self) -> Option<(VecF32<N>, VecF32<N>)> {
        if self.correction_transition_mask == 0 {
            return None;
        }

        let previous_phase_inc = self.correction_from_phase_inc;
        let mut blend = F32Rows::splat(1.0);
        let mut correction_from = to_rows(self.correction_from_phase_inc);
        let current_phase_inc = to_rows(self.phase_inc);
        let denominator = f32::from(CORRECTION_TRANSITION_SAMPLES - 1);

        for element in 0..VecF32::<N>::LEN {
            let remaining = self.correction_transition_remaining[element];
            if remaining == 0 {
                continue;
            }
            blend[element] = f32::from(CORRECTION_TRANSITION_SAMPLES - remaining) / denominator;
            self.correction_transition_remaining[element] -= 1;
            if self.correction_transition_remaining[element] == 0 {
                correction_from[element] = current_phase_inc[element];
                self.correction_transition_mask &= !(1 << element);
            }
        }
        self.correction_from_phase_inc = from_rows(correction_from);

        Some((previous_phase_inc, from_rows(blend)))
    }

    fn begin_correction_transition(&mut self, previous: VecF32<N>, current: VecF32<N>) {
        if !matches!(self.applied.waveform, Waveform::Saw | Waveform::Pulse) {
            if self.correction_transition_mask != 0 {
                self.clear_correction_transition();
            }
            return;
        }

        let previous = to_rows(previous);
        let current = to_rows(current);
        let mut correction_from = to_rows(self.correction_from_phase_inc);
        for element in 0..VecF32::<N>::LEN {
            if correction_step_needs_transition(
                previous[element],
                current[element],
                self.applied.method,
            ) {
                correction_from[element] = previous[element];
                self.correction_transition_remaining[element] = CORRECTION_TRANSITION_SAMPLES;
                self.correction_transition_mask |= 1 << element;
            } else if self.correction_transition_remaining[element] == 0 {
                correction_from[element] = current[element];
            }
        }
        self.correction_from_phase_inc = from_rows(correction_from);
    }

    fn clear_correction_transition(&mut self) {
        self.correction_from_phase_inc = self.phase_inc;
        self.correction_transition_remaining = F32Rows::splat(0);
        self.correction_transition_mask = 0;
    }

    fn align_triangle_integrator_after_wrap(&mut self, wrapped: LaneMask<N>) {
        if !matches!(self.applied.waveform, Waveform::Triangle | Waveform::SawTri)
            || self.applied.method != BandlimitingMethod::PolyBlep
        {
            return;
        }

        self.triangle_integrator = VecF32::select(
            wrapped,
            naive_triangle(self.phase_f32()),
            self.triangle_integrator,
        );
    }

    /// Recomputes the effective frequency, the phase increment and the terms
    /// prepared from it, from the intended frequency and the current slop.
    fn refresh_effective_frequency(&mut self) {
        let previous_phase_inc = self.phase_inc;
        let freq = self.applied.intended_frequency_hz * self.slop.frequency_ratio();
        let freq = clamp_frequency(freq, self.sample_rate);
        self.effective_frequency_hz = freq;
        self.phase_inc = freq * self.inverse_sample_rate;
        self.phase_inc_rows = to_rows(self.phase_inc);
        self.terms = IncrementTerms::new(self.phase_inc);
        self.begin_correction_transition(previous_phase_inc, self.phase_inc);
        if self.applied.waveform == Waveform::Pulse
            && self.applied.method == BandlimitingMethod::Blep
        {
            self.pulse_blep.set_phase_inc(self.phase_inc);
        }
    }
}

fn correction_step_needs_transition(
    previous: f32,
    current: f32,
    method: BandlimitingMethod,
) -> bool {
    if previous <= MIN_PHASE_INC || current <= MIN_PHASE_INC {
        return false;
    }

    let large_step =
        (current - previous).abs() >= previous.max(current) * CORRECTION_STEP_RELATIVE_THRESHOLD;
    large_step
        || (method == BandlimitingMethod::Blep
            && table_points_per_side_lane(previous) != table_points_per_side_lane(current))
}

/// Per-element analog pitch instability ("slop").
///
/// Combines a fixed per-note pitch ratio with a slow random-walk pitch ratio,
/// both scaled by `amount`.
struct OscSlopState<const N: usize> {
    amount: VecF32<N>,
    static_ratio: VecF32<N>,
    drift_ratio: VecF32<N>,
    drift_target_ratio: VecF32<N>,
    drift_ratio_step: VecF32<N>,
    samples_until_target: F32Rows<u32, N>,
    rng: F32Rows<DspRng, N>,
}

impl<const N: usize> OscSlopState<N> {
    /// Creates a cleared slop state with zero amount.
    fn new() -> Self {
        Self::new_seeded(0, 0)
    }

    fn new_seeded(first_voice: usize, role: usize) -> Self {
        Self {
            amount: VecF32::ZERO,
            static_ratio: VecF32::splat(1.0),
            drift_ratio: VecF32::splat(1.0),
            drift_target_ratio: VecF32::splat(1.0),
            drift_ratio_step: VecF32::splat(1.0),
            samples_until_target: F32Rows::splat(0),
            rng: F32Rows::from_fn(|element| DspRng::for_voice(first_voice + element, role)),
        }
    }

    /// Sets the normalized amount per element in `[0, 1]`, clearing elements at zero.
    fn set_amount_lanes(&mut self, amount: VecF32<N>) {
        self.amount = amount.clamp(VecF32::ZERO, VecF32::splat(1.0));
        for index in 0..VecF32::<N>::LEN {
            if self.amount.lane(index) == 0.0 {
                self.clear_lane(index);
            }
        }
    }

    fn is_enabled(&self) -> bool {
        self.amount != VecF32::ZERO
    }

    /// Zeroes one element's accumulated detune and drift state.
    fn clear_lane(&mut self, index: usize) {
        let one = 1.0;
        self.static_ratio = self.static_ratio.replace_lane(index, one);
        self.drift_ratio = self.drift_ratio.replace_lane(index, one);
        self.drift_target_ratio = self.drift_target_ratio.replace_lane(index, one);
        self.drift_ratio_step = self.drift_ratio_step.replace_lane(index, one);
        self.samples_until_target[index] = 0;
    }

    /// Reseeds one element's fixed per-note detune with a fresh random offset.
    fn trigger_lane(&mut self, index: usize) {
        let random = bipolar_random(&mut self.rng[index]);
        let ratio = cents_to_ratio(random * self.depth_cents(index) * 0.5);
        self.static_ratio = self.static_ratio.replace_lane(index, ratio);
    }

    /// Advances the per-element drift random walk by one sample: the
    /// reference [`Self::advance_by`] is tested against.
    #[cfg(test)]
    fn advance(&mut self, sample_rate: f32) {
        let mut drift_ratio = to_rows(self.drift_ratio);
        let mut drift_target_ratio = to_rows(self.drift_target_ratio);
        let mut drift_ratio_step = to_rows(self.drift_ratio_step);
        for element in 0..VecF32::<N>::LEN {
            let depth_cents = self.depth_cents(element);
            if depth_cents <= 0.0 {
                continue;
            }
            let remaining = &mut self.samples_until_target[element];
            let rng = &mut self.rng[element];
            if *remaining == 0 {
                let sample_rate = sample_rate.max(1.0);
                let min_samples = ((0.5 * sample_rate) as u32).max(1);
                let max_samples = ((4.0 * sample_rate) as u32).max(min_samples);
                let samples = rng.u32_inclusive(min_samples, max_samples);
                drift_target_ratio[element] =
                    cents_to_ratio(bipolar_random(rng) * depth_cents * 0.5);
                drift_ratio_step[element] = F32(drift_target_ratio[element] / drift_ratio[element])
                    .powf(F32(1.0 / samples as f32))
                    .as_f32();
                *remaining = samples;
            }

            if *remaining > 0 {
                drift_ratio[element] *= drift_ratio_step[element];
                *remaining = remaining.saturating_sub(1);
                if *remaining == 0 {
                    drift_ratio[element] = drift_target_ratio[element];
                }
            }
        }

        self.drift_ratio = from_rows(drift_ratio);
        self.drift_target_ratio = from_rows(drift_target_ratio);
        self.drift_ratio_step = from_rows(drift_ratio_step);
    }

    /// Advances the drift random walk by `samples` samples, segment by
    /// segment, exactly as that many calls of [`Self::advance`] would.
    fn advance_by(&mut self, samples: u32, sample_rate: f32) {
        let mut drift_ratio = to_rows(self.drift_ratio);
        let mut drift_target_ratio = to_rows(self.drift_target_ratio);
        let mut drift_ratio_step = to_rows(self.drift_ratio_step);
        for element in 0..VecF32::<N>::LEN {
            let depth_cents = self.depth_cents(element);
            if depth_cents <= 0.0 {
                continue;
            }
            let remaining = &mut self.samples_until_target[element];
            let rng = &mut self.rng[element];
            let mut left = samples;
            while left > 0 {
                if *remaining == 0 {
                    let sample_rate = sample_rate.max(1.0);
                    let min_samples = ((0.5 * sample_rate) as u32).max(1);
                    let max_samples = ((4.0 * sample_rate) as u32).max(min_samples);
                    let segment = rng.u32_inclusive(min_samples, max_samples);
                    drift_target_ratio[element] =
                        cents_to_ratio(bipolar_random(rng) * depth_cents * 0.5);
                    drift_ratio_step[element] =
                        F32(drift_target_ratio[element] / drift_ratio[element])
                            .powf(F32(1.0 / segment as f32))
                            .as_f32();
                    *remaining = segment;
                }
                let step = left.min(*remaining);
                *remaining -= step;
                left -= step;
                if *remaining == 0 {
                    drift_ratio[element] = drift_target_ratio[element];
                } else {
                    // One multiply per sample, as the analog oscillator does:
                    // the step is within an ulp or two of 1, so a power would
                    // round differently and change the drift.
                    for _ in 0..step {
                        drift_ratio[element] *= drift_ratio_step[element];
                    }
                }
            }
        }

        self.drift_ratio = from_rows(drift_ratio);
        self.drift_target_ratio = from_rows(drift_target_ratio);
        self.drift_ratio_step = from_rows(drift_ratio_step);
    }

    /// Returns the combined static plus drift pitch ratio per element.
    fn frequency_ratio(&self) -> VecF32<N> {
        self.static_ratio * self.drift_ratio
    }

    /// Returns one element's peak detune depth in cents for its current amount.
    fn depth_cents(&self, index: usize) -> f32 {
        let amount = self.amount.lane(index);
        MAX_SLOP_CENTS * amount * amount
    }
}

/// Clamps each element's frequency to a finite, non-negative value below Nyquist.
fn sanitize_frequency<const N: usize>(freq: VecF32<N>, sample_rate: f32) -> VecF32<N> {
    let max_freq = max_frequency(sample_rate);
    let clamped = freq.clamp(VecF32::ZERO, VecF32::splat(max_freq));
    VecF32::select(freq.is_finite(), clamped, VecF32::ZERO)
}

/// Clamps each element's frequency to `[0, max_frequency]` for the sample rate.
fn clamp_frequency<const N: usize>(freq: VecF32<N>, sample_rate: f32) -> VecF32<N> {
    freq.clamp(VecF32::ZERO, VecF32::splat(max_frequency(sample_rate)))
}

/// Returns the highest allowed frequency (below Nyquist) for `sample_rate`,
/// or `0.0` if the sample rate is invalid.
fn max_frequency(sample_rate: f32) -> f32 {
    if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate * MAX_PHASE_INC
    } else {
        0.0
    }
}

/// Evaluates a band-limited triangle per element, correcting the two
/// slope discontinuities with second-order polyBLAMP residuals.
fn polyblamp2_triangle<const N: usize>(phi: VecF32<N>, dt: VecF32<N>) -> VecF32<N> {
    Vectorised::from_registers(unrolled(|register| {
        polyblamp2_triangle_register(phi.registers()[register], dt.registers()[register])
    }))
}

#[inline(always)]
fn polyblamp2_triangle_register(phi: WideF32, dt: WideF32) -> WideF32 {
    #[cfg(feature = "fast-math")]
    {
        return polyblamp2_triangle_scalar_lanes(phi, dt);
    }
    #[cfg(not(feature = "fast-math"))]
    polyblamp2_triangle_simd(phi, dt)
}

/// Cortex-M7 has a scalar FPU, so skip corner arithmetic independently for
/// every inactive lane instead of evaluating and blending four divisions.
#[cfg(feature = "fast-math")]
fn polyblamp2_triangle_scalar_lanes(phi: WideF32, dt: WideF32) -> WideF32 {
    let phases = phi.to_array();
    let phase_increments = dt.to_array();
    let mut output = [0.0; WideF32::LANES];

    for lane in 0..WideF32::LANES {
        let phase = phases[lane];
        let phase_increment = phase_increments[lane];
        let naive = naive_triangle_scalar(phase);
        if !(phase_increment > 0.0 && phase_increment < MAX_POLYBLAMP2_PHASE_INC) {
            output[lane] = naive;
            continue;
        }

        let midpoint_phase = if phase >= 0.5 {
            phase - 0.5
        } else {
            phase + 0.5
        };
        output[lane] = naive + 8.0 * polyblamp2_corner_lane(phase, phase_increment)
            - 8.0 * polyblamp2_corner_lane(midpoint_phase, phase_increment);
    }

    WideF32::new(output)
}

#[cfg(feature = "fast-math")]
#[inline]
fn polyblamp2_corner_lane(phase_from_corner: f32, dt: f32) -> f32 {
    let distance = if phase_from_corner < dt {
        phase_from_corner
    } else if phase_from_corner > 1.0 - dt {
        1.0 - phase_from_corner
    } else {
        return 0.0;
    };
    let safe_dt = dt.max(MIN_POLYBLAMP2_PHASE_INC);
    let t = 1.0 - distance / safe_dt;
    t * t * t * safe_dt * (1.0 / 3.0)
}

/// SIMD-capable hosts retain branchless evaluation, but share one reciprocal
/// across both corners instead of issuing four vector divisions.
#[cfg(not(feature = "fast-math"))]
fn polyblamp2_triangle_simd(phi: WideF32, dt: WideF32) -> WideF32 {
    let zero = WideF32::ZERO;
    let one = WideF32::splat(1.0);
    let slope_jump = WideF32::splat(8.0);
    let naive = naive_triangle_register(phi);
    let active = dt.simd_gt(zero) & dt.simd_lt(WideF32::splat(MAX_POLYBLAMP2_PHASE_INC));
    let safe_dt = dt.max(WideF32::splat(MIN_POLYBLAMP2_PHASE_INC));
    let inverse_dt = one / safe_dt;

    active.blend(
        naive + slope_jump * polyblamp2_corner_simd(phi, dt, safe_dt, inverse_dt)
            - slope_jump
                * polyblamp2_corner_simd(
                    (phi - WideF32::splat(0.5)).wrap01(),
                    dt,
                    safe_dt,
                    inverse_dt,
                ),
        naive,
    )
}

/// Evaluates an aliased triangle per SIMD lane from phase in `[0, 1)`.
///
/// Peaks at `1.0` when `phi = 0.5` and reaches `0.0` at the cycle boundaries.
/// Used as the base waveform for [`polyblamp2_triangle`] and to seed the
/// triangle integrator after phase changes.
fn naive_triangle<const N: usize>(phi: VecF32<N>) -> VecF32<N> {
    phi.map_registers(naive_triangle_register)
}

#[inline(always)]
fn naive_triangle_register(phi: WideF32) -> WideF32 {
    WideF32::splat(1.0) - (phi - WideF32::splat(0.5)).abs() * WideF32::splat(4.0)
}

/// Scalar [`naive_triangle`] for a single lane.
fn naive_triangle_scalar(phase: f32) -> f32 {
    1.0 - (phase - 0.5).abs() * 4.0
}

#[cfg(not(feature = "fast-math"))]
fn polyblamp2_corner_simd(
    phase_from_corner: WideF32,
    dt: WideF32,
    safe_dt: WideF32,
    inverse_dt: WideF32,
) -> WideF32 {
    let zero = WideF32::ZERO;
    let one = WideF32::splat(1.0);
    let third = WideF32::splat(1.0 / 3.0);
    let right_t = one - phase_from_corner * inverse_dt;
    let right = right_t * right_t * right_t * safe_dt * third;
    let left_t = one - (one - phase_from_corner) * inverse_dt;
    let left = left_t * left_t * left_t * safe_dt * third;

    phase_from_corner
        .simd_lt(dt)
        .blend(right, phase_from_corner.simd_gt(one - dt).blend(left, zero))
}

/// Converts a pitch offset in cents to a multiplicative frequency ratio.
fn cents_to_ratio(cents: f32) -> f32 {
    F32(cents / 1200.0).exp2().as_f32()
}

/// Returns a uniform random value in `[-1, 1)`.
fn bipolar_random(rng: &mut DspRng) -> f32 {
    rng.f32() * 2.0 - 1.0
}

fn shape_mod_offset_lanes<const N: usize>(shape_mod: VecF32<N>) -> VecF32<N> {
    (shape_mod - VecF32::splat(REV2_SHAPE_MOD_CENTER)) / VecF32::splat(REV2_SHAPE_MOD_CENTER)
}

#[derive(Clone, Copy)]
struct RequestedParams<const N: usize> {
    waveform: Waveform,
    method: BandlimitingMethod,
    frequency_hz: VecF32<N>,
    shape: VecF32<N>,
    slop: VecF32<N>,
    enabled_mask: VecF32<N>,
}

impl<const N: usize> Default for RequestedParams<N> {
    fn default() -> Self {
        Self {
            waveform: Waveform::Saw,
            method: BandlimitingMethod::Blep,
            frequency_hz: VecF32::ZERO,
            shape: VecF32::splat(REV2_SHAPE_MOD_CENTER),
            slop: VecF32::ZERO,
            enabled_mask: VecF32::splat(1.0),
        }
    }
}

struct AppliedParams<const N: usize> {
    waveform: Waveform,
    method: BandlimitingMethod,
    intended_frequency_hz: VecF32<N>,
    shape: VecF32<N>,
    shape_offset: VecF32<N>,
    morph_amount: VecF32<N>,
    pulse_width: VecF32<N>,
    slop: VecF32<N>,
    enabled_mask: VecF32<N>,
}

impl<const N: usize> AppliedParams<N> {
    fn new(params: RequestedParams<N>) -> Self {
        let shape_offset = shape_mod_offset_lanes(params.shape);
        Self {
            waveform: params.waveform,
            method: params.method,
            intended_frequency_hz: params.frequency_hz,
            shape: params.shape,
            shape_offset,
            morph_amount: shape_offset.abs(),
            pulse_width: params.shape.clamp(
                VecF32::splat(MIN_PULSE_WIDTH),
                VecF32::splat(MAX_PULSE_WIDTH),
            ),
            slop: params.slop,
            enabled_mask: params.enabled_mask,
        }
    }
}

#[derive(Default)]
struct DirtyFlags {
    waveform: bool,
    pitch: bool,
    shape: bool,
    slop: bool,
    gain: bool,
}

impl DirtyFlags {
    fn any(&self) -> bool {
        self.waveform || self.pitch || self.shape || self.slop || self.gain
    }
}

/// One-octave-down square sub oscillator per element of a vector of `N`
/// registers. Its increment, half of oscillator 1's, is set on the control
/// tick with [`Self::set_phase_increment`].
pub struct FastSubOscillator<const N: usize> {
    phase: F32Rows<u32, N>,
    phase_inc: F32Rows<f32, N>,
    terms: IncrementTerms<N>,
}

impl<const N: usize> Default for FastSubOscillator<N> {
    fn default() -> Self {
        Self {
            phase: F32Rows::splat(0),
            phase_inc: F32Rows::splat(0.0),
            terms: IncrementTerms::new(VecF32::ZERO),
        }
    }
}

impl<const N: usize> FastSubOscillator<N> {
    pub fn reset(&mut self) {
        self.phase = F32Rows::splat(0);
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.phase[lane] = 0;
    }

    /// Follows oscillator 1's phase increment, one octave down.
    pub fn set_phase_increment(&mut self, osc1_phase_increment: VecF32<N>) {
        let increment = osc1_phase_increment * 0.5;
        let rows = to_rows(increment);
        if rows != self.phase_inc {
            self.phase_inc = rows;
            self.terms = IncrementTerms::new(increment);
        }
    }

    pub fn render_audio(&mut self) -> VecF32<N> {
        let output = F32Rows::from_fn(|element| {
            let phase = self.phase[element];
            self.phase[element] = phase.wrapping_add(self.terms.increment_q32[element]);
            let edge = (
                self.terms.window_q32[element],
                self.terms.left_q32[element],
                self.terms.index_scale[element],
            );
            -table_pulse_q32(phase, 1 << 31, edge)
        });
        from_rows(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern crate std;

    #[test]
    fn drift_advanced_by_ticks_is_drift_advanced_per_sample() {
        for samples_per_tick in [1, 2, 3, 8, 16] {
            let mut per_sample = OscSlopState::<1>::new_seeded(3, 1);
            let mut per_tick = OscSlopState::<1>::new_seeded(3, 1);
            per_sample.set_amount_lanes(VecF32::splat(1.0));
            per_tick.set_amount_lanes(VecF32::splat(1.0));
            for tick in 0..30_000 {
                for _ in 0..samples_per_tick {
                    per_sample.advance(24_000.0);
                }
                per_tick.advance_by(samples_per_tick, 24_000.0);
                for element in 0..VecF32::<1>::LEN {
                    let expected = per_sample.drift_ratio.lane(element);
                    let actual = per_tick.drift_ratio.lane(element);
                    assert_eq!(
                        expected.to_bits(),
                        actual.to_bits(),
                        "{samples_per_tick} samples per tick, tick {tick}, element {element}"
                    );
                    assert_eq!(
                        per_sample.samples_until_target[element],
                        per_tick.samples_until_target[element]
                    );
                }
            }
        }
    }
}
