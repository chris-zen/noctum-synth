use crate::{
    DEFAULT_SAMPLE_RATE, REV2_SHAPE_MOD_CENTER,
    dsp::{
        oscillator::blep::{
            BandlimitingMethod, PulseBlepState, blep_pulse, blep_pulse_prepared, blep_saw,
            table_points_per_side_lane,
        },
        rng::DspRng,
    },
    math::{F32, WideF32},
    profiling::{RenderContext, RenderStage},
    wrap01,
};

pub(crate) const MIN_PHASE_INC: f32 = 0.0;
pub(crate) const MAX_PHASE_INC: f32 = 0.499;
pub(crate) const MIN_PULSE_WIDTH: f32 = 0.01;
pub(crate) const MAX_PULSE_WIDTH: f32 = 0.99;
const MAX_SLOP_CENTS: f32 = 14.0;
const SLOP_RNG_SEEDS: [(u64, u64); 8] = [
    (0x0a50_0001, 0x51ab_0001),
    (0x0a50_0002, 0x51ab_0002),
    (0x0a50_0003, 0x51ab_0003),
    (0x0a50_0004, 0x51ab_0004),
    (0x0a50_0005, 0x51ab_0005),
    (0x0a50_0006, 0x51ab_0006),
    (0x0a50_0007, 0x51ab_0007),
    (0x0a50_0008, 0x51ab_0008),
];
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

/// Per-lane comparison mask for conditional SIMD updates (`blend` true branch).
type LaneMask = WideF32;

/// Output of a single oscillator sample step, including phase-wrap metadata
/// used by oscillator sync.
#[derive(Debug, Clone, Copy)]
pub struct OscillatorStep {
    /// Band-limited waveform output per SIMD lane.
    pub output: WideF32,
    /// Lanes that wrapped past the end of their cycle this step.
    pub wrapped: LaneMask,
    /// Sub-sample position of the wrap within the step, in `[0, 1)`.
    pub subsample_offset: WideF32,
}

/// A SIMD virtual-analog oscillator using BLEP/PolyBLEP waveform generation.
///
/// Each lane is an independent voice sharing the same waveform/shape settings.
/// Pitch drift ("slop") is intrinsic and applied internally on top of the
/// intended frequency.
///
/// Parameter setters stage requests. `update_control` prepares them; `render_audio`
/// reads only applied controls. Phase/reset/sync methods are immediate events.
pub struct AnalogOscillator {
    requested: RequestedParams,
    applied: AppliedParams,
    dirty: DirtyFlags,
    sample_rate: f32,
    phase: WideF32,
    phase_inc: WideF32,
    correction_from_phase_inc: WideF32,
    correction_transition_remaining: [u8; WideF32::LANES],
    correction_transition_mask: u8,
    pulse_blep: PulseBlepState,
    effective_frequency_hz: WideF32,
    last_output: WideF32,
    triangle_integrator: WideF32,
    slop: OscSlopState,
}

impl Default for AnalogOscillator {
    fn default() -> Self {
        let requested = RequestedParams::default();
        Self {
            applied: AppliedParams::new(requested),
            requested,
            dirty: DirtyFlags::default(),
            sample_rate: DEFAULT_SAMPLE_RATE,
            phase: WideF32::ZERO,
            phase_inc: WideF32::ZERO,
            correction_from_phase_inc: WideF32::ZERO,
            correction_transition_remaining: [0; WideF32::LANES],
            correction_transition_mask: 0,
            pulse_blep: PulseBlepState::new(WideF32::splat(0.5)),
            effective_frequency_hz: WideF32::ZERO,
            last_output: WideF32::ZERO,
            triangle_integrator: WideF32::splat(-1.0),
            slop: OscSlopState::new(),
        }
    }
}

impl AnalogOscillator {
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
    pub fn new_engine_seeded(sample_rate: f32, seed_salt: u32) -> Self {
        let mut oscillator = AnalogOscillator::new(sample_rate);
        oscillator.slop = OscSlopState::new_seeded(seed_salt);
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

    /// Sets the waveform shape/morph amount of every lane, clamped to `[0, 1]`.
    pub fn set_shape(&mut self, shape: f32) {
        self.set_shape_lanes(WideF32::splat(shape));
    }

    pub fn set_shape_lanes(&mut self, shape: WideF32) {
        let shape = shape.clamp(WideF32::ZERO, WideF32::splat(1.0));
        if self.requested.shape != shape {
            self.requested.shape = shape;
            self.dirty.shape = true;
        }
    }

    /// Enables or mutes all lanes uniformly.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.set_enabled_mask(WideF32::splat(if enabled { 1.0 } else { 0.0 }));
    }

    /// Sets a per-lane enable gain mask, clamped to `[0, 1]`.
    pub fn set_enabled_mask(&mut self, mask: WideF32) {
        let mask = mask.clamp(WideF32::ZERO, WideF32::splat(1.0));
        if self.requested.enabled_mask != mask {
            self.requested.enabled_mask = mask;
            self.dirty.gain = true;
        }
    }

