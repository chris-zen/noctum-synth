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

/// A virtual-analog oscillator using BLEP/PolyBLEP waveform generation, one
/// independent voice per element of a vector of `N` registers.
///
/// Elements share the same waveform/shape settings. Pitch drift ("slop") is
/// intrinsic and applied internally on top of the intended frequency.
///
/// Parameter setters stage requests. `update_control` prepares them; `render_audio`
/// reads only applied controls. Phase/reset/sync methods are immediate events.
pub struct FastAnalogOscillator<const N: usize> {
    requested: RequestedParams<N>,
    applied: AppliedParams<N>,
    dirty: DirtyFlags,
    sample_rate: f32,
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

impl<const N: usize> Default for FastAnalogOscillator<N> {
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

impl<const N: usize> FastAnalogOscillator<N> {
    /// Creates an oscillator running at `sample_rate` with default settings.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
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

    /// Current effective normalized phase increment, including drift.
    pub fn phase_increment(&self) -> VecF32<N> {
        self.phase_inc
    }

    /// Renders one sample from applied controls, including phase-wrap metadata.
    pub fn render_audio(&mut self, ctx: &mut RenderContext<'_>) -> OscillatorStep<N> {
        if self.slop.is_enabled() {
            self.slop.advance(self.sample_rate);
            self.refresh_effective_frequency();
        }

        let phi = self.phase;
        let next_phase = self.phase + self.phase_inc;
        let wrapped = phase_wrapped_mask(phi, self.phase_inc, next_phase);
        let subsample_offset = wrap_subsample_offset(phi, self.phase_inc, wrapped);
        self.phase = next_phase.wrap01();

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
            naive_triangle(self.phase),
            self.triangle_integrator,
        );
    }

    /// Recomputes the effective frequency and phase increment from the
    /// intended frequency plus current slop offset.
    fn refresh_effective_frequency(&mut self) {
        let previous_phase_inc = self.phase_inc;
        let freq = self.applied.intended_frequency_hz * self.slop.frequency_ratio();
        let freq = clamp_frequency(freq, self.sample_rate);
        self.effective_frequency_hz = freq;
        self.phase_inc = freq * (1.0 / self.sample_rate);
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

/// Returns a mask of the elements whose phase crosses the `1.0` boundary.
fn phase_wrapped_mask<const N: usize>(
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
fn wrap_subsample_offset<const N: usize>(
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

/// One-octave-down square sub oscillator per element of a vector of `N` registers.
pub struct FastSubOscillator<const N: usize> {
    phase: Vectorised<WideF32, N>,
    phase_inc: Vectorised<WideF32, N>,
    pulse: PulseBlepState<N>,
}

impl<const N: usize> Default for FastSubOscillator<N> {
    fn default() -> Self {
        Self {
            phase: Vectorised::ZERO,
            phase_inc: Vectorised::ZERO,
            pulse: PulseBlepState::new(Vectorised::splat(0.5)),
        }
    }
}

impl<const N: usize> FastSubOscillator<N> {
    pub fn reset(&mut self) {
        self.phase = Vectorised::ZERO;
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.phase = self.phase.replace_lane(lane, 0.0);
    }

    pub fn render_audio(
        &mut self,
        osc1_phase_increment: Vectorised<WideF32, N>,
    ) -> Vectorised<WideF32, N> {
        let increment = osc1_phase_increment * 0.5;
        if increment != self.phase_inc {
            self.phase_inc = increment;
            self.pulse.set_phase_inc(increment);
        }
        let phi = self.phase;
        self.phase += self.phase_inc;
        self.phase = self.phase.wrap01();
        -blep_pulse_prepared(phi, self.phase_inc, &self.pulse, BandlimitingMethod::Blep)
    }
}
