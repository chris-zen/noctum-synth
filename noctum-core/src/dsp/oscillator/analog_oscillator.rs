use noctum_placement::{audio_rate, control_rate};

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

/// Rev2 Shape Mod center: NRPN raw `50` maps to this float (square / neutral morph).
pub const REV2_SHAPE_MOD_CENTER: f32 = 0.5;
pub(crate) const MIN_PHASE_INC: f32 = 0.0;
pub(crate) const MAX_PHASE_INC: f32 = 0.499;
pub(crate) const MIN_PULSE_WIDTH: f32 = 0.01;
pub(crate) const MAX_PULSE_WIDTH: f32 = 0.99;
const MAX_SLOP_CENTS: f32 = 14.0;
const MAX_POLYBLAMP2_PHASE_INC: f32 = 0.25;
const MIN_POLYBLAMP2_PHASE_INC: f32 = 1.0e-12;
/// Correction-only crossfade length; requested pitch and phase change immediately.
const CORRECTION_TRANSITION_SAMPLES: u8 = 24;
/// Smaller within-tier changes track directly; table-support tier changes always crossfade.
const CORRECTION_STEP_RELATIVE_THRESHOLD: f32 = 0.01;

/// Selectable oscillator waveform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waveform {
    Saw,
    SawTri,
    Triangle,
    Pulse,
}

impl Waveform {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::SawTri,
            2 => Self::Triangle,
            3 => Self::Pulse,
            _ => Self::Saw,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Saw => 0,
            Self::SawTri => 1,
            Self::Triangle => 2,
            Self::Pulse => 3,
        }
    }
}

const LANES: usize = WideF32::LANES;

/// `N` registers of per-element values.
type VecF32<const N: usize> = Vectorised<WideF32, N>;

/// Per-element comparison mask for conditional updates (`select` true branch).
pub type LaneMask<const N: usize> = VMask<WideF32, N>;

fn to_rows<const N: usize>(values: VecF32<N>) -> F32Rows<f32, N> {
    F32Rows::from_rows(unrolled(|register| values.registers()[register].to_array()))
}

fn from_rows<const N: usize>(rows: F32Rows<f32, N>) -> VecF32<N> {
    Vectorised::from_registers(rows.into_rows().map(WideF32::new))
}

/// Output of a single oscillator sample step, including phase-wrap metadata
/// used by oscillator sync.
#[derive(Debug, Clone, Copy)]
pub struct OscillatorStep<const N: usize> {
    /// Band-limited waveform output per element.
    pub output: VecF32<N>,
    /// Elements that wrapped past the end of their cycle this step.
    pub wrapped: LaneMask<N>,
    /// Sub-sample position of the wrap within the step, in `[0, 1)`.
    pub subsample_offset: VecF32<N>,
}

/// A virtual-analog oscillator using BLEP/PolyBLEP waveform generation, one
/// independent voice per element of a vector of `N` registers.
///
/// Elements share the same waveform/shape settings. Pitch drift ("slop") is
/// intrinsic and applied internally on top of the intended frequency.
///
/// Parameter setters stage requests. `update_control` prepares them; `render_audio`
/// reads only applied controls. Phase/reset/sync methods are immediate events.
pub struct AnalogOscillator<const N: usize> {
    requested: RequestedParams<N>,
    applied: AppliedParams<N>,
    dirty: DirtyFlags,
    sample_rate: f32,
    /// `1.0 / sample_rate`, kept so the per-sample refresh does not divide.
    inverse_sample_rate: f32,
    phase: VecF32<N>,
    phase_inc: VecF32<N>,
    correction_from_phase_inc: VecF32<N>,
    correction_transition_remaining: F32Rows<u8, N>,
    /// One bit per element, set while its `correction_transition_remaining` is non-zero.
    correction_transition_mask: u32,
    pulse_blep: PulseBlepState<N>,
    effective_frequency_hz: VecF32<N>,
    last_output: VecF32<N>,
    triangle_integrator: VecF32<N>,
    slop: OscSlopState<N>,
}

impl<const N: usize> Default for AnalogOscillator<N> {
    fn default() -> Self {
        const {
            assert!(
                N * LANES <= u32::BITS as usize,
                "the correction mask holds one bit per element"
            )
        };
        let requested = RequestedParams::default();
        Self {
            applied: AppliedParams::new(requested),
            requested,
            dirty: DirtyFlags::default(),
            sample_rate: DEFAULT_SAMPLE_RATE,
            inverse_sample_rate: 1.0 / DEFAULT_SAMPLE_RATE,
            phase: VecF32::ZERO,
            phase_inc: VecF32::ZERO,
            correction_from_phase_inc: VecF32::ZERO,
            correction_transition_remaining: F32Rows::splat(0),
            correction_transition_mask: 0,
            pulse_blep: PulseBlepState::new(VecF32::splat(0.5)),
            effective_frequency_hz: VecF32::ZERO,
            last_output: VecF32::ZERO,
            triangle_integrator: VecF32::splat(-1.0),
            slop: OscSlopState::new(),
        }
    }
}