    /// Sets the phase of all lanes, wrapped into `[0, 1)`.
    pub fn set_phase(&mut self, phase: WideF32) {
        self.phase = wrap01(phase);
        self.triangle_integrator = naive_triangle(self.phase);
    }

    /// Resets one lane to its waveform-appropriate starting phase.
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
    pub fn hard_sync_reset(&mut self, reset: LaneMask, subsample_offset: WideF32) {
        let one = WideF32::splat(1.0);
        let remaining = (one - subsample_offset).clamp(WideF32::ZERO, one);
        let synced_phase = self.phase_inc * remaining;

        self.phase = reset.blend(synced_phase, self.phase);
        self.triangle_integrator =
            reset.blend(naive_triangle(synced_phase), self.triangle_integrator);
    }

    /// Sets the intended (pre-slop) frequency per lane and refreshes the
    /// applied on the next explicit control update.
    pub fn set_frequency(&mut self, frequency: WideF32) {
        let frequency = sanitize_frequency(frequency, self.sample_rate);
        if self.requested.frequency_hz != frequency {
            self.requested.frequency_hz = frequency;
            self.dirty.pitch = true;
        }
    }

    /// Returns the current effective (slop-drifted) frequency per lane.
    pub fn frequency_hz(&self) -> WideF32 {
        self.effective_frequency_hz
    }

    /// Sets the normalized pitch-drift ("slop") amount per lane in `[0, 1]`.
    pub fn set_slop_lanes(&mut self, amount: WideF32) {
        let amount = amount.clamp(WideF32::ZERO, WideF32::splat(1.0));
        if self.requested.slop != amount {
            self.requested.slop = amount;
            self.dirty.slop = true;
        }
    }

    /// Triggers oscillator-local note-on behavior for one SIMD lane.
    ///
    /// This reseeds that lane's slop state and optionally resets its phase.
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
                WideF32::splat(MIN_PULSE_WIDTH),
                WideF32::splat(MAX_PULSE_WIDTH),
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
    pub fn phase_increment(&self) -> WideF32 {
        self.phase_inc
    }