impl<const N: usize> AnalogOscillator<N> {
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
        self.phase = phase.wrap01();
        self.triangle_integrator = naive_triangle(self.phase);
    }

    /// Resets one element to its waveform-appropriate starting phase.
    pub fn start_phase_lane(&mut self, lane: usize) {
        let start_phase = 0.0;
        self.phase = self.phase.replace_lane(lane, start_phase);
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

        self.phase = VecF32::select(reset, synced_phase, self.phase);
        self.triangle_integrator = VecF32::select(
            reset,
            naive_triangle(synced_phase),
            self.triangle_integrator,
        );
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

    /// Applies requested controls without advancing phase, drift, or RNG.
    #[control_rate]
    pub fn update_control(&mut self, ctx: &mut RenderContext<'_>) {
        if !self.dirty.any() {
            return;
        }
        crate::profiler_begin!(ctx, RenderStage::OscillatorControl);
        let waveform_changed = self.dirty.waveform
            && (self.applied.waveform != self.requested.waveform
                || self.applied.method != self.requested.method);
        if waveform_changed {
            self.applied.waveform = self.requested.waveform;
            self.applied.method = self.requested.method;
            self.clear_correction_transition();
            if matches!(self.applied.waveform, Waveform::Triangle | Waveform::SawTri) {
                self.triangle_integrator = naive_triangle(self.phase);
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
        }
        if self.dirty.gain {
            self.applied.enabled_mask = self.requested.enabled_mask;
        }
        let slop_changed = self.dirty.slop && self.applied.slop != self.requested.slop;
        if slop_changed {
            self.applied.slop = self.requested.slop;
            self.slop.set_amount_lanes(self.applied.slop);
        }
        if self.dirty.pitch || slop_changed {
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

    /// Where each element is in its cycle, from 0 to 1, at the next sample.
    pub fn phase(&self) -> VecF32<N> {
        self.phase
    }

    /// Current effective normalized phase increment, including drift.
    pub fn phase_increment(&self) -> VecF32<N> {
        self.phase_inc
    }

    /// Renders one sample from applied controls, including phase-wrap metadata.
    #[audio_rate]
    pub fn render_audio(&mut self, ctx: &mut RenderContext<'_>) -> OscillatorStep<N> {
        if self.slop.is_enabled() {
            self.slop.advance(self.sample_rate);
            self.refresh_effective_frequency();
        }

        let phi = self.phase;
        let next_phase = self.phase + self.phase_inc;
        let wrapped = phase_wrapped_mask(phi, self.phase_inc, next_phase);
        // Zero unless an element wrapped, which is once a cycle: skip the divide.
        let subsample_offset = if wrapped.any() {
            wrap_subsample_offset(phi, self.phase_inc, wrapped)
        } else {
            VecF32::ZERO
        };
        self.phase = next_phase.wrap01();

        if self.silent_without_state() {
            // The output is multiplied by zero; nothing the waveform would
            // update is read later, so skip it.
            return OscillatorStep {
                output: VecF32::ZERO,
                wrapped,
                subsample_offset,
            };
        }

        crate::profiler_begin!(ctx, RenderStage::OscillatorWaveform);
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
        crate::profiler_end!(ctx, RenderStage::OscillatorWaveform);
        OscillatorStep {
            output: output * self.applied.enabled_mask,
            wrapped,
            subsample_offset,
        }
    }

    /// Whether the oscillator is switched off and its waveform keeps no state
    /// this sample: no correction transition counting down and no polyBLEP
    /// triangle integrator. (`last_output` is only read for waveforms that
    /// never reach it.)
    #[inline(always)]
    fn silent_without_state(&self) -> bool {
        self.applied.enabled_mask == VecF32::ZERO
            && self.correction_transition_mask == 0
            && !(self.applied.method == BandlimitingMethod::PolyBlep
                && matches!(self.applied.waveform, Waveform::Triangle | Waveform::SawTri))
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

    #[audio_rate]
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
            naive_triangle(self.phase),
            self.triangle_integrator,
        );
    }

    /// Recomputes the effective frequency and phase increment from the
    /// intended frequency plus current slop offset.
    #[audio_rate]
    fn refresh_effective_frequency(&mut self) {
        let previous_phase_inc = self.phase_inc;
        let freq = self.applied.intended_frequency_hz * self.slop.frequency_ratio();
        let freq = clamp_frequency(freq, self.sample_rate);
        self.effective_frequency_hz = freq;
        self.phase_inc = freq * self.inverse_sample_rate;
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

    /// Advances the per-element drift random walk by one sample.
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
pub fn sanitize_frequency<const N: usize>(freq: VecF32<N>, sample_rate: f32) -> VecF32<N> {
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

/// Returns a mask of the elements whose phase crosses the `1.0` boundary.
pub fn phase_wrapped_mask<const N: usize>(
    phi: VecF32<N>,
    phase_inc: VecF32<N>,
    next_phase: VecF32<N>,
) -> LaneMask<N> {
    let zero = VecF32::ZERO;
    let one = VecF32::splat(1.0);
    phase_inc.gt(zero) & next_phase.ge(one) & phi.lt(one)
}

/// Computes the sub-sample position of each element's wrap within the step, in
/// `[0, 1)`, for hard-sync alignment.
pub fn wrap_subsample_offset<const N: usize>(
    phi: VecF32<N>,
    phase_inc: VecF32<N>,
    wrapped: LaneMask<N>,
) -> VecF32<N> {
    let zero = VecF32::ZERO;
    let one = VecF32::splat(1.0);
    let offset = ((one - phi) / phase_inc).clamp(zero, one);
    VecF32::select(wrapped, offset, zero)
}

/// Evaluates a band-limited triangle per element, correcting the two
/// slope discontinuities with second-order polyBLAMP residuals.
pub fn polyblamp2_triangle<const N: usize>(phi: VecF32<N>, dt: VecF32<N>) -> VecF32<N> {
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
#[audio_rate]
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

/// Maps Shape Mod to a safe pulse duty. `0.5` is square and the endpoints
/// remain clear of degenerate zero/full-duty pulses in every oscillator backend.
pub fn pulse_width_from_shape(shape_mod: f32) -> f32 {
    shape_mod.clamp(MIN_PULSE_WIDTH, MAX_PULSE_WIDTH)
}

/// Signed morph depth around [`REV2_SHAPE_MOD_CENTER`] (`-1` at `0.0`, `+0.98` at `0.99`).
pub fn shape_mod_offset(shape_mod: f32) -> f32 {
    (shape_mod - REV2_SHAPE_MOD_CENTER) / REV2_SHAPE_MOD_CENTER
}

pub(crate) fn shape_mod_offset_lanes<const N: usize>(shape_mod: VecF32<N>) -> VecF32<N> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::testing::at_every_size;

    extern crate std;
    use std::{format, vec, vec::Vec};

    type V1 = Vectorised<WideF32, 1>;

    fn splat(value: f32) -> V1 {
        V1::splat(value)
    }

    fn lane0(values: V1) -> f32 {
        values.lane(0)
    }

    fn mask_lane(lane: usize) -> LaneMask<1> {
        LaneMask::from_fn(|i| i == lane)
    }

    fn mask_lane_active(mask: LaneMask<1>, lane: usize) -> bool {
        mask.lane(lane)
    }

    fn next_output(osc: &mut AnalogOscillator<1>) -> V1 {
        let mut ctx = crate::create_render_context!();
        {
            osc.update_control(&mut ctx);
            osc.render_audio(&mut ctx).output
        }
    }

    #[test]
    fn requested_controls_wait_for_an_explicit_update() {
        let mut oscillator = AnalogOscillator::<1>::new(48_000.0);
        let mut reference = AnalogOscillator::<1>::new(48_000.0);
        let mut ctx = crate::create_render_context!();
        for source in [&mut oscillator, &mut reference] {
            source.set_frequency(splat(440.0));
            source.update_control(&mut ctx);
        }
        oscillator.set_frequency(splat(880.0));
        oscillator.set_waveform(Waveform::Pulse);
        oscillator.set_enabled(false);
        for _ in 0..64 {
            assert_eq!(
                oscillator.render_audio(&mut ctx).output,
                reference.render_audio(&mut ctx).output
            );
        }
        assert_eq!(oscillator.frequency_hz(), splat(440.0));
        let phase = oscillator.phase;
        oscillator.update_control(&mut ctx);
        assert_eq!(oscillator.phase, phase);
        assert_eq!(oscillator.frequency_hz(), splat(880.0));
        assert_eq!(oscillator.render_audio(&mut ctx).output, V1::ZERO);
        assert_ne!(oscillator.phase, phase);
    }

    #[test]
    fn shape_preparation_does_not_reset_triangle_or_pitch_history() {
        let mut source = AnalogOscillator::<1>::new(48_000.0);
        let mut ctx = crate::create_render_context!();
        source.set_bandlimiting_method(BandlimitingMethod::PolyBlep);
        source.set_waveform(Waveform::Triangle);
        source.set_frequency(splat(440.0));
        source.update_control(&mut ctx);
        for _ in 0..17 {
            source.render_audio(&mut ctx);
        }
        let phase = source.phase;
        let integrator = source.triangle_integrator;
        let increment = source.phase_increment();
        source.set_shape(0.7);
        source.update_control(&mut ctx);
        assert_eq!(source.phase, phase);
        assert_eq!(source.triangle_integrator, integrator);
        assert_eq!(source.phase_increment(), increment);
        source.set_waveform(Waveform::Pulse);
        source.set_waveform(Waveform::Triangle);
        source.update_control(&mut ctx);
        assert_eq!(source.triangle_integrator, integrator);
    }

    #[test]
    fn unchanged_control_ticks_neither_advance_nor_reseed_drift() {
        let mut frequent = AnalogOscillator::<1>::new_engine_seeded(48_000.0, 71, 0);
        let mut held = AnalogOscillator::<1>::new_engine_seeded(48_000.0, 71, 0);
        let mut ctx = crate::create_render_context!();
        for source in [&mut frequent, &mut held] {
            source.set_frequency(splat(220.0));
            source.set_slop_lanes(splat(1.0));
            source.update_control(&mut ctx);
            source.trigger_lane(0, true);
        }
        for _ in 0..2_048 {
            frequent.set_frequency(splat(220.0));
            frequent.set_slop_lanes(splat(1.0));
            frequent.update_control(&mut ctx);
            assert_eq!(
                frequent.render_audio(&mut ctx).output,
                held.render_audio(&mut ctx).output
            );
        }
    }

    #[test]
    fn optimized_polyblamp_matches_branchless_reference() {
        let phase_increments = [
            0.0,
            1.0e-15,
            110.0 / 48_000.0,
            440.0 / 48_000.0,
            880.0 / 48_000.0,
            3_520.0 / 48_000.0,
            0.249,
            0.25,
        ];
        let phase_offsets = [0.0, 0.127, 0.499, 0.773];
        let mut maximum_error = 0.0f32;

        for dt_value in phase_increments {
            let dt = splat(dt_value);
            for sample in 0..4_096 {
                let base = sample as f32 / 4_096.0;
                for offset in phase_offsets {
                    let phi = splat((base + offset).fract());
                    let optimized = lane0(polyblamp2_triangle(phi, dt));
                    let reference = lane0(polyblamp2_triangle_reference(phi, dt));
                    maximum_error = maximum_error.max((optimized - reference).abs());
                }
            }
        }

        assert!(
            maximum_error <= 2.0e-6,
            "optimized PolyBLAMP diverged from reference by {maximum_error}"
        );
    }

    fn sample_at(
        method: BandlimitingMethod,
        waveform: Waveform,
        frequency: f32,
        phase: f32,
    ) -> f32 {
        let mut oscillator = AnalogOscillator::<1>::new(48_000.0);
        oscillator.set_bandlimiting_method(method);
        oscillator.set_waveform(waveform);
        oscillator.set_shape(0.383_838_4);
        oscillator.set_frequency(V1::splat(frequency));
        oscillator.set_phase(V1::splat(phase));
        next_output(&mut oscillator).lane(0)
    }

    #[test]
    fn abrupt_frequency_step_crossfades_blep_correction_without_slewing_phase() {
        const OLD_FREQUENCY: f32 = 7_649.9;
        const NEW_FREQUENCY: f32 = 5_697.1;

        for method in [BandlimitingMethod::Blep, BandlimitingMethod::PolyBlep] {
            for waveform in [Waveform::Saw, Waveform::Pulse] {
                let (phase, unsmoothed_jump) = (0..4_096)
                    .map(|index| index as f32 / 4_096.0)
                    .map(|phase| {
                        let old = sample_at(method, waveform, OLD_FREQUENCY, phase);
                        let new = sample_at(method, waveform, NEW_FREQUENCY, phase);
                        (phase, (new - old).abs())
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap();
                assert!(
                    unsmoothed_jump > 0.05,
                    "test step should expose a {method:?} {waveform:?} correction jump, got {unsmoothed_jump}"
                );

                let expected_old = sample_at(method, waveform, OLD_FREQUENCY, phase);
                let mut transitioned = AnalogOscillator::<1>::new(48_000.0);
                transitioned.set_bandlimiting_method(method);
                transitioned.set_waveform(waveform);
                transitioned.set_shape(0.383_838_4);
                transitioned.set_frequency(V1::splat(OLD_FREQUENCY));
                transitioned.set_phase(V1::splat(phase));
                let mut ctx = crate::create_render_context!();
                transitioned.update_control(&mut ctx);
                transitioned.set_frequency(V1::splat(NEW_FREQUENCY));

                let first = next_output(&mut transitioned).lane(0);
                assert!(
                    (first - expected_old).abs() <= 2.0e-6,
                    "first {method:?} {waveform:?} transition sample changed correction: expected {expected_old}, got {first}"
                );
                let expected_phase = V1::splat(phase + NEW_FREQUENCY / 48_000.0).wrap01().lane(0);
                assert!(
                    (transitioned.phase.lane(0) - expected_phase).abs() <= f32::EPSILON,
                    "pitch phase should advance immediately at the new frequency"
                );
                assert_eq!(
                    transitioned.correction_transition_remaining,
                    F32Rows::splat(CORRECTION_TRANSITION_SAMPLES - 1)
                );

                for _ in 1..CORRECTION_TRANSITION_SAMPLES {
                    next_output(&mut transitioned);
                }
                assert_eq!(
                    transitioned.correction_transition_remaining,
                    F32Rows::splat(0)
                );
            }
        }
    }

    #[test]
    fn table_blep_support_boundary_always_transitions() {
        let mut oscillator = AnalogOscillator::<1>::new(48_000.0);
        oscillator.set_waveform(Waveform::Pulse);
        let mut ctx = crate::create_render_context!();
        oscillator.set_frequency(V1::splat(0.124_9 * 48_000.0));
        oscillator.update_control(&mut ctx);
        oscillator.set_frequency(V1::splat(0.125_1 * 48_000.0));
        oscillator.update_control(&mut ctx);

        assert_eq!(
            oscillator.correction_transition_remaining,
            F32Rows::splat(CORRECTION_TRANSITION_SAMPLES)
        );
    }

    #[test]
    fn small_frequency_update_within_one_blep_tier_stays_on_fast_path() {
        let mut oscillator = AnalogOscillator::<1>::new(48_000.0);
        oscillator.set_waveform(Waveform::Pulse);
        let mut ctx = crate::create_render_context!();
        oscillator.set_frequency(V1::splat(0.10 * 48_000.0));
        oscillator.update_control(&mut ctx);
        oscillator.set_frequency(V1::splat(0.100_5 * 48_000.0));
        oscillator.update_control(&mut ctx);

        assert_eq!(
            oscillator.correction_transition_remaining,
            F32Rows::splat(0)
        );
    }

    #[cfg(feature = "profiling")]
    use crate::profiling::RenderProfiler;

    #[cfg(feature = "profiling")]
    struct BoundaryCounter {
        waveform_begins: u32,
        waveform_ends: u32,
    }

    #[cfg(feature = "profiling")]
    impl RenderProfiler for BoundaryCounter {
        fn begin(&mut self, stage: RenderStage) {
            self.waveform_begins += u32::from(stage == RenderStage::OscillatorWaveform);
        }

        fn end(&mut self, stage: RenderStage) {
            self.waveform_ends += u32::from(stage == RenderStage::OscillatorWaveform);
        }
    }

    #[cfg(feature = "profiling")]
    #[test]
    fn profiled_triangle_is_bit_exact_and_balances_waveform_boundaries() {
        let mut normal = AnalogOscillator::<1>::new(48_000.0);
        let mut profiled = AnalogOscillator::<1>::new(48_000.0);
        for oscillator in [&mut normal, &mut profiled] {
            oscillator.set_waveform(Waveform::Triangle);
            oscillator.set_frequency(splat(440.0));
            oscillator.set_shape(0.35);
        }
        let mut profiler = BoundaryCounter {
            waveform_begins: 0,
            waveform_ends: 0,
        };

        for _ in 0..1_024 {
            let mut ctx = RenderContext::new(&mut profiler);
            assert_eq!(
                next_output(&mut normal).to_array(),
                {
                    profiled.update_control(&mut ctx);
                    profiled.render_audio(&mut ctx)
                }
                .output
                .to_array()
            );
        }
        assert_eq!(profiler.waveform_begins, 1_024);
        assert_eq!(profiler.waveform_ends, 1_024);
    }

    #[cfg(feature = "profiling")]
    #[test]
    fn profiled_pulse_is_bit_exact_and_balances_waveform_boundaries() {
        let mut normal = AnalogOscillator::<1>::new(48_000.0);
        let mut profiled = AnalogOscillator::<1>::new(48_000.0);
        for oscillator in [&mut normal, &mut profiled] {
            oscillator.set_waveform(Waveform::Pulse);
            oscillator.set_frequency(splat(440.0));
            oscillator.set_shape(0.5);
        }
        let mut profiler = BoundaryCounter {
            waveform_begins: 0,
            waveform_ends: 0,
        };

        for _ in 0..1_024 {
            let mut ctx = RenderContext::new(&mut profiler);
            assert_eq!(
                next_output(&mut normal).to_array(),
                {
                    profiled.update_control(&mut ctx);
                    profiled.render_audio(&mut ctx)
                }
                .output
                .to_array()
            );
        }
        assert_eq!(profiler.waveform_begins, 1_024);
        assert_eq!(profiler.waveform_ends, 1_024);
    }

    #[test]
    fn next_reports_phase_wraps_per_lane() {
        for (frequency, phase, expect_wrap, expect_offset) in [
            (40.0, 0.7, true, 0.75),
            (10.0, 0.95, true, 0.5),
            (0.0, 0.99, false, 0.0),
            (25.0, 0.2, false, 0.0),
        ] {
            let mut osc = AnalogOscillator::<1>::new(100.0);
            osc.set_waveform(Waveform::Saw);
            osc.set_frequency(splat(frequency));
            osc.set_phase(splat(phase));

            let mut ctx = crate::create_render_context!();
            let step = {
                osc.update_control(&mut ctx);
                osc.render_audio(&mut ctx)
            };

            assert_eq!(mask_lane_active(step.wrapped, 0), expect_wrap);
            if expect_offset > 0.0 {
                assert!((lane0(step.subsample_offset) - expect_offset).abs() < 0.001);
            }
        }
    }

    #[test]
    fn sync_reset_lanes_at_preserves_subsample_offset() {
        for (reset_offset, expected_phase) in [(0.25, 0.075), (0.75, 0.025)] {
            let mut osc = AnalogOscillator::<1>::new(100.0);
            osc.set_waveform(Waveform::Saw);
            osc.set_frequency(splat(10.0));
            osc.set_phase(splat(0.4));
            next_output(&mut osc);

            osc.hard_sync_reset(mask_lane(0), splat(reset_offset));
            let phase = lane0(osc.phase);

            assert!(
                (phase - expected_phase).abs() < 0.001,
                "lane reset at {reset_offset} should end at phase {expected_phase}, got {phase}"
            );
        }
    }

    #[test]
    fn sync_reset_lanes_at_resets_only_selected_lanes() {
        let mut osc = AnalogOscillator::<1>::new(100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(splat(1.0));
        let mut phase = splat(0.25);
        if WideF32::LANES > 1 {
            phase = phase.replace_lane(1, 0.75);
        }
        osc.set_phase(phase);

        osc.hard_sync_reset(mask_lane(0), splat(1.0));
        let out = next_output(&mut osc).into_array::<{ WideF32::LANES }>();

        assert!(
            out[0].abs() < 0.1,
            "reset lane should render from cycle start, got {}",
            out[0]
        );
        if WideF32::LANES > 1 {
            let second_lane = usize::from(WideF32::LANES > 1);
            assert!(
                (out[second_lane] - out[0]).abs() > 0.1,
                "non-reset lane should keep its previous phase"
            );
        }
    }

    #[test]
    fn saw_phase_zero_is_corrected() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(440.0));
        let out = next_output(&mut osc);
        let arr = out.into_array::<{ WideF32::LANES }>();
        assert!(
            arr[0].abs() < 0.1,
            "saw at phi=0 should be corrected to ~0, got {}",
            arr[0]
        );
    }

    #[test]
    fn saw_mid_cycle_near_zero() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(1.0));
        for _ in 0..22050 {
            next_output(&mut osc);
        }
        let out = next_output(&mut osc);
        let arr = out.into_array::<{ WideF32::LANES }>();
        assert!(
            (arr[0] - 0.0).abs() < 0.02,
            "mid-cycle saw should be near 0, got {}",
            arr[0]
        );
    }

    #[test]
    fn triangle_peak() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(V1::splat(1.0));
        for _ in 0..22050 {
            next_output(&mut osc);
        }
        let out = next_output(&mut osc);
        let arr = out.into_array::<{ WideF32::LANES }>();
        assert!(
            arr[0] > 0.95,
            "triangle should peak near 1.0 at φ=0.5, got {}",
            arr[0]
        );
    }

    #[test]
    fn triangle_zero_crossing() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(V1::splat(1.0));
        for _ in 0..11025 {
            next_output(&mut osc);
        }
        let out = next_output(&mut osc);
        let arr = out.into_array::<{ WideF32::LANES }>();
        assert!(
            arr[0].abs() < 0.02,
            "triangle should cross 0 at φ=0.25, got {}",
            arr[0]
        );
    }

    #[test]
    fn polyblamp_triangle_smooths_corners_below_overlap_limit() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(V1::splat(4410.0));

        osc.set_phase(V1::ZERO);
        let valley = next_output(&mut osc).lane(0);
        assert!(
            valley > -0.95,
            "PolyBLAMP should raise the sharp triangle valley, got {valley}"
        );

        osc.set_phase(V1::splat(0.5));
        let peak = next_output(&mut osc).lane(0);
        assert!(
            peak < 0.95,
            "PolyBLAMP should lower the sharp triangle peak, got {peak}"
        );
    }

    #[test]
    fn polyblamp_triangle_zero_frequency_lanes_stay_finite() {
        for (frequency, phase, expected) in [
            (0.0, 0.0, Some(-1.0)),
            (0.0, 0.5, Some(1.0)),
            (4410.0, 0.0, None),
            (4410.0, 0.5, None),
        ] {
            let mut osc = AnalogOscillator::<1>::new(44100.0);
            osc.set_waveform(Waveform::Triangle);
            osc.set_frequency(splat(frequency));
            osc.set_phase(splat(phase));

            let out = lane0(next_output(&mut osc));
            assert!(out.is_finite(), "triangle produced non-finite sample");
            if let Some(expected) = expected {
                assert!(
                    (out - expected).abs() < 1e-6,
                    "frequency={frequency} phase={phase} expected {expected}, got {out}"
                );
            }
        }
    }

    #[test]
    fn polyblamp_triangle_disables_correction_above_overlap_limit() {
        let mut osc = AnalogOscillator::<1>::new(100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(V1::splat(30.0));

        osc.set_phase(V1::ZERO);
        let valley = next_output(&mut osc).lane(0);
        assert!(
            (valley + 1.0).abs() < 1e-6,
            "above the overlap limit the valley should stay naive, got {valley}"
        );

        osc.set_phase(V1::splat(0.5));
        let peak = next_output(&mut osc).lane(0);
        assert!(
            (peak - 1.0).abs() < 1e-6,
            "above the overlap limit the peak should stay naive, got {peak}"
        );
    }

    #[test]
    fn bandlimiting_method_selects_triangle_bandlimiting_path() {
        let mut polyblep = AnalogOscillator::<1>::new(44100.0);
        polyblep.set_waveform(Waveform::Triangle);
        polyblep.set_bandlimiting_method(BandlimitingMethod::PolyBlep);
        polyblep.set_frequency(V1::splat(4410.0));
        polyblep.set_phase(V1::ZERO);

        let mut polyblamp = AnalogOscillator::<1>::new(44100.0);
        polyblamp.set_waveform(Waveform::Triangle);
        polyblamp.set_bandlimiting_method(BandlimitingMethod::Blep);
        polyblamp.set_frequency(V1::splat(4410.0));
        polyblamp.set_phase(V1::ZERO);

        let polyblep_sample = next_output(&mut polyblep).lane(0);
        let polyblamp_sample = next_output(&mut polyblamp).lane(0);

        assert!(
            (polyblep_sample - polyblamp_sample).abs() > 0.001,
            "BandlimitingMethod should select distinct triangle paths, got {polyblep_sample} and {polyblamp_sample}"
        );
    }

    #[test]
    fn polyblep_integrated_triangle_stays_finite_and_bounded() {
        for frequency in [110.0, 440.0, 1760.0, 7040.0] {
            let mut osc = AnalogOscillator::<1>::new(44100.0);
            osc.set_waveform(Waveform::Triangle);
            osc.set_bandlimiting_method(BandlimitingMethod::PolyBlep);
            osc.set_frequency(splat(frequency));

            let mut max_abs = 0.0f32;
            for _ in 0..4096 {
                let sample = lane0(next_output(&mut osc));
                assert!(sample.is_finite(), "triangle produced non-finite sample");
                max_abs = max_abs.max(sample.abs());
            }

            assert!(
                max_abs <= 1.25,
                "triangle output at {frequency}Hz exceeded bounds: {max_abs}"
            );
            assert!(
                max_abs > 0.1,
                "triangle output at {frequency}Hz unexpectedly collapsed: {max_abs}"
            );
        }
    }

    #[test]
    fn polyblamp_triangle_high_frequency_stays_finite_and_bounded() {
        for frequency in [8_000.0, 9_000.0, 10_000.0, 11_000.0] {
            let mut osc = AnalogOscillator::<1>::new(44100.0);
            osc.set_waveform(Waveform::Triangle);
            osc.set_frequency(splat(frequency));

            let mut max_abs = 0.0f32;
            for _ in 0..512 {
                let sample = lane0(next_output(&mut osc));
                assert!(sample.is_finite(), "triangle produced non-finite sample");
                max_abs = max_abs.max(sample.abs());
            }
            assert!(
                max_abs <= 1.25,
                "triangle output at {frequency}Hz exceeded bounds: {max_abs}"
            );
            assert!(
                max_abs > 0.1,
                "triangle output at {frequency}Hz unexpectedly collapsed: {max_abs}"
            );
        }
    }

    #[test]
    fn pulse_50_percent_is_square() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(0.5);
        osc.set_frequency(V1::splat(440.0));
        let out1 = next_output(&mut osc);
        let arr1 = out1.into_array::<{ WideF32::LANES }>();
        assert!(
            arr1[0].abs() < 0.1,
            "pulse at phi=0 should be ~0, got {}",
            arr1[0]
        );

        for _ in 0..(44100 / 440 / 8) as usize {
            next_output(&mut osc);
        }
        let out_low = next_output(&mut osc);
        let arr_low = out_low.into_array::<{ WideF32::LANES }>();
        assert!(
            arr_low[0] < -0.9,
            "pulse low should be near -1, got {}",
            arr_low[0]
        );
    }

    #[test]
    fn waveshape_modulation_on_saw() {
        let mut center = AnalogOscillator::<1>::new(44100.0);
        center.set_waveform(Waveform::Saw);
        center.set_shape(0.5);
        center.set_frequency(V1::splat(440.0));

        let mut morphed = AnalogOscillator::<1>::new(44100.0);
        morphed.set_waveform(Waveform::Saw);
        morphed.set_shape(0.0);
        morphed.set_frequency(V1::splat(440.0));

        let mut max_diff = 0.0f32;
        for _ in 0..200 {
            let a = next_output(&mut center).lane(0);
            let b = next_output(&mut morphed).lane(0);
            max_diff = max_diff.max((a - b).abs());
        }

        assert!(
            max_diff > 0.001,
            "shape away from center should change saw output, max_diff={max_diff}"
        );
    }

    #[test]
    fn uniform_input_keeps_all_lanes_equal() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(splat(440.0));

        let out = next_output(&mut osc).into_array::<{ WideF32::LANES }>();
        for (lane, value) in out.iter().enumerate().skip(1) {
            assert!(
                (out[0] - value).abs() < 1e-6,
                "lane {lane} diverged from lane 0 with uniform input"
            );
        }
    }

    #[test]
    fn phase_wraps_correctly() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(440.0));

        for _ in 0..100000 {
            let out = next_output(&mut osc);
            let arr = out.into_array::<{ WideF32::LANES }>();
            for &v in &arr {
                assert!((-1.02..=1.02).contains(&v), "output out of range: {v}");
            }
        }
    }

    #[test]
    fn phase_input_wraps_without_remainder_edge_cases() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(splat(440.0));

        for &(phase_a, phase_b) in &[(-0.25f32, 0.75), (0.25, 1.25)] {
            osc.set_phase(splat(phase_a));
            let out_a = lane0(next_output(&mut osc));
            osc.set_phase(splat(phase_b));
            let out_b = lane0(next_output(&mut osc));
            assert!(
                (out_a - out_b).abs() < 1e-6,
                "phases {phase_a} and {phase_b} should wrap to the same output"
            );
        }
    }

    #[test]
    fn invalid_frequency_does_not_poison_phase() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);

        for frequency in [440.0, f32::NAN, f32::INFINITY, -1.0] {
            osc.set_frequency(splat(frequency));
            for _ in 0..1024 {
                let sample = lane0(next_output(&mut osc));
                assert!(sample.is_finite(), "oscillator produced non-finite sample");
            }
        }
    }

    #[test]
    fn oscillator_enabled_gain_can_mute_without_stopping_phase() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(440.0));
        osc.set_enabled(false);

        let muted = next_output(&mut osc).lane(0);
        assert_eq!(muted, 0.0);

        osc.set_enabled(true);
        let audible = next_output(&mut osc).lane(0);
        assert!(
            audible.abs() > 0.001,
            "oscillator should keep advancing while muted and become audible when re-enabled"
        );
    }

    #[test]
    fn polyblep_saw_full_cycle() {
        let sr = 44100.0;
        let freq = 55.0;
        let period_samples = (sr as f64 / freq as f64).round() as usize;

        let mut osc = AnalogOscillator::<1>::new(sr);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(freq));

        let mut min_val = f32::MAX;
        let mut max_val = f32::MIN;

        for _ in 0..period_samples + 10 {
            let val = next_output(&mut osc).lane(0);
            min_val = min_val.min(val);
            max_val = max_val.max(val);
        }

        assert!(min_val < -0.95, "min too high: {min_val}");
        assert!(max_val > 0.95, "max too low: {max_val}");
    }

    #[test]
    fn polyblep_reduces_discontinuity() {
        let sr = 44100.0;
        let freq = 440.0;

        let mut osc = AnalogOscillator::<1>::new(sr);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(freq));

        let mut prev = 0.0;
        let mut max_jump = 0.0f32;
        for _ in 0..300 {
            let val = next_output(&mut osc).lane(0);
            max_jump = max_jump.max((val - prev).abs());
            prev = val;
        }

        assert!(max_jump < 1.75, "max jump {max_jump} should be < 1.75");
    }

    #[test]
    fn polyblep_saw_smooth_transition() {
        let sr = 44100.0;
        let freq = 440.0;
        let dt = freq / sr;

        let mut osc = AnalogOscillator::<1>::new(sr);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(V1::splat(freq));

        let mut samples = [0.0f32; 300];
        for sample in &mut samples {
            *sample = next_output(&mut osc).lane(0);
        }

        let period = (1.0 / dt) as usize;
        let mut min_after_wrap = f32::MAX;
        let mut spike_count = 0;

        for i in period..samples.len() {
            let jump = samples[i] - samples[i - 1];
            if jump.abs() > 1.75 {
                spike_count += 1;
            }
            min_after_wrap = min_after_wrap.min(samples[i]);
        }

        assert_eq!(spike_count, 0, "found {spike_count} large jumps > 1.75");
        assert!(
            min_after_wrap > -1.1,
            "output went below -1.1: {min_after_wrap}"
        );
    }

    #[test]
    fn table_blep_left_edge_uses_falling_correction() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_bandlimiting_method(BandlimitingMethod::Blep);
        osc.set_frequency(V1::splat(440.0));

        osc.set_phase(V1::splat(0.999));
        let out = next_output(&mut osc).lane(0);
        assert!(
            out < 0.6,
            "left-edge BLEP should pull down before wrap, got {out}"
        );
    }

    #[test]
    fn polyblep_pulse_smooth_edges() {
        let sr = 44100.0;
        let freq = 55.0;

        let mut osc = AnalogOscillator::<1>::new(sr);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(0.5);
        osc.set_frequency(V1::splat(freq));

        let mut prev = next_output(&mut osc).lane(0);
        let mut max_jump = 0.0f32;
        for _ in 0..3000 {
            let val = next_output(&mut osc).lane(0);
            max_jump = max_jump.max((val - prev).abs());
            prev = val;
        }

        assert!(
            max_jump < 1.95,
            "pulse max jump {max_jump} — should be below naive 2.0"
        );
    }

    #[test]
    fn polyblep_pulse_50_percent() {
        let sr = 44100.0;
        let freq = 440.0;
        let dt = freq / sr;

        let mut osc = AnalogOscillator::<1>::new(sr);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(0.5);
        osc.set_frequency(V1::splat(freq));

        let period = (1.0 / dt) as usize;
        let mut samples = [0.0f32; 128];
        for sample in &mut samples[..period + 10] {
            *sample = next_output(&mut osc).lane(0);
        }

        let mut high_count = 0;
        for &s in &samples[..period] {
            if s > 0.0 {
                high_count += 1;
            }
        }

        let ratio = high_count as f32 / period as f32;
        assert!(
            (ratio - 0.5).abs() < 0.05,
            "duty cycle {ratio:.3} should be ~0.5"
        );
    }

    #[test]
    fn pulse_shape_mod_controls_pwm_duty_without_unbounded_levels() {
        fn measure(shape: f32) -> (f32, f32) {
            let sr = 44100.0f32;
            let freq = 55.0f32;
            let period = (sr / freq).round() as usize;
            let mut osc = AnalogOscillator::<1>::new(sr);
            osc.set_waveform(Waveform::Pulse);
            osc.set_shape(shape);
            osc.set_frequency(V1::splat(freq));

            let mut positive = 0usize;
            let mut peak = 0.0f32;
            for _ in 0..period {
                let sample = next_output(&mut osc).lane(0);
                if sample > 0.0 {
                    positive += 1;
                }
                peak = peak.max(sample.abs());
            }

            (positive as f32 / period as f32, peak)
        }

        let (square_ratio, square_peak) = measure(0.5);
        let (wide_ratio, wide_peak) = measure(0.8);

        assert!(
            (square_ratio - pulse_width_from_shape(0.5)).abs() < 0.05,
            "shape 0.5 should produce a ~50% square duty, got {square_ratio:.3}"
        );
        assert!(
            (wide_ratio - pulse_width_from_shape(0.8)).abs() < 0.05,
            "shape 0.8 should track its mapped pulse width, got {wide_ratio:.3}"
        );
        assert!(
            wide_ratio > square_ratio + 0.1,
            "higher shape should widen the positive duty, square={square_ratio:.3} wide={wide_ratio:.3}"
        );
        assert!(
            square_peak < 1.25 && wide_peak < 1.25,
            "PWM should stay bounded, peaks square={square_peak:.3} wide={wide_peak:.3}"
        );
    }

    #[test]
    fn pulse_shape_mod_clamps_degenerate_endpoints_for_all_backends() {
        assert_eq!(pulse_width_from_shape(0.0), MIN_PULSE_WIDTH);
        assert_eq!(pulse_width_from_shape(0.5), 0.5);
        assert_eq!(pulse_width_from_shape(1.0), MAX_PULSE_WIDTH);
    }

    #[test]
    fn pulse_shape_maps_to_width_without_phase_blend() {
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(1.0);
        osc.set_phase(V1::splat(0.123));
        osc.set_frequency(V1::splat(220.0));

        let sr = 44100.0f32;
        let freq = 220.0f32;
        let period = (sr / freq).round() as usize;

        let mut positive = 0usize;
        let mut peak = 0.0f32;
        for _ in 0..period {
            let sample = next_output(&mut osc).lane(0);
            if sample > 0.0 {
                positive += 1;
            }
            peak = peak.max(sample.abs());
        }

        let duty = positive as f32 / period as f32;
        assert!(
            (duty - pulse_width_from_shape(1.0)).abs() < 0.05,
            "Pulse shape should map straight to pulse width, expected ~{:.3} got {duty:.3}",
            pulse_width_from_shape(1.0)
        );
        assert!(
            peak < 1.25,
            "Pulse shape mapping should add no phase-blend overshoot, peak {peak:.3}"
        );
    }

    #[test]
    fn shape_helpers_match_scalar_helpers_lane_by_lane() {
        let shapes = [0.0, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0, 0.33];
        let lanes = V1::from_fn(|lane| shapes[lane % shapes.len()]);
        let offsets = shape_mod_offset_lanes(lanes).into_array::<{ WideF32::LANES }>();

        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_shape_lanes(lanes);
        let mut ctx = crate::create_render_context!();
        osc.update_control(&mut ctx);
        let widths = osc.pulse_blep.width().registers()[0].to_array();

        for lane in 0..WideF32::LANES {
            let shape = shapes[lane % shapes.len()];
            assert_eq!(offsets[lane].to_bits(), shape_mod_offset(shape).to_bits());
            assert_eq!(
                widths[lane].to_bits(),
                pulse_width_from_shape(shape).to_bits()
            );
        }
    }

    #[test]
    fn pulse_width_follows_each_lanes_shape() {
        if WideF32::LANES < 2 {
            return;
        }
        let mut osc = AnalogOscillator::<1>::new(44100.0);
        osc.set_waveform(Waveform::Pulse);
        osc.set_frequency(V1::splat(110.0));
        osc.set_shape_lanes(V1::from_fn(|lane| if lane == 0 { 0.5 } else { 0.9 }));

        let period = (44100.0f32 / 110.0).round() as usize;
        let mut positive = [0usize; WideF32::LANES];
        for _ in 0..period {
            for (lane, sample) in next_output(&mut osc)
                .into_array::<{ WideF32::LANES }>()
                .into_iter()
                .enumerate()
            {
                positive[lane] += usize::from(sample > 0.0);
            }
        }

        let second_lane = usize::from(WideF32::LANES > 1);
        assert!(
            positive[second_lane] > positive[0] + period / 10,
            "lane 1 should have a wider pulse than lane 0, got {positive:?} over {period}"
        );
    }

    #[test]
    fn slop_depth_and_state_are_per_lane() {
        if WideF32::LANES < 2 {
            return;
        }
        let mut slop = OscSlopState::<1>::new();
        slop.set_amount_lanes(V1::from_fn(|lane| if lane == 0 { 0.0 } else { 1.0 }));
        for lane in 0..WideF32::LANES {
            slop.trigger_lane(lane);
        }
        for _ in 0..4_800 {
            slop.advance(48_000.0);
        }

        let ratios = slop.frequency_ratio().into_array::<{ WideF32::LANES }>();
        assert_eq!(ratios[0], 1.0);
        let second_lane = usize::from(WideF32::LANES > 1);
        assert!(
            ratios[second_lane] != 1.0,
            "lane 1 ratio {}",
            ratios[second_lane]
        );
    }

    #[test]
    fn slop_voice_and_role_decorrelate_detune() {
        let mut first = OscSlopState::<1>::new_seeded(0, 0);
        let mut second = OscSlopState::<1>::new_seeded(WideF32::LANES, 0);
        let mut other_role = OscSlopState::<1>::new_seeded(0, 1);
        for slop in [&mut first, &mut second, &mut other_role] {
            slop.set_amount_lanes(V1::splat(1.0));
            for lane in 0..WideF32::LANES {
                slop.trigger_lane(lane);
            }
        }

        assert!(first.frequency_ratio() != second.frequency_ratio());
        assert!(first.frequency_ratio() != other_role.frequency_ratio());
    }

    fn polyblamp2_triangle_reference(phi: V1, dt: V1) -> V1 {
        let zero = V1::ZERO;
        let slope_jump = V1::splat(8.0);
        let naive = naive_triangle(phi);
        let active = dt.gt(zero) & dt.lt(V1::splat(MAX_POLYBLAMP2_PHASE_INC));

        V1::select(
            active,
            naive + slope_jump * polyblamp2_corner_reference(phi, dt)
                - slope_jump * polyblamp2_corner_reference((phi - V1::splat(0.5)).wrap01(), dt),
            naive,
        )
    }

    fn polyblamp2_corner_reference(phase_from_corner: V1, dt: V1) -> V1 {
        let zero = V1::ZERO;
        let one = V1::splat(1.0);
        let third = V1::splat(1.0 / 3.0);
        let safe_dt = dt.max(V1::splat(MIN_POLYBLAMP2_PHASE_INC));
        let right_t = one - phase_from_corner / safe_dt;
        let right = right_t * right_t * right_t * safe_dt * third;
        let left_t = one - (one - phase_from_corner) / safe_dt;
        let left = left_t * left_t * left_t * safe_dt * third;

        V1::select(
            phase_from_corner.lt(dt),
            right,
            V1::select(phase_from_corner.gt(one - dt), left, zero),
        )
    }

    /// Everything that changes an element's sound while it runs: waveform, shape,
    /// per-element pitch and slop, a frequency jump (correction crossfade), a note
    /// trigger and a mute.
    fn drive_group<const N: usize>(
        oscillator: &mut AnalogOscillator<N>,
        first_element: usize,
        step: usize,
        waveform: Waveform,
    ) {
        let mut ctx = crate::create_render_context!();
        let elements = Vectorised::<WideF32, N>::LEN;
        let pitch = |element: usize, step: usize| {
            let voice = (first_element + element) as f32;
            let base = 110.0 * (1.0 + voice * 0.37);
            if step >= 150 { base * 1.6 } else { base }
        };
        if step == 0 {
            oscillator.set_waveform(waveform);
            oscillator.set_shape_lanes(Vectorised::from_fn(|element| {
                0.2 + 0.05 * (first_element + element) as f32
            }));
            oscillator.set_slop_lanes(Vectorised::from_fn(|element| {
                if (first_element + element) % 3 == 2 {
                    0.0
                } else {
                    0.8
                }
            }));
        }
        if step == 0 || step == 150 {
            oscillator.set_frequency(Vectorised::from_fn(|element| pitch(element, step)));
            oscillator.update_control(&mut ctx);
        }
        if step == 100 {
            for element in 0..elements {
                if (first_element + element).is_multiple_of(2) {
                    oscillator.trigger_lane(element, (first_element + element).is_multiple_of(4));
                }
            }
        }
        if step == 200 {
            oscillator.set_enabled_mask(Vectorised::from_fn(|element| {
                if (first_element + element) % 5 == 1 {
                    0.0
                } else {
                    1.0
                }
            }));
            oscillator.update_control(&mut ctx);
        }
    }

    #[test]
    fn an_element_sounds_the_same_in_any_grouping() {
        at_every_size!(check_grouping_independence);
    }

    fn check_grouping_independence<const N: usize>() {
        const FIRST_VOICE: usize = 5;
        for waveform in [
            Waveform::Saw,
            Waveform::SawTri,
            Waveform::Triangle,
            Waveform::Pulse,
        ] {
            for method in [BandlimitingMethod::Blep, BandlimitingMethod::PolyBlep] {
                let mut together =
                    AnalogOscillator::<N>::new_engine_seeded(48_000.0, FIRST_VOICE, 1);
                let mut alone: [AnalogOscillator<1>; N] = core::array::from_fn(|register| {
                    AnalogOscillator::new_engine_seeded(
                        48_000.0,
                        FIRST_VOICE + register * WideF32::LANES,
                        1,
                    )
                });
                together.set_bandlimiting_method(method);
                for oscillator in &mut alone {
                    oscillator.set_bandlimiting_method(method);
                }
                let mut ctx = crate::create_render_context!();
                for step in 0..320 {
                    drive_group(&mut together, FIRST_VOICE, step, waveform);
                    for (register, oscillator) in alone.iter_mut().enumerate() {
                        let offset = register * WideF32::LANES;
                        drive_group(oscillator, FIRST_VOICE + offset, step, waveform);
                    }
                    together.update_control(&mut ctx);
                    for oscillator in &mut alone {
                        oscillator.update_control(&mut ctx);
                    }
                    let output = together.render_audio(&mut ctx);
                    for (register, oscillator) in alone.iter_mut().enumerate() {
                        let single = oscillator.render_audio(&mut ctx);
                        for lane in 0..WideF32::LANES {
                            let element = register * WideF32::LANES + lane;
                            let label =
                                format!("{waveform:?} {method:?} step {step} element {element}");
                            // Adding zero turns -0.0 into 0.0: the two sound
                            // the same, and grouping may pick either sign.
                            assert_eq!(
                                (output.output.lane(element) + 0.0).to_bits(),
                                (single.output.lane(lane) + 0.0).to_bits(),
                                "output, {label}"
                            );
                            assert_eq!(
                                output.wrapped.lane(element),
                                single.wrapped.lane(lane),
                                "wrap, {label}"
                            );
                            assert_eq!(
                                output.subsample_offset.lane(element).to_bits(),
                                single.subsample_offset.lane(lane).to_bits(),
                                "offset, {label}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn hard_sync_resets_only_the_selected_elements() {
        at_every_size!(check_hard_sync_resets_only_selected);
    }

    fn check_hard_sync_resets_only_selected<const N: usize>() {
        let elements = Vectorised::<WideF32, N>::LEN;
        let mut oscillator = AnalogOscillator::<N>::new(48_000.0);
        oscillator.set_frequency(Vectorised::splat(500.0));
        oscillator.set_phase(Vectorised::from_fn(|element| {
            0.1 + 0.8 * element as f32 / elements as f32
        }));
        let mut ctx = crate::create_render_context!();
        oscillator.update_control(&mut ctx);
        let before = oscillator.phase;
        let selected = elements - 1;
        oscillator.hard_sync_reset(
            LaneMask::from_fn(|element| element == selected),
            Vectorised::splat(1.0),
        );
        for element in 0..elements {
            if element == selected {
                assert!(oscillator.phase.lane(element) < 0.01);
            } else {
                assert_eq!(oscillator.phase.lane(element), before.lane(element));
            }
        }
    }

    /// The static detune is uniform over +-depth/2 cents, and neighbouring
    /// elements draw independent values.
    #[test]
    fn slop_detune_is_uniform_and_independent_per_element() {
        at_every_size!(check_slop_detune_statistics);
    }

    fn check_slop_detune_statistics<const N: usize>() {
        const DRAWS: usize = 20_000;
        // The ratio is an `f32`, so a draw at the edge can land a hair outside.
        const HALF_RANGE_CENTS: f64 = 7.0 * 1.001;
        let elements = Vectorised::<WideF32, N>::LEN;
        let mut slop = OscSlopState::<N>::new_seeded(3, 0);
        slop.set_amount_lanes(Vectorised::splat(1.0));
        let mut streams = vec![vec![0.0f64; DRAWS]; elements];
        for draw in 0..DRAWS {
            for (element, stream) in streams.iter_mut().enumerate() {
                slop.trigger_lane(element);
                let cents = 1200.0 * f64::from(slop.static_ratio.lane(element)).log2();
                stream[draw] = cents / HALF_RANGE_CENTS;
            }
        }
        let views: Vec<&[f64]> = streams.iter().map(Vec::as_slice).collect();
        crate::math::testing::assert_white_uniform_streams("slop detune", &views);
    }

    #[test]
    fn slop_drift_stays_inside_its_range_for_every_element() {
        at_every_size!(check_slop_drift_range);
    }

    fn check_slop_drift_range<const N: usize>() {
        let elements = Vectorised::<WideF32, N>::LEN;
        let mut slop = OscSlopState::<N>::new_seeded(0, 1);
        slop.set_amount_lanes(Vectorised::splat(1.0));
        // The fast `powf` of the Cortex-M builds (exponent 1 / samples, a few
        // thousand steps) lets the drift wander up to about 20 cents between two
        // targets that are at most 7 cents away. That is the behaviour before this
        // migration too; the bound only has to catch a wrong magnitude.
        // Rounding of a few thousand `f32` multiplications lets the walk end
        // up to a few tenths of a cent beyond its target in the exact build.
        let limit = cents_to_ratio(if cfg!(feature = "fast-math") {
            30.0
        } else {
            7.5
        });
        let mut moved = vec![false; elements];
        for _ in 0..60_000 {
            slop.advance(1_000.0);
            for (element, moved) in moved.iter_mut().enumerate() {
                let ratio = slop.drift_ratio.lane(element);
                assert!(
                    ratio > 1.0 / limit && ratio < limit,
                    "element {element}: {ratio}"
                );
                *moved |= ratio != 1.0;
            }
        }
        assert!(moved.iter().all(|moved| *moved));
    }
}