    /// Renders one sample from applied controls, including phase-wrap metadata.
    pub fn render_audio(&mut self, ctx: &mut RenderContext<'_>) -> OscillatorStep {
        if self.slop.is_enabled() {
            self.slop.advance(self.sample_rate);
            self.refresh_effective_frequency();
        }

        let phi = self.phase;
        let next_phase = self.phase + self.phase_inc;
        let wrapped = phase_wrapped_mask(phi, self.phase_inc, next_phase);
        let subsample_offset = wrap_subsample_offset(phi, self.phase_inc, wrapped);
        self.phase = wrap01(next_phase);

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
    fn sample_waveform(&mut self, phi: WideF32) -> WideF32 {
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

    fn triangle(&mut self, phi: WideF32) -> WideF32 {
        if self.applied.method == BandlimitingMethod::PolyBlep {
            let square = blep_pulse(
                phi,
                self.phase_inc,
                WideF32::splat(0.5),
                BandlimitingMethod::PolyBlep,
            );
            self.triangle_integrator = (self.triangle_integrator
                - square * self.phase_inc * WideF32::splat(4.0))
            .clamp(WideF32::splat(-1.2), WideF32::splat(1.2));
            self.triangle_integrator
        } else {
            polyblamp2_triangle(phi, self.phase_inc)
        }
    }

    /// Morphs saw/triangle timbre by crossfading `raw` with a phase-shifted
    /// copy of the same waveform; other waveforms pass through unchanged.
    fn apply_shape_morph(&self, phi: WideF32, raw: WideF32) -> WideF32 {
        if !matches!(self.applied.waveform, Waveform::Saw | Waveform::Triangle) {
            return raw;
        }
        let offset = self.applied.shape_offset;
        let amount = self.applied.morph_amount;
        if amount == WideF32::ZERO {
            return raw;
        }
        let shifted_phi = wrap01(phi + offset * WideF32::splat(0.5));
        let shifted = self.sample_waveform_at(shifted_phi);
        raw + (shifted - raw) * amount
    }

    fn sample_waveform_at(&self, phi: WideF32) -> WideF32 {
        match self.applied.waveform {
            Waveform::Saw => blep_saw(phi, self.phase_inc, self.applied.method),
            Waveform::Triangle => polyblamp2_triangle(phi, self.phase_inc),
            _ => self.last_output,
        }
    }

    fn previous_correction_output(&self, phi: WideF32, phase_inc: WideF32) -> Option<WideF32> {
        match self.applied.waveform {
            Waveform::Saw => {
                let raw = blep_saw(phi, phase_inc, self.applied.method);
                let offset = self.applied.shape_offset;
                let amount = self.applied.morph_amount;
                if amount == WideF32::ZERO {
                    return Some(raw);
                }
                let shifted_phi = wrap01(phi + offset * WideF32::splat(0.5));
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

    fn correction_transition_step(&mut self) -> Option<(WideF32, WideF32)> {
        if self.correction_transition_mask == 0 {
            return None;
        }

        let previous_phase_inc = self.correction_from_phase_inc;
        let mut blend = [1.0; WideF32::LANES];
        let mut correction_from = self.correction_from_phase_inc.to_array();
        let current_phase_inc = self.phase_inc.to_array();
        let denominator = f32::from(CORRECTION_TRANSITION_SAMPLES - 1);

        for lane in 0..WideF32::LANES {
            let remaining = self.correction_transition_remaining[lane];
            if remaining == 0 {
                continue;
            }
            blend[lane] = f32::from(CORRECTION_TRANSITION_SAMPLES - remaining) / denominator;
            self.correction_transition_remaining[lane] -= 1;
            if self.correction_transition_remaining[lane] == 0 {
                correction_from[lane] = current_phase_inc[lane];
                self.correction_transition_mask &= !(1 << lane);
            }
        }
        self.correction_from_phase_inc = WideF32::new(correction_from);

        Some((previous_phase_inc, WideF32::new(blend)))
    }

    fn begin_correction_transition(&mut self, previous: WideF32, current: WideF32) {
        if !matches!(self.applied.waveform, Waveform::Saw | Waveform::Pulse) {
            if self.correction_transition_mask != 0 {
                self.clear_correction_transition();
            }
            return;
        }

        let previous = previous.to_array();
        let current = current.to_array();
        let mut correction_from = self.correction_from_phase_inc.to_array();
        for lane in 0..WideF32::LANES {
            if correction_step_needs_transition(previous[lane], current[lane], self.applied.method)
            {
                correction_from[lane] = previous[lane];
                self.correction_transition_remaining[lane] = CORRECTION_TRANSITION_SAMPLES;
                self.correction_transition_mask |= 1 << lane;
            } else if self.correction_transition_remaining[lane] == 0 {
                correction_from[lane] = current[lane];
            }
        }
        self.correction_from_phase_inc = WideF32::new(correction_from);
    }

    fn clear_correction_transition(&mut self) {
        self.correction_from_phase_inc = self.phase_inc;
        self.correction_transition_remaining = [0; WideF32::LANES];
        self.correction_transition_mask = 0;
    }

    fn align_triangle_integrator_after_wrap(&mut self, wrapped: LaneMask) {
        if !matches!(self.applied.waveform, Waveform::Triangle | Waveform::SawTri)
            || self.applied.method != BandlimitingMethod::PolyBlep
        {
            return;
        }

        self.triangle_integrator =
            wrapped.blend(naive_triangle(self.phase), self.triangle_integrator);
    }

    /// Recomputes the effective frequency and phase increment from the
    /// intended frequency plus current slop offset.
    fn refresh_effective_frequency(&mut self) {
        let previous_phase_inc = self.phase_inc;
        let freq = self.applied.intended_frequency_hz * self.slop.frequency_ratio();
        let freq = clamp_frequency(freq, self.sample_rate);
        self.effective_frequency_hz = freq;
        self.phase_inc = freq * WideF32::splat(1.0 / self.sample_rate);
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

/// Per-lane analog pitch instability ("slop").
///
/// Combines a fixed per-note pitch ratio with a slow random-walk pitch ratio,
/// both scaled by `amount`.
struct OscSlopState {
    amount: WideF32,
    static_ratio: WideF32,
    drift_ratio: WideF32,
    drift_target_ratio: WideF32,
    drift_ratio_step: WideF32,
    samples_until_target: [u32; WideF32::LANES],
    rng: [DspRng; WideF32::LANES],
}

impl OscSlopState {
    /// Creates a cleared slop state with zero amount.
    fn new() -> Self {
        Self::new_seeded(0)
    }

    fn new_seeded(seed_salt: u32) -> Self {
        Self {
            amount: WideF32::ZERO,
            static_ratio: WideF32::splat(1.0),
            drift_ratio: WideF32::splat(1.0),
            drift_target_ratio: WideF32::splat(1.0),
            drift_ratio_step: WideF32::splat(1.0),
            samples_until_target: [0; WideF32::LANES],
            rng: core::array::from_fn(|lane| {
                DspRng::new_salted(SLOP_RNG_SEEDS[lane].0, SLOP_RNG_SEEDS[lane].1, seed_salt)
            }),
        }
    }

    /// Sets the normalized amount per lane in `[0, 1]`, clearing lanes at zero.
    fn set_amount_lanes(&mut self, amount: WideF32) {
        self.amount = amount.clamp(WideF32::ZERO, WideF32::splat(1.0));
        for (lane, amount) in self.amount.to_array().into_iter().enumerate() {
            if amount == 0.0 {
                self.clear_lane(lane);
            }
        }
    }

    fn is_enabled(&self) -> bool {
        self.amount != WideF32::ZERO
    }

    /// Zeroes one lane's accumulated detune and drift state.
    fn clear_lane(&mut self, lane: usize) {
        let one = 1.0;
        self.static_ratio = self.static_ratio.replace_lane(lane, one);
        self.drift_ratio = self.drift_ratio.replace_lane(lane, one);
        self.drift_target_ratio = self.drift_target_ratio.replace_lane(lane, one);
        self.drift_ratio_step = self.drift_ratio_step.replace_lane(lane, one);
        self.samples_until_target[lane] = 0;
    }

    /// Reseeds one lane's fixed per-note detune with a fresh random offset.
    fn trigger_lane(&mut self, lane: usize) {
        let mut static_ratio = self.static_ratio.to_array();
        static_ratio[lane] =
            cents_to_ratio(bipolar_random(&mut self.rng[lane]) * self.depth_cents(lane) * 0.5);
        self.static_ratio = WideF32::new(static_ratio);
    }

    /// Advances the per-lane drift random walk by one sample.
    fn advance(&mut self, sample_rate: f32) {
        let mut drift_ratio = self.drift_ratio.to_array();
        let mut drift_target_ratio = self.drift_target_ratio.to_array();
        let mut drift_ratio_step = self.drift_ratio_step.to_array();
        for lane in 0..WideF32::LANES {
            let depth_cents = self.depth_cents(lane);
            if depth_cents <= 0.0 {
                continue;
            }
            if self.samples_until_target[lane] == 0 {
                let sample_rate = sample_rate.max(1.0);
                let min_samples = ((0.5 * sample_rate) as u32).max(1);
                let max_samples = ((4.0 * sample_rate) as u32).max(min_samples);
                let samples = self.rng[lane].u32_inclusive(min_samples, max_samples);
                drift_target_ratio[lane] =
                    cents_to_ratio(bipolar_random(&mut self.rng[lane]) * depth_cents * 0.5);
                drift_ratio_step[lane] = F32(drift_target_ratio[lane] / drift_ratio[lane])
                    .powf(F32(1.0 / samples as f32))
                    .as_f32();
                self.samples_until_target[lane] = samples;
            }

            if self.samples_until_target[lane] > 0 {
                drift_ratio[lane] *= drift_ratio_step[lane];
                self.samples_until_target[lane] = self.samples_until_target[lane].saturating_sub(1);
                if self.samples_until_target[lane] == 0 {
                    drift_ratio[lane] = drift_target_ratio[lane];
                }
            }
        }

        self.drift_ratio = WideF32::new(drift_ratio);
        self.drift_target_ratio = WideF32::new(drift_target_ratio);
        self.drift_ratio_step = WideF32::new(drift_ratio_step);
    }

    /// Returns the combined static plus drift pitch ratio per lane.
    fn frequency_ratio(&self) -> WideF32 {
        self.static_ratio * self.drift_ratio
    }

    /// Returns one lane's peak detune depth in cents for its current amount.
    fn depth_cents(&self, lane: usize) -> f32 {
        let amount = self.amount.to_array()[lane];
        MAX_SLOP_CENTS * amount * amount
    }
}

/// Clamps each lane's frequency to a finite, non-negative value below Nyquist.
pub fn sanitize_frequency(freq: WideF32, sample_rate: f32) -> WideF32 {
    let max_freq = max_frequency(sample_rate);
    let clamped = freq.clamp(WideF32::ZERO, WideF32::splat(max_freq));
    freq.is_finite().blend(clamped, WideF32::ZERO)
}

/// Clamps each lane's frequency to `[0, max_frequency]` for the sample rate.
fn clamp_frequency(freq: WideF32, sample_rate: f32) -> WideF32 {
    freq.clamp(WideF32::ZERO, WideF32::splat(max_frequency(sample_rate)))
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

/// Returns a per-lane mask for lanes whose phase crosses the `1.0` boundary.
pub fn phase_wrapped_mask(phi: WideF32, phase_inc: WideF32, next_phase: WideF32) -> WideF32 {
    let zero = WideF32::ZERO;
    let one = WideF32::splat(1.0);
    phase_inc.simd_gt(zero) & next_phase.simd_ge(one) & phi.simd_lt(one)
}

/// Computes the sub-sample position of each lane's wrap within the step, in
/// `[0, 1)`, for hard-sync alignment.
pub fn wrap_subsample_offset(phi: WideF32, phase_inc: WideF32, wrapped: LaneMask) -> WideF32 {
    let zero = WideF32::ZERO;
    let one = WideF32::splat(1.0);
    let offset = ((one - phi) / phase_inc).clamp(zero, one);
    wrapped.blend(offset, zero)
}

/// Evaluates a band-limited triangle per SIMD lane, correcting the two
/// slope discontinuities with second-order polyBLAMP residuals.
pub fn polyblamp2_triangle(phi: WideF32, dt: WideF32) -> WideF32 {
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
    let naive = naive_triangle(phi);
    let active = dt.simd_gt(zero) & dt.simd_lt(WideF32::splat(MAX_POLYBLAMP2_PHASE_INC));
    let safe_dt = dt.max(WideF32::splat(MIN_POLYBLAMP2_PHASE_INC));
    let inverse_dt = one / safe_dt;

    active.blend(
        naive + slope_jump * polyblamp2_corner_simd(phi, dt, safe_dt, inverse_dt)
            - slope_jump
                * polyblamp2_corner_simd(
                    wrap01(phi - WideF32::splat(0.5)),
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
fn naive_triangle(phi: WideF32) -> WideF32 {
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

pub(crate) fn shape_mod_offset_lanes(shape_mod: WideF32) -> WideF32 {
    (shape_mod - WideF32::splat(REV2_SHAPE_MOD_CENTER)) / WideF32::splat(REV2_SHAPE_MOD_CENTER)
}

#[derive(Clone, Copy)]
struct RequestedParams {
    waveform: Waveform,
    method: BandlimitingMethod,
    frequency_hz: WideF32,
    shape: WideF32,
    slop: WideF32,
    enabled_mask: WideF32,
}

impl Default for RequestedParams {
    fn default() -> Self {
        Self {
            waveform: Waveform::Saw,
            method: BandlimitingMethod::Blep,
            frequency_hz: WideF32::ZERO,
            shape: WideF32::splat(REV2_SHAPE_MOD_CENTER),
            slop: WideF32::ZERO,
            enabled_mask: WideF32::splat(1.0),
        }
    }
}

struct AppliedParams {
    waveform: Waveform,
    method: BandlimitingMethod,
    intended_frequency_hz: WideF32,
    shape: WideF32,
    shape_offset: WideF32,
    morph_amount: WideF32,
    pulse_width: WideF32,
    slop: WideF32,
    enabled_mask: WideF32,
}

impl AppliedParams {
    fn new(params: RequestedParams) -> Self {
        let shape_offset = shape_mod_offset_lanes(params.shape);
        Self {
            waveform: params.waveform,
            method: params.method,
            intended_frequency_hz: params.frequency_hz,
            shape: params.shape,
            shape_offset,
            morph_amount: shape_offset.abs(),
            pulse_width: params.shape.clamp(
                WideF32::splat(MIN_PULSE_WIDTH),
                WideF32::splat(MAX_PULSE_WIDTH),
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
    use crate::math::testing::{lane0, mask_lane, mask_lane_active, splat};

    fn next_output(osc: &mut AnalogOscillator) -> WideF32 {
        let mut ctx = crate::create_render_context!();
        {
            osc.update_control(&mut ctx);
            osc.render_audio(&mut ctx).output
        }
    }

    #[test]
    fn requested_controls_wait_for_an_explicit_update() {
        let mut oscillator = AnalogOscillator::new(48_000.0);
        let mut reference = AnalogOscillator::new(48_000.0);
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
        assert_eq!(oscillator.render_audio(&mut ctx).output, WideF32::ZERO);
        assert_ne!(oscillator.phase, phase);
    }

    #[test]
    fn shape_preparation_does_not_reset_triangle_or_pitch_history() {
        let mut source = AnalogOscillator::new(48_000.0);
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
        let mut frequent = AnalogOscillator::new_engine_seeded(48_000.0, 71);
        let mut held = AnalogOscillator::new_engine_seeded(48_000.0, 71);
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
        let mut oscillator = AnalogOscillator::new(48_000.0);
        oscillator.set_bandlimiting_method(method);
        oscillator.set_waveform(waveform);
        oscillator.set_shape(0.383_838_4);
        oscillator.set_frequency(WideF32::splat(frequency));
        oscillator.set_phase(WideF32::splat(phase));
        next_output(&mut oscillator).to_array()[0]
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
                let mut transitioned = AnalogOscillator::new(48_000.0);
                transitioned.set_bandlimiting_method(method);
                transitioned.set_waveform(waveform);
                transitioned.set_shape(0.383_838_4);
                transitioned.set_frequency(WideF32::splat(OLD_FREQUENCY));
                transitioned.set_phase(WideF32::splat(phase));
                let mut ctx = crate::create_render_context!();
                transitioned.update_control(&mut ctx);
                transitioned.set_frequency(WideF32::splat(NEW_FREQUENCY));

                let first = next_output(&mut transitioned).to_array()[0];
                assert!(
                    (first - expected_old).abs() <= 2.0e-6,
                    "first {method:?} {waveform:?} transition sample changed correction: expected {expected_old}, got {first}"
                );
                let expected_phase =
                    wrap01(WideF32::splat(phase + NEW_FREQUENCY / 48_000.0)).to_array()[0];
                assert!(
                    (transitioned.phase.to_array()[0] - expected_phase).abs() <= f32::EPSILON,
                    "pitch phase should advance immediately at the new frequency"
                );
                assert_eq!(
                    transitioned.correction_transition_remaining,
                    [CORRECTION_TRANSITION_SAMPLES - 1; WideF32::LANES]
                );

                for _ in 1..CORRECTION_TRANSITION_SAMPLES {
                    next_output(&mut transitioned);
                }
                assert_eq!(
                    transitioned.correction_transition_remaining,
                    [0; WideF32::LANES]
                );
            }
        }
    }

    #[test]
    fn table_blep_support_boundary_always_transitions() {
        let mut oscillator = AnalogOscillator::new(48_000.0);
        oscillator.set_waveform(Waveform::Pulse);
        let mut ctx = crate::create_render_context!();
        oscillator.set_frequency(WideF32::splat(0.124_9 * 48_000.0));
        oscillator.update_control(&mut ctx);
        oscillator.set_frequency(WideF32::splat(0.125_1 * 48_000.0));
        oscillator.update_control(&mut ctx);

        assert_eq!(
            oscillator.correction_transition_remaining,
            [CORRECTION_TRANSITION_SAMPLES; WideF32::LANES]
        );
    }

    #[test]
    fn small_frequency_update_within_one_blep_tier_stays_on_fast_path() {
        let mut oscillator = AnalogOscillator::new(48_000.0);
        oscillator.set_waveform(Waveform::Pulse);
        let mut ctx = crate::create_render_context!();
        oscillator.set_frequency(WideF32::splat(0.10 * 48_000.0));
        oscillator.update_control(&mut ctx);
        oscillator.set_frequency(WideF32::splat(0.100_5 * 48_000.0));
        oscillator.update_control(&mut ctx);

        assert_eq!(
            oscillator.correction_transition_remaining,
            [0; WideF32::LANES]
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
        let mut normal = AnalogOscillator::new(48_000.0);
        let mut profiled = AnalogOscillator::new(48_000.0);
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
        let mut normal = AnalogOscillator::new(48_000.0);
        let mut profiled = AnalogOscillator::new(48_000.0);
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
            let mut osc = AnalogOscillator::new(100.0);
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
            let mut osc = AnalogOscillator::new(100.0);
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
        let mut osc = AnalogOscillator::new(100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(splat(1.0));
        let mut phase = splat(0.25);
        if WideF32::LANES > 1 {
            phase = phase.replace_lane(1, 0.75);
        }
        osc.set_phase(phase);

        osc.hard_sync_reset(mask_lane(0), splat(1.0));
        let out = next_output(&mut osc).to_array();

        assert!(
            out[0].abs() < 0.1,
            "reset lane should render from cycle start, got {}",
            out[0]
        );
        if WideF32::LANES > 1 {
            assert!(
                (out[1] - out[0]).abs() > 0.1,
                "non-reset lane should keep its previous phase"
            );
        }
    }

    #[test]
    fn saw_phase_zero_is_corrected() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(440.0));
        let out = next_output(&mut osc);
        let arr = out.to_array();
        assert!(
            arr[0].abs() < 0.1,
            "saw at phi=0 should be corrected to ~0, got {}",
            arr[0]
        );
    }

    #[test]
    fn saw_mid_cycle_near_zero() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(1.0));
        for _ in 0..22050 {
            next_output(&mut osc);
        }
        let out = next_output(&mut osc);
        let arr = out.to_array();
        assert!(
            (arr[0] - 0.0).abs() < 0.02,
            "mid-cycle saw should be near 0, got {}",
            arr[0]
        );
    }

    #[test]
    fn triangle_peak() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(WideF32::splat(1.0));
        for _ in 0..22050 {
            next_output(&mut osc);
        }
        let out = next_output(&mut osc);
        let arr = out.to_array();
        assert!(
            arr[0] > 0.95,
            "triangle should peak near 1.0 at φ=0.5, got {}",
            arr[0]
        );
    }

    #[test]
    fn triangle_zero_crossing() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(WideF32::splat(1.0));
        for _ in 0..11025 {
            next_output(&mut osc);
        }
        let out = next_output(&mut osc);
        let arr = out.to_array();
        assert!(
            arr[0].abs() < 0.02,
            "triangle should cross 0 at φ=0.25, got {}",
            arr[0]
        );
    }

    #[test]
    fn polyblamp_triangle_smooths_corners_below_overlap_limit() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(WideF32::splat(4410.0));

        osc.set_phase(WideF32::ZERO);
        let valley = next_output(&mut osc).to_array()[0];
        assert!(
            valley > -0.95,
            "PolyBLAMP should raise the sharp triangle valley, got {valley}"
        );

        osc.set_phase(WideF32::splat(0.5));
        let peak = next_output(&mut osc).to_array()[0];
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
            let mut osc = AnalogOscillator::new(44100.0);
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
        let mut osc = AnalogOscillator::new(100.0);
        osc.set_waveform(Waveform::Triangle);
        osc.set_frequency(WideF32::splat(30.0));

        osc.set_phase(WideF32::ZERO);
        let valley = next_output(&mut osc).to_array()[0];
        assert!(
            (valley + 1.0).abs() < 1e-6,
            "above the overlap limit the valley should stay naive, got {valley}"
        );

        osc.set_phase(WideF32::splat(0.5));
        let peak = next_output(&mut osc).to_array()[0];
        assert!(
            (peak - 1.0).abs() < 1e-6,
            "above the overlap limit the peak should stay naive, got {peak}"
        );
    }

    #[test]
    fn bandlimiting_method_selects_triangle_bandlimiting_path() {
        let mut polyblep = AnalogOscillator::new(44100.0);
        polyblep.set_waveform(Waveform::Triangle);
        polyblep.set_bandlimiting_method(BandlimitingMethod::PolyBlep);
        polyblep.set_frequency(WideF32::splat(4410.0));
        polyblep.set_phase(WideF32::ZERO);

        let mut polyblamp = AnalogOscillator::new(44100.0);
        polyblamp.set_waveform(Waveform::Triangle);
        polyblamp.set_bandlimiting_method(BandlimitingMethod::Blep);
        polyblamp.set_frequency(WideF32::splat(4410.0));
        polyblamp.set_phase(WideF32::ZERO);

        let polyblep_sample = next_output(&mut polyblep).to_array()[0];
        let polyblamp_sample = next_output(&mut polyblamp).to_array()[0];

        assert!(
            (polyblep_sample - polyblamp_sample).abs() > 0.001,
            "BandlimitingMethod should select distinct triangle paths, got {polyblep_sample} and {polyblamp_sample}"
        );
    }

    #[test]
    fn polyblep_integrated_triangle_stays_finite_and_bounded() {
        for frequency in [110.0, 440.0, 1760.0, 7040.0] {
            let mut osc = AnalogOscillator::new(44100.0);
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
            let mut osc = AnalogOscillator::new(44100.0);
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
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(0.5);
        osc.set_frequency(WideF32::splat(440.0));
        let out1 = next_output(&mut osc);
        let arr1 = out1.to_array();
        assert!(
            arr1[0].abs() < 0.1,
            "pulse at phi=0 should be ~0, got {}",
            arr1[0]
        );

        for _ in 0..(44100 / 440 / 8) as usize {
            next_output(&mut osc);
        }
        let out_low = next_output(&mut osc);
        let arr_low = out_low.to_array();
        assert!(
            arr_low[0] < -0.9,
            "pulse low should be near -1, got {}",
            arr_low[0]
        );
    }

    #[test]
    fn waveshape_modulation_on_saw() {
        let mut center = AnalogOscillator::new(44100.0);
        center.set_waveform(Waveform::Saw);
        center.set_shape(0.5);
        center.set_frequency(WideF32::splat(440.0));

        let mut morphed = AnalogOscillator::new(44100.0);
        morphed.set_waveform(Waveform::Saw);
        morphed.set_shape(0.0);
        morphed.set_frequency(WideF32::splat(440.0));

        let mut max_diff = 0.0f32;
        for _ in 0..200 {
            let a = next_output(&mut center).to_array()[0];
            let b = next_output(&mut morphed).to_array()[0];
            max_diff = max_diff.max((a - b).abs());
        }

        assert!(
            max_diff > 0.001,
            "shape away from center should change saw output, max_diff={max_diff}"
        );
    }

    #[test]
    fn uniform_input_keeps_all_lanes_equal() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(splat(440.0));

        let out = next_output(&mut osc).to_array();
        for lane in 1..WideF32::LANES {
            assert!(
                (out[0] - out[lane]).abs() < 1e-6,
                "lane {lane} diverged from lane 0 with uniform input"
            );
        }
    }

    #[test]
    fn phase_wraps_correctly() {
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(440.0));

        for _ in 0..100000 {
            let out = next_output(&mut osc);
            let arr = out.to_array();
            for &v in &arr {
                assert!((-1.02..=1.02).contains(&v), "output out of range: {v}");
            }
        }
    }

    #[test]
    fn phase_input_wraps_without_remainder_edge_cases() {
        let mut osc = AnalogOscillator::new(44100.0);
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
        let mut osc = AnalogOscillator::new(44100.0);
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
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(440.0));
        osc.set_enabled(false);

        let muted = next_output(&mut osc).to_array()[0];
        assert_eq!(muted, 0.0);

        osc.set_enabled(true);
        let audible = next_output(&mut osc).to_array()[0];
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

        let mut osc = AnalogOscillator::new(sr);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(freq));

        let mut min_val = f32::MAX;
        let mut max_val = f32::MIN;

        for _ in 0..period_samples + 10 {
            let val = next_output(&mut osc).to_array()[0];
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

        let mut osc = AnalogOscillator::new(sr);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(freq));

        let mut prev = 0.0;
        let mut max_jump = 0.0f32;
        for _ in 0..300 {
            let val = next_output(&mut osc).to_array()[0];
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

        let mut osc = AnalogOscillator::new(sr);
        osc.set_waveform(Waveform::Saw);
        osc.set_frequency(WideF32::splat(freq));

        let mut samples = [0.0f32; 300];
        for sample in &mut samples {
            *sample = next_output(&mut osc).to_array()[0];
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
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Saw);
        osc.set_bandlimiting_method(BandlimitingMethod::Blep);
        osc.set_frequency(WideF32::splat(440.0));

        osc.set_phase(WideF32::splat(0.999));
        let out = next_output(&mut osc).to_array()[0];
        assert!(
            out < 0.6,
            "left-edge BLEP should pull down before wrap, got {out}"
        );
    }

    #[test]
    fn polyblep_pulse_smooth_edges() {
        let sr = 44100.0;
        let freq = 55.0;

        let mut osc = AnalogOscillator::new(sr);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(0.5);
        osc.set_frequency(WideF32::splat(freq));

        let mut prev = next_output(&mut osc).to_array()[0];
        let mut max_jump = 0.0f32;
        for _ in 0..3000 {
            let val = next_output(&mut osc).to_array()[0];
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

        let mut osc = AnalogOscillator::new(sr);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(0.5);
        osc.set_frequency(WideF32::splat(freq));

        let period = (1.0 / dt) as usize;
        let mut samples = [0.0f32; 128];
        for sample in &mut samples[..period + 10] {
            *sample = next_output(&mut osc).to_array()[0];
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
            let mut osc = AnalogOscillator::new(sr);
            osc.set_waveform(Waveform::Pulse);
            osc.set_shape(shape);
            osc.set_frequency(WideF32::splat(freq));

            let mut positive = 0usize;
            let mut peak = 0.0f32;
            for _ in 0..period {
                let sample = next_output(&mut osc).to_array()[0];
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
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Pulse);
        osc.set_shape(1.0);
        osc.set_phase(WideF32::splat(0.123));
        osc.set_frequency(WideF32::splat(220.0));

        let sr = 44100.0f32;
        let freq = 220.0f32;
        let period = (sr / freq).round() as usize;

        let mut positive = 0usize;
        let mut peak = 0.0f32;
        for _ in 0..period {
            let sample = next_output(&mut osc).to_array()[0];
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
        let lanes = WideF32::new(core::array::from_fn(|lane| shapes[lane % shapes.len()]));
        let offsets = shape_mod_offset_lanes(lanes).to_array();

        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_shape_lanes(lanes);
        let mut ctx = crate::create_render_context!();
        osc.update_control(&mut ctx);
        let widths = osc.pulse_blep.width().to_array();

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
        let mut osc = AnalogOscillator::new(44100.0);
        osc.set_waveform(Waveform::Pulse);
        osc.set_frequency(WideF32::splat(110.0));
        osc.set_shape_lanes(WideF32::new(core::array::from_fn(|lane| {
            if lane == 0 { 0.5 } else { 0.9 }
        })));

        let period = (44100.0f32 / 110.0).round() as usize;
        let mut positive = [0usize; WideF32::LANES];
        for _ in 0..period {
            for (lane, sample) in next_output(&mut osc).to_array().into_iter().enumerate() {
                positive[lane] += usize::from(sample > 0.0);
            }
        }

        assert!(
            positive[1] > positive[0] + period / 10,
            "lane 1 should have a wider pulse than lane 0, got {positive:?} over {period}"
        );
    }

    #[test]
    fn slop_depth_and_state_are_per_lane() {
        if WideF32::LANES < 2 {
            return;
        }
        let mut slop = OscSlopState::new();
        slop.set_amount_lanes(WideF32::new(core::array::from_fn(|lane| {
            if lane == 0 { 0.0 } else { 1.0 }
        })));
        for lane in 0..WideF32::LANES {
            slop.trigger_lane(lane);
        }
        for _ in 0..4_800 {
            slop.advance(48_000.0);
        }

        let ratios = slop.frequency_ratio().to_array();
        assert_eq!(ratios[0], 1.0);
        assert!(ratios[1] != 1.0, "lane 1 ratio {}", ratios[1]);
    }

    #[test]
    fn slop_seed_salt_decorrelates_detune() {
        let mut first = OscSlopState::new_seeded(0);
        let mut second = OscSlopState::new_seeded(1);
        for slop in [&mut first, &mut second] {
            slop.set_amount_lanes(WideF32::splat(1.0));
            for lane in 0..WideF32::LANES {
                slop.trigger_lane(lane);
            }
        }

        assert!(first.frequency_ratio() != second.frequency_ratio());
    }

    fn polyblamp2_triangle_reference(phi: WideF32, dt: WideF32) -> WideF32 {
        let zero = WideF32::ZERO;
        let slope_jump = WideF32::splat(8.0);
        let naive = naive_triangle(phi);
        let active = dt.simd_gt(zero) & dt.simd_lt(WideF32::splat(MAX_POLYBLAMP2_PHASE_INC));

        active.blend(
            naive + slope_jump * polyblamp2_corner_reference(phi, dt)
                - slope_jump * polyblamp2_corner_reference(wrap01(phi - WideF32::splat(0.5)), dt),
            naive,
        )
    }

    fn polyblamp2_corner_reference(phase_from_corner: WideF32, dt: WideF32) -> WideF32 {
        let zero = WideF32::ZERO;
        let one = WideF32::splat(1.0);
        let third = WideF32::splat(1.0 / 3.0);
        let safe_dt = dt.max(WideF32::splat(MIN_POLYBLAMP2_PHASE_INC));
        let right_t = one - phase_from_corner / safe_dt;
        let right = right_t * right_t * right_t * safe_dt * third;
        let left_t = one - (one - phase_from_corner) / safe_dt;
        let left = left_t * left_t * left_t * safe_dt * third;

        phase_from_corner
            .simd_lt(dt)
            .blend(right, phase_from_corner.simd_gt(one - dt).blend(left, zero))
    }
}
