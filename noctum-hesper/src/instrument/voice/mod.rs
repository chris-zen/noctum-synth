//! The Rev2 voice signal chain, one block of voices at a time.
//!
//! [`LayerEngine`](crate::instrument::LayerEngine) owns the voice pool and
//! note assignment. Each allocated [`VoiceBlock`] is a [`VoiceDriver`]
//! (oscillators, envelopes, LFOs, modulation) feeding a [`ShaperStage`] (filter,
//! VCA, pan). Builds that drive the filter and VCA with real circuits keep the
//! [`VoiceDriver`] and send [`ShaperControls`] to them instead of using the
//! stage.

mod amplifier;
mod aux_env;
mod envelopes;
mod filter;
mod keyboard_pitch;
mod lfo;
mod modulation;
mod pan;
mod param_mod;
mod shaper_control;
mod shaper_stage;
mod source;

pub use shaper_stage::{ShaperControls, ShaperStage};

use core::ops::{Deref, DerefMut};
use noctum_placement::{audio_rate, control_rate};

use noctum_core::{
    dsp::{
        DEFAULT_PARAMETER_SMOOTHING_SECONDS, FilterOversampling, FilterType, LfoWaveform,
        parameter_smoother::WideParameterSmoother,
    },
    math::F32,
    profiling::{RenderContext, RenderStage},
    sequencer::{MAX_ROWS, RowValues},
    tempo::{ClockDivision, DEFAULT_TEMPO_BPM, LfoSyncDivision},
    voice::{
        BLOCK_REGISTERS, IdleAdvance, NoteGlide, NoteStart, PoolBlock, RenderBlock, UnisonLanes,
        VOICES_PER_BLOCK, VoiceLanes, VoiceSum, VoicesArrayOf, VoicesVecF32,
        lanes::{self, Lanes},
    },
};

use crate::instrument::{
    AmpParam, AuxEnvParam, EffectModulation, EnvId, EnvParam, GlideMode, LayerParam, LfoParam,
    ModSource, ParamId, VoiceParam,
    patch::{LFO_COUNT, LayerPatch, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, PanModMode},
};
use aux_env::AuxEnv;
use envelopes::VoiceEnvelopes;
#[cfg(test)]
use filter::FilterControl;
use keyboard_pitch::KeyboardPitch;
use lfo::Lfo;
use modulation::{ModSignalContext, OscFreqPitchScale, RouteStage};
#[cfg(test)]
use pan::Pan;
use param_mod::{
    EnvelopeTimeTarget, ParamBases, ParamModulation, PreviousParamSignals, ResolvedParams,
    is_modulatable_param,
};
use shaper_control::{ShaperController, ShaperSignals};
use shaper_stage::ShaperTerms;

pub use keyboard_pitch::glide_seconds;
pub use modulation::PatchModulation;
#[cfg(feature = "engine-analog")]
pub use source::AnalogEngine;
#[cfg(feature = "engine-analog-fast")]
pub use source::AnalogFastEngine;
#[cfg(feature = "engine-measured")]
pub use source::MeasuredEngine;
pub use source::{
    HesperEngine, HesperParam, OscParam, OscSlot, OscillatorModulation, OscillatorParams,
    OscillatorPreview, SourceEngine, SourceEngineKind, SourceEngineSlot, SourceOutput, SourceParam,
};

const LFO_CUTOFF_DEPTH_SEMITONES: f32 = 127.0;
const LFO_RATE_MOD_OCTAVES: f32 = 4.0;
/// Note Number as a mod source is `note / 128`, so that Rev2 amount 256 into
/// Osc Frequency follows the keyboard exactly (forum topic 3203).
const NOTE_NUMBER_MOD_SPAN: f32 = 128.0;
/// Random roles 0 and 1 are the oscillators, 2 the noise; the LFOs follow.
const LFO_SEED_ROLE_BASE: usize = 8;
/// Short smooth release used before replacing an audible voice (SynthLab precedent).
const VOICE_STEAL_SHUTDOWN_SECONDS: f32 = 0.005;

/// Provisional Rev2-16 physical-voice pan pattern.
///
/// Sequential documents a deterministic alternating pattern whose voices move
/// progressively toward center. These coefficients are isolated so measured
/// hardware values can replace the estimate without changing pan semantics.
pub const REV2_VOICE_PAN_POSITIONS: [f32; 16] = [
    1.0, -1.0, 0.875, -0.875, 0.75, -0.75, 0.625, -0.625, 0.5, -0.5, 0.375, -0.375, 0.25, -0.25,
    0.125, -0.125,
];

/// Real-time performance controls sampled once per control tick.
///
/// Controllers are normalized for the modulation matrix.
#[derive(Clone, Copy)]
pub struct PerformanceModulation<'a> {
    /// Pitch bend in `-1.0..=1.0`, scaled by the patch bend range in semitones.
    pub pitch_bend: f32,
    /// Modulation wheel in `0.0..=1.0`.
    pub mod_wheel: f32,
    /// Channel aftertouch / pressure in `0.0..=1.0`.
    pub pressure: f32,
    /// Breath controller in `0.0..=1.0`.
    pub breath: f32,
    /// Foot pedal in `0.0..=1.0`.
    pub foot: f32,
    /// Expression pedal in `0.0..=1.0`.
    pub expression: f32,
    /// Values of the pattern's rows.
    pub rows: &'a RowValues,
}

impl Default for PerformanceModulation<'_> {
    fn default() -> Self {
        Self {
            pitch_bend: 0.0,
            mod_wheel: 0.0,
            pressure: 0.0,
            breath: 0.0,
            foot: 0.0,
            expression: 0.0,
            rows: &[0.0; MAX_ROWS],
        }
    }
}

/// What a layer gives its voice blocks at each frame.
#[derive(Clone, Copy)]
pub struct VoiceControl<'a> {
    pub performance: PerformanceModulation<'a>,
    pub modulation: &'a PatchModulation,
}

/// Four-lane voice: a [`VoiceDriver`] feeding a [`ShaperStage`].
///
/// Deref targets the driver so note and parameter APIs are available
/// directly. Builds that drive the filter and VCA with real circuits use
/// [`VoiceDriver`] with [`VoiceDriver::shaper_controls`] instead.
pub struct VoiceBlock {
    pub(crate) driver: VoiceDriver,
    stage: ShaperStage,
}

impl VoiceBlock {
    /// Creates a block at `sample_rate` with default LFO seeding.
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    /// Creates a block whose LFO RNG salt depends on `block_index`.
    ///
    /// Out of line, so that its temporaries are not in the caller's frame.
    #[inline(never)]
    pub(crate) fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        Self {
            driver: VoiceDriver::new_seeded(sample_rate, block_index),
            stage: ShaperStage::new(sample_rate),
        }
    }

    /// Runs one control update when due, then renders a stereo sample.
    // One copy for the sounding and the warm idle frames: inlined into both, it
    // would call `process_stage` out of line, which costs about 2% on a
    // Cortex-A53.
    #[cfg_attr(feature = "render-phases", inline(never))]
    pub fn next(
        &mut self,
        performance: PerformanceModulation,
        modulation: &PatchModulation,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        let osc = self.driver.next_source(performance, modulation, ctx);
        self.process_stage(&osc, ctx)
    }

    /// Renders a stereo sample from the held control state without re-evaluating
    /// modulation.
    pub fn render(&mut self, ctx: &mut RenderContext<'_>) -> (f32, f32) {
        let osc = self.driver.render_source(ctx);
        self.process_stage(&osc, ctx)
    }

    /// Sets filter oversampling on the shaper stage.
    pub fn set_filter_oversampling(&mut self, oversampling: FilterOversampling) {
        self.stage.set_oversampling(oversampling);
    }

    /// Lets the shaper stage's two-pole filter self-oscillate.
    pub fn set_two_pole_self_oscillation(&mut self, enabled: bool) {
        self.stage.set_two_pole_self_oscillation(enabled);
    }

    /// Adds the post-filter saturation to the shaper stage's filter.
    pub fn set_output_saturation(&mut self, enabled: bool) {
        self.stage.set_output_saturation(enabled);
    }

    /// Selects the filter model used by the shaper stage.
    pub fn set_filter_type(&mut self, filter_type: FilterType) {
        self.stage.set_filter_type(filter_type);
    }

    /// Sets the filter pole count on the shaper stage.
    pub fn set_filter_poles(&mut self, poles: u8) {
        self.stage.set_poles(poles);
    }

    /// Routes a parameter to the shaper stage when applicable, else the driver.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        if !self.stage.set_param(id, value) {
            self.driver.set_param(id, value);
        }
    }

    /// Applies layer patch state to both the driver and the shaper stage.
    pub(crate) fn apply_voice_patch(&mut self, patch: &LayerPatch) {
        self.driver.apply_voice_patch(patch);
        self.stage.set_poles(patch.filter.poles);
    }

    #[audio_rate]
    fn process_stage(&mut self, osc: &SourceOutput, ctx: &mut RenderContext<'_>) -> (f32, f32) {
        noctum_core::profiler_begin!(ctx, RenderStage::Filter);
        let stereo = self.stage.process(osc, self.driver.shaper_drive());
        noctum_core::profiler_end!(ctx, RenderStage::Filter);
        stereo
    }
}

/// What the shared render loops need to run this block.
impl RenderBlock for VoiceBlock {
    type Control<'a> = VoiceControl<'a>;
    /// The effect modulation of the last control update.
    type Sum = EffectModulation;

    #[inline(always)]
    fn render_frame(
        &mut self,
        control: VoiceControl<'_>,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        self.next(control.performance, control.modulation, ctx)
    }

    fn advance_idle(
        &mut self,
        mode: IdleAdvance,
        control: VoiceControl<'_>,
        ctx: &mut RenderContext<'_>,
    ) {
        let VoiceControl {
            performance,
            modulation,
        } = control;
        match mode {
            IdleAdvance::Cold => self.driver.advance_idle(mode, performance, modulation, ctx),
            IdleAdvance::Warm => {
                let _ = self.next(performance, modulation, ctx);
            }
        }
    }

    fn voice_sum(&self) -> (EffectModulation, usize) {
        self.driver.effect_modulation()
    }
}

/// What the shared voice pool needs to build and set up this block.
impl PoolBlock for VoiceBlock {
    fn new_in_pool(sample_rate: f32, block_index: usize) -> Self {
        Self::new_seeded(sample_rate, block_index)
    }

    // Out of line, so that the patch leaves the stack before anything else runs.
    #[inline(never)]
    fn load_default_sound(&mut self) {
        self.apply_voice_patch(&LayerPatch::default());
        self.refresh_lfo_engines();
    }

    fn set_control_rate(&mut self, control_rate: f32) {
        self.driver.set_control_rate(control_rate);
    }

    fn set_pan_positions(&mut self, positions: VoicesArrayOf<f32>) {
        self.driver.set_pan_positions(positions);
    }
}

/// What the shared voice allocator needs to play notes on this block.
impl VoiceLanes for VoiceBlock {
    fn active_note(&self, lane: usize) -> Option<u8> {
        self.driver.active_note(lane)
    }

    fn is_silent(&self, lane: usize) -> bool {
        self.driver.is_lane_silent(lane)
    }

    fn is_released(&self, lane: usize) -> bool {
        self.driver.is_lane_released(lane)
    }

    fn has_pending(&self, lane: usize) -> bool {
        self.driver.has_pending_note(lane)
    }

    fn start(&mut self, lane: usize, note: NoteStart) {
        let tuning = [note.tuning_cents; VOICES_PER_BLOCK];
        self.driver.note_on_tuned_with_glide(
            lane,
            note.note,
            note.velocity,
            note.key_press,
            tuning,
            note.glide,
        );
    }

    fn retrigger(&mut self, lane: usize, note: NoteStart) {
        let tuning = [note.tuning_cents; VOICES_PER_BLOCK];
        self.driver.retrigger_sounding_with_glide(
            lane,
            note.note,
            note.velocity,
            note.key_press,
            tuning,
            note.glide.enabled,
        );
    }

    fn steal(&mut self, lane: usize, note: NoteStart) {
        let tuning = [note.tuning_cents; VOICES_PER_BLOCK];
        self.driver.schedule_note_on_tuned_with_glide(
            lane,
            note.note,
            note.velocity,
            note.key_press,
            tuning,
            note.glide,
        );
    }

    fn release(&mut self, lane: usize) {
        self.driver.note_off_lane(lane);
    }

    fn release_all(&mut self) {
        self.driver.all_notes_off();
    }
}

/// What the shared unison stack needs to play notes on this block.
impl UnisonLanes for VoiceBlock {
    fn retune(&mut self, lane: usize, note: u8, velocity: f32, tuning_cents: f32, glide: bool) {
        let tuning = [tuning_cents; VOICES_PER_BLOCK];
        self.driver.retune_lane(lane, note, velocity, tuning, glide);
    }

    fn set_tuning_cents(&mut self, tuning_cents: VoicesArrayOf<f32>) {
        self.driver.set_tuning_cents(tuning_cents);
    }
}

impl Deref for VoiceBlock {
    type Target = VoiceDriver;

    fn deref(&self) -> &VoiceDriver {
        &self.driver
    }
}

impl DerefMut for VoiceBlock {
    fn deref_mut(&mut self) -> &mut VoiceDriver {
        &mut self.driver
    }
}

/// Four-lane voice driver: oscillators, modulation, and shaper controls.
///
/// Each lane can hold a separate note. Envelopes, LFOs, and the modulation matrix
/// run at the control rate; oscillators render every sample from the held control-rate terms.
/// [`Self::shaper_controls`] exposes the filter/VCA/pan values that real
/// filter and VCA circuits would consume.
pub struct VoiceDriver {
    lanes: Lanes,
    pub(crate) source: SourceEngineSlot,
    pitch: KeyboardPitch,
    envelopes: VoiceEnvelopes,
    shaper: ShaperController,
    aux: AuxEnv,
    aux_amount: WideParameterSmoother<BLOCK_REGISTERS>,
    lfos: [Lfo; LFO_COUNT],
    last_effect_modulation: EffectModulation,
    last_effect_lanes: usize,
    pitch_bend_range: f32,
    tempo_bpm: f32,
    clock_division: ClockDivision,

    param_bases: ParamBases,
    applied_params: ResolvedParams,
    param_modulation_active: bool,
    last_param_signals: PreviousParamSignals,
    #[cfg(test)]
    envelope_time_writes: u32,

    sample_rate: f32,
    control_rate: f32,
    control_stale: bool,
}

impl VoiceDriver {
    /// Creates a voice at `sample_rate` with default LFO seeding.
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    /// Creates a voice whose LFO RNG salt depends on `block_index`.
    pub(crate) fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        Self {
            lanes: Lanes::new(sample_rate),
            source: SourceEngineSlot::new_seeded(sample_rate, block_index),
            pitch: KeyboardPitch::new(sample_rate),
            envelopes: VoiceEnvelopes::new(sample_rate),
            shaper: ShaperController::new(sample_rate),
            aux: AuxEnv::new(sample_rate),
            aux_amount: WideParameterSmoother::new(
                0.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            lfos: core::array::from_fn(|index| {
                Lfo::new_seeded(
                    sample_rate,
                    block_index * VOICES_PER_BLOCK,
                    LFO_SEED_ROLE_BASE + index,
                )
            }),
            last_effect_modulation: EffectModulation::default(),
            last_effect_lanes: 0,
            pitch_bend_range: 0.0,
            tempo_bpm: DEFAULT_TEMPO_BPM,
            clock_division: ClockDivision::default(),
            param_bases: ParamBases::default(),
            applied_params: ParamBases::default().resolved(),
            param_modulation_active: false,
            last_param_signals: PreviousParamSignals::default(),
            #[cfg(test)]
            envelope_time_writes: 0,
            sample_rate,
            control_rate: sample_rate,
            control_stale: true,
        }
    }

    /// Sets how often [`VoiceBlock::next`] runs modulation, in updates per second.
    ///
    /// Envelope, LFO, glide, and smoothing times stay in seconds.
    pub fn set_control_rate(&mut self, control_rate: f32) {
        let control_rate = control_rate.clamp(1.0, self.sample_rate);
        self.control_rate = control_rate;
        self.lanes.set_control_rate(control_rate);
        self.envelopes.set_control_rate(control_rate);
        self.shaper.set_control_rate(control_rate);
        self.aux.set_control_rate(control_rate);
        self.aux_amount.set_sample_rate(control_rate);
        for lfo in &mut self.lfos {
            lfo.set_control_rate(control_rate);
        }
        self.pitch.set_control_rate(control_rate);
        self.sync_keyboard_pitch();
        self.control_stale = true;
    }

    /// Filter, VCA, and pan controls as of the last control update.
    pub fn shaper_controls(&self) -> ShaperControls {
        self.shaper.controls()
    }

    /// Exact control-rate terms applied to every audio sample.
    pub(crate) fn shaper_drive(&self) -> &ShaperTerms {
        self.shaper.terms()
    }

    /// Recomputes LFO engine rates after tempo or clock-division changes.
    pub(crate) fn refresh_lfo_engines(&mut self) {
        for lfo in &mut self.lfos {
            let depth = lfo.base_depth();
            lfo.refresh_engine_rate(self.tempo_bpm, self.clock_division);
            lfo.apply_engine_depth(VoicesVecF32::splat(depth));
        }
    }

    fn sync_keyboard_pitch(&mut self) {
        self.source.set_keyboard_pitch(self.pitch.semitones());
    }

    fn lifecycle_shutdown_samples(&self) -> u32 {
        (F32(self.control_rate * VOICE_STEAL_SHUTDOWN_SECONDS)
            .round()
            .as_f32() as u32)
            .max(1)
    }

    /// Triggers a note on `lane` with zero fine tuning.
    pub fn note_on(&mut self, lane: usize, note: u8, velocity: f32, reset_key_synced_lfos: bool) {
        self.note_on_tuned(
            lane,
            note,
            velocity,
            reset_key_synced_lfos,
            [0.0; VOICES_PER_BLOCK],
        );
    }

    /// Triggers a note using per-lane unison fine tuning in cents.
    pub(crate) fn note_on_tuned(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        reset_key_synced_lfos: bool,
        tuning_cents: VoicesArrayOf<f32>,
    ) {
        self.note_on_tuned_with_glide(
            lane,
            note,
            velocity,
            reset_key_synced_lfos,
            tuning_cents,
            NoteGlide::default(),
        );
    }

    /// Triggers envelopes and oscillators, optionally gliding into the new pitch.
    pub(crate) fn note_on_tuned_with_glide(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        reset_key_synced_lfos: bool,
        tuning_cents: VoicesArrayOf<f32>,
        glide: NoteGlide,
    ) {
        self.lanes.activate_lifecycle_lane(
            lane,
            self.shaper.amplifier.initial_level(),
            self.lifecycle_shutdown_samples(),
        );
        self.lanes
            .begin_note_on(lane, note, velocity, tuning_cents[lane]);
        self.envelopes.trigger_lane(lane);
        self.aux.trigger_lane(lane);

        if reset_key_synced_lfos {
            self.reset_key_synced_lfos(lane);
        }
        let semitones = self.lanes.note_semitones();
        let start = glide
            .start_note
            .map(|start| f32::from(start) + tuning_cents[lane] / 100.0);
        self.pitch.note_on(lane, semitones, start, glide.enabled);
        self.source.trigger_note(lane, self.pitch.semitones());
    }

    /// Retriggers envelopes on a sounding lane and retunes with optional glide.
    pub(crate) fn retrigger_sounding_with_glide(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        reset_key_synced_lfos: bool,
        tuning_cents: VoicesArrayOf<f32>,
        should_glide: bool,
    ) {
        self.lanes.activate_lifecycle_lane(
            lane,
            self.shaper.amplifier.initial_level(),
            self.lifecycle_shutdown_samples(),
        );
        self.lanes
            .begin_note_on(lane, note, velocity, tuning_cents[lane]);
        self.envelopes.trigger_lane(lane);
        self.aux.trigger_lane(lane);
        if reset_key_synced_lfos {
            self.reset_key_synced_lfos(lane);
        }
        self.pitch
            .retune(lane, self.lanes.note_semitones(), should_glide);
        self.sync_keyboard_pitch();
    }

    /// Changes a sounding lane's pitch and velocity without retriggering its DSP state.
    pub(crate) fn retune_lane(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        tuning_cents: VoicesArrayOf<f32>,
        should_glide: bool,
    ) {
        if self
            .lanes
            .update_pending_lane(lane, note, velocity, tuning_cents[lane], should_glide)
        {
            return;
        }
        self.lanes
            .update_sounding_lane(lane, note, velocity, tuning_cents[lane]);
        self.pitch
            .retune(lane, self.lanes.note_semitones(), should_glide);
        self.sync_keyboard_pitch();
    }

    /// Updates per-lane fine tuning without resetting glide ramps in progress.
    pub(crate) fn set_tuning_cents(&mut self, tuning_cents: VoicesArrayOf<f32>) {
        self.lanes.set_tuning_cents_array(tuning_cents);
        self.pitch
            .retune_preserving_glide(self.lanes.note_semitones());
        self.sync_keyboard_pitch();
    }

    #[cfg(test)]
    pub(crate) fn schedule_note_on(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        reset_key_synced_lfos: bool,
    ) {
        self.schedule_note_on_tuned_with_glide(
            lane,
            note,
            velocity,
            reset_key_synced_lfos,
            [0.0; VOICES_PER_BLOCK],
            NoteGlide::default(),
        );
    }

    /// Queues a note after a short voice-steal shutdown of the current lane.
    ///
    /// If a shutdown is already in progress, only the pending note is replaced.
    pub(crate) fn schedule_note_on_tuned_with_glide(
        &mut self,
        lane: usize,
        note: u8,
        velocity: f32,
        reset_key_synced_lfos: bool,
        tuning_cents: VoicesArrayOf<f32>,
        glide: NoteGlide,
    ) {
        let shutdown_in_progress = self.lanes.has_pending(lane);
        self.lanes.set_pending(
            lane,
            lanes::PendingNote {
                note,
                velocity,
                reset_key_synced_lfos,
                glide,
            },
            tuning_cents[lane],
        );
        if shutdown_in_progress {
            return;
        }
        self.lanes.release_gate(lane);
        self.lanes
            .fade_out_lifecycle_lane(lane, self.lifecycle_shutdown_samples());
        self.envelopes
            .amp
            .shutdown_lane(lane, VOICE_STEAL_SHUTDOWN_SECONDS);
        self.envelopes.filter.release_lane(lane);
        self.aux.release_lane(lane);
    }

    /// Releases every lane currently sounding or pending `note`.
    pub fn note_off(&mut self, note: u8) {
        for lane in 0..VOICES_PER_BLOCK {
            if self.active_note(lane) == Some(note) {
                self.note_off_lane(lane);
            }
        }
    }

    /// Releases one lane: clears pending, closes the gate, and starts envelope releases.
    pub fn note_off_lane(&mut self, lane: usize) {
        self.lanes.clear_pending(lane);
        self.lanes.release_gate(lane);
        self.envelopes.release_lane(lane);
        self.aux.release_lane(lane);
    }

    /// Releases every lane without waiting for note matching.
    pub fn all_notes_off(&mut self) {
        self.lanes.clear_all_pending();
        self.lanes.release_all_gates();
        self.envelopes.release_all();
        self.aux.release_all();
    }

    /// Updates control when due, then renders one oscillator sample.
    pub fn next_source(
        &mut self,
        performance: PerformanceModulation,
        modulation: &PatchModulation,
        ctx: &mut RenderContext<'_>,
    ) -> SourceOutput {
        if self.control_stale || ctx.control_tick() {
            self.update_control(performance, modulation, ctx);
        }
        self.render_source(ctx)
    }

    /// Evaluates envelopes, LFOs, and modulation routing, then resolves the shaper controls.
    ///
    /// Runs once per control tick; [`VoiceBlock::render`] holds the result between ticks.
    #[control_rate]
    pub fn update_control(
        &mut self,
        performance: PerformanceModulation,
        modulation: &PatchModulation,
        ctx: &mut RenderContext<'_>,
    ) {
        self.control_stale = false;
        self.lanes.advance_ages();
        self.start_pending_notes();
        self.lanes.smooth_velocities();
        noctum_core::profiler_begin!(ctx, RenderStage::EnvelopesAndModulation);
        let velocities = self.lanes.velocities();
        let plan = modulation.plan();
        let evaluated_param;
        let effective_amounts;
        let (param_mod, matrix_amounts): (
            &ParamModulation,
            &[VoicesVecF32; MOD_MATRIX_FREE_SLOT_COUNT],
        ) = if plan.has_param_routes() {
            let param_context = ModSignalContext {
                performance,
                velocities,
                filter_env: self.last_param_signals.filter_env,
                amp_env: self.last_param_signals.amp_env,
                aux_env: self.last_param_signals.aux_env,
                aux_signal: self.last_param_signals.aux_signal,
            };
            let (param, amounts) = self.evaluate_param_routes(modulation, param_context);
            self.apply_param_modulation(&param);
            self.param_modulation_active = true;
            evaluated_param = param;
            effective_amounts = amounts;
            (&evaluated_param, &effective_amounts)
        } else {
            if self.param_modulation_active {
                self.apply_param_modulation(&ParamModulation::NONE);
                self.param_modulation_active = false;
            }
            (&ParamModulation::NONE, &plan.matrix_amounts)
        };

        noctum_core::profiler_begin!(ctx, RenderStage::EnvelopeAdvance);
        let aux_amount = (VoicesVecF32::splat(modulation.aux_amount())
            + param_mod.aux_env_amount
            + param_mod.env_all_amount)
            .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
        self.aux_amount.set_target_lanes(aux_amount);
        self.aux_amount.render_audio();
        self.aux.advance_smoothers();
        let (aux_env, aux_signal) = self.aux.next_signal(velocities, self.aux_amount.value());
        let (filter_env, amp) = self.envelopes.next();
        let lifecycle_gain = self.lanes.next_lifecycle_gain();
        if plan.has_param_routes() {
            self.last_param_signals = PreviousParamSignals {
                filter_env,
                amp_env: amp,
                aux_env,
                aux_signal,
            };
        }
        noctum_core::profiler_end!(ctx, RenderStage::EnvelopeAdvance);

        let context = ModSignalContext {
            performance,
            velocities,
            filter_env,
            amp_env: amp,
            aux_env,
            aux_signal,
        };
        let pitch_bend = VoicesVecF32::splat(performance.pitch_bend * self.pitch_bend_range);
        let mut voice_modulation = VoiceModulation::default();
        voice_modulation.oscillators.slop = param_mod.osc_slop;
        voice_modulation.oscillators.osc1_frequency_semitones = pitch_bend;
        voice_modulation.oscillators.osc2_frequency_semitones = pitch_bend;
        if plan.any_modulation() {
            noctum_core::profiler_begin!(ctx, RenderStage::LfoControlRouting);
            let lfo_control = self.evaluate_lfo_routes(modulation, context, matrix_amounts);
            noctum_core::profiler_end!(ctx, RenderStage::LfoControlRouting);

            noctum_core::profiler_begin!(ctx, RenderStage::LfoGeneration);
            self.advance_lfos(lfo_control, modulation);
            noctum_core::profiler_end!(ctx, RenderStage::LfoGeneration);

            noctum_core::profiler_begin!(ctx, RenderStage::AudioModulationRouting);
            self.apply_voice_routes(modulation, &mut voice_modulation, context, matrix_amounts);
            noctum_core::profiler_end!(ctx, RenderStage::AudioModulationRouting);
        }
        (self.last_effect_modulation, self.last_effect_lanes) =
            self.sounding_lane_effect_modulation(voice_modulation.effects);
        noctum_core::profiler_end!(ctx, RenderStage::EnvelopesAndModulation);

        let keyboard = self.pitch.advance().then(|| self.pitch.semitones());
        self.source
            .update_control(keyboard, &voice_modulation.oscillators, ctx);

        noctum_core::profiler_begin!(ctx, RenderStage::AmplifierAndPan);
        let signals = ShaperSignals {
            note: self.pitch.osc1_semitones(),
            filter_env,
            amp_env: amp,
            velocities,
            lifecycle_gain,
            pan_positions: self.lanes.pan_positions(),
            cutoff_semitones: voice_modulation.filter_cutoff.lanes,
            cutoff_uniform_semitones: voice_modulation.filter_cutoff.uniform,
            resonance: voice_modulation.filter_resonance,
            audio_mod: voice_modulation.filter_audio_mod,
            amp_gain: voice_modulation.amp_gain,
            pan: voice_modulation.pan,
        };
        self.shaper.resolve(&signals);
        noctum_core::profiler_end!(ctx, RenderStage::AmplifierAndPan);
    }

    /// Renders one oscillator sample from the held control state.
    pub fn render_source(&mut self, ctx: &mut RenderContext<'_>) -> SourceOutput {
        noctum_core::profiler_begin!(ctx, RenderStage::Oscillators);
        let osc = self.source.render_audio(ctx);
        noctum_core::profiler_end!(ctx, RenderStage::Oscillators);
        osc
    }

    #[audio_rate]
    fn evaluate_lfo_routes(
        &self,
        modulation: &PatchModulation,
        context: ModSignalContext,
        matrix_amounts: &[VoicesVecF32; MOD_MATRIX_FREE_SLOT_COUNT],
    ) -> LfoControlModulation {
        let mut lfo_control = LfoControlModulation::default();
        for route in modulation.plan().routes(RouteStage::Lfos) {
            if let Some(signal) = route.signal(self, context, matrix_amounts) {
                lfo_control.apply(route.destination(), signal);
            }
        }
        lfo_control
    }

    /// Evaluates what moves the free slots' amounts, then what moves other
    /// parameters with those amounts. Returns both.
    fn evaluate_param_routes(
        &self,
        modulation: &PatchModulation,
        context: ModSignalContext,
    ) -> (ParamModulation, [VoicesVecF32; MOD_MATRIX_FREE_SLOT_COUNT]) {
        let plan = modulation.plan();
        let mut param = ParamModulation::default();
        for route in plan.routes(RouteStage::MatrixAmounts) {
            if let Some(signal) = route.signal(self, context, &plan.matrix_amounts) {
                param.accumulate(route.destination(), signal);
            }
        }
        let matrix_amounts =
            core::array::from_fn(|slot| plan.matrix_amounts[slot] + param.matrix_amounts[slot]);
        for route in plan.routes(RouteStage::Params) {
            if let Some(signal) = route.signal(self, context, &matrix_amounts) {
                param.accumulate(route.destination(), signal);
            }
        }
        (param, matrix_amounts)
    }

    #[audio_rate]
    fn apply_param_modulation(&mut self, param: &ParamModulation) {
        let resolved = param.resolve(&self.param_bases);
        self.apply_resolved_params(&resolved);
    }

    fn apply_resolved_params(&mut self, resolved: &ResolvedParams) {
        let applied = self.applied_params;
        if applied.filter_env_amount != resolved.filter_env_amount {
            self.shaper
                .filter
                .set_env_amount_lanes(resolved.filter_env_amount);
        }
        if applied.amp_env_amount != resolved.amp_env_amount {
            self.shaper
                .amplifier
                .set_env_amount_lanes(resolved.amp_env_amount);
        }

        let time_writes = resolved.for_each_changed_envelope_time(
            &applied,
            |target, lane, seconds| match target {
                EnvelopeTimeTarget::FilterAttack => {
                    self.envelopes.filter.set_attack_seconds_lane(lane, seconds)
                }
                EnvelopeTimeTarget::FilterDecay => {
                    self.envelopes.filter.set_decay_seconds_lane(lane, seconds)
                }
                EnvelopeTimeTarget::FilterRelease => self
                    .envelopes
                    .filter
                    .set_release_seconds_lane(lane, seconds),
                EnvelopeTimeTarget::AmpAttack => {
                    self.envelopes.amp.set_attack_seconds_lane(lane, seconds)
                }
                EnvelopeTimeTarget::AmpDecay => {
                    self.envelopes.amp.set_decay_seconds_lane(lane, seconds)
                }
                EnvelopeTimeTarget::AmpRelease => {
                    self.envelopes.amp.set_release_seconds_lane(lane, seconds)
                }
                EnvelopeTimeTarget::AuxAttack => self.aux.set_attack_seconds_lane(lane, seconds),
                EnvelopeTimeTarget::AuxDecay => self.aux.set_decay_seconds_lane(lane, seconds),
                EnvelopeTimeTarget::AuxRelease => self.aux.set_release_seconds_lane(lane, seconds),
            },
        );
        #[cfg(test)]
        {
            self.envelope_time_writes += time_writes;
        }
        #[cfg(not(test))]
        let _ = time_writes;
        self.applied_params = *resolved;
    }

    #[audio_rate]
    fn advance_lfos(&mut self, lfo_control: LfoControlModulation, modulation: &PatchModulation) {
        let plan = modulation.plan();
        let tempo_bpm = self.tempo_bpm;
        let clock_division = self.clock_division;
        if plan.rate_target_mask == 0 && plan.depth_target_mask == 0 {
            for (index, lfo) in self.lfos.iter_mut().enumerate() {
                if plan.active_lfo_mask & (1 << index) != 0 {
                    lfo.generate();
                } else {
                    lfo.advance_idle();
                }
            }
            return;
        }

        let base_rates = lfo::base_rates(&self.lfos);
        let base_depths = lfo::base_depths(&self.lfos);
        for (index, lfo) in self.lfos.iter_mut().enumerate() {
            let bit = 1 << index;
            if plan.rate_target_mask & bit != 0 {
                let rate_hz = if lfo.clock_sync() {
                    VoicesVecF32::splat(lfo.effective_rate_hz(tempo_bpm, clock_division))
                } else {
                    modulated_lfo_rate(base_rates[index], lfo_control.rate_mod[index])
                };
                lfo.apply_engine_rate(rate_hz);
            }
            if plan.depth_target_mask & bit != 0 {
                lfo.apply_engine_depth(modulated_lfo_depth(
                    base_depths[index],
                    lfo_control.depth_mod[index],
                ));
            }
            if plan.active_lfo_mask & bit != 0 {
                lfo.generate();
            } else {
                lfo.advance_idle();
            }
        }
    }

    /// Resets LFOs configured for key sync on the given lane.
    pub(crate) fn reset_key_synced_lfos(&mut self, lane: usize) {
        for lfo in &mut self.lfos {
            lfo.reset_lane_if_key_synced(lane);
        }
    }

    /// Advances a silent voice according to [`IdleAdvance`] foresight.
    pub(crate) fn advance_idle(
        &mut self,
        mode: IdleAdvance,
        performance: PerformanceModulation,
        modulation: &PatchModulation,
        ctx: &mut RenderContext<'_>,
    ) {
        match mode {
            IdleAdvance::Cold => {
                if !modulation.plan().any_modulation() || !ctx.control_tick() {
                    return;
                }
                let context = ModSignalContext {
                    performance,
                    velocities: VoicesVecF32::ZERO,
                    filter_env: VoicesVecF32::ZERO,
                    amp_env: VoicesVecF32::ZERO,
                    aux_env: VoicesVecF32::ZERO,
                    aux_signal: VoicesVecF32::ZERO,
                };
                let matrix_amounts = &modulation.plan().matrix_amounts;
                let lfo_control = self.evaluate_lfo_routes(modulation, context, matrix_amounts);
                self.advance_lfos(lfo_control, modulation);
            }
            IdleAdvance::Warm => {
                let _ = self.next_source(performance, modulation, ctx);
            }
        }
    }

    #[cfg(test)]
    fn pan_lanes(&self, lanes: VoicesVecF32, pan_mod: VoicesVecF32) -> (f32, f32) {
        self.shaper
            .pan
            .pan_lanes(lanes, pan_mod, self.lanes.pan_positions())
    }

    /// True when the lane has no pending note, closed gate, idle amp, and no
    /// biased-VCA lifecycle gain left or about to fade in.
    ///
    /// Only a note may end the silence. A note released before its fade-in began
    /// leaves the gain at 0 but still rising.
    // For each lane every frame: what most sounding lanes have comes first.
    pub fn is_lane_silent(&self, lane: usize) -> bool {
        if self.lanes.gate(lane)
            || !self.envelopes.amp.is_idle_lane(lane)
            || self.lanes.pending(lane).is_some()
        {
            return false;
        }
        self.shaper.amplifier.initial_level() <= 0.0
            || (self.lanes.lifecycle_gain(lane) <= 0.0
                && self.lanes.lifecycle_fade_remaining(lane) == 0)
    }

    /// True when the lane gate is closed and no replacement note is queued.
    pub fn is_lane_released(&self, lane: usize) -> bool {
        self.lanes.pending(lane).is_none() && !self.lanes.gate(lane)
    }

    /// Invokes `f` for each lane's active MIDI note.
    pub fn for_each_active_note(&self, f: impl FnMut(u8)) {
        self.lanes.for_each_active_note(f);
    }

    /// Note currently claimed by the lane: pending first, else the gated note.
    pub(crate) fn active_note(&self, lane: usize) -> Option<u8> {
        self.lanes.active_note(lane)
    }

    /// Whether a voice-steal replacement is queued on the lane.
    pub(crate) fn has_pending_note(&self, lane: usize) -> bool {
        self.lanes.has_pending(lane)
    }

    /// Starts queued replacements once amp and lifecycle fade-out have finished.
    fn start_pending_notes(&mut self) {
        if self.lanes.pending_mask() == 0 {
            return;
        }
        for lane in 0..VOICES_PER_BLOCK {
            if self.lanes.pending_mask() & (1 << lane) == 0 {
                continue;
            }
            if !self.envelopes.amp.is_idle_lane(lane) {
                continue;
            }
            if self.lanes.lifecycle_fade_remaining(lane) != 0
                || self.lanes.lifecycle_gain(lane) > 0.0
            {
                continue;
            }
            let Some(pending) = self.lanes.take_pending(lane) else {
                continue;
            };

            self.envelopes.reset_lane(lane);
            self.aux.reset_lane(lane);
            self.note_on_tuned_with_glide(
                lane,
                pending.note,
                pending.velocity,
                pending.reset_key_synced_lfos,
                self.lanes.tuning_cents_array(),
                pending.glide,
            );
        }
    }

    /// Number of lanes that are not silent.
    pub fn active_lane_count(&self) -> usize {
        (0..VOICES_PER_BLOCK)
            .filter(|&lane| !self.is_lane_silent(lane))
            .count()
    }

    /// Lane index with the highest gate age, used for voice stealing.
    pub fn oldest_lane(&self) -> usize {
        (0..VOICES_PER_BLOCK)
            .max_by_key(|&lane| self.lanes.age(lane))
            .unwrap_or(0)
    }

    pub fn set_osc1_glide(&mut self, amount: f32) {
        self.pitch.set_amount(0, amount);
        self.sync_keyboard_pitch();
    }

    pub fn set_osc2_glide(&mut self, amount: f32) {
        self.pitch.set_amount(1, amount);
        self.sync_keyboard_pitch();
    }

    pub fn set_glide_mode(&mut self, mode: GlideMode) {
        self.pitch.set_mode(mode);
        self.sync_keyboard_pitch();
    }

    pub fn set_glide_enabled(&mut self, enabled: bool) {
        self.pitch.set_enabled(enabled);
        self.sync_keyboard_pitch();
    }

    pub fn set_source_engine(&mut self, engine: SourceEngineKind) {
        self.source.select(engine);
    }

    /// Selects the source engine and builds it at once; see
    /// [`SourceEngineSlot::select_now`].
    pub fn set_source_engine_now(&mut self, engine: SourceEngineKind) {
        self.source.select_now(engine);
    }

    pub fn set_blep_method(&mut self, method: noctum_core::dsp::BandlimitingMethod) {
        self.source.set_blep_method(method);
    }

    pub fn set_measured_bank(&mut self, bank: noctum_core::MeasuredBankId) {
        self.source.set_measured_bank(bank);
    }

    pub fn set_filter_cutoff(&mut self, cutoff: f32) {
        self.shaper.filter.set_cutoff(cutoff);
    }

    pub fn set_filter_resonance(&mut self, resonance: f32) {
        self.shaper.filter.set_resonance(resonance);
    }

    pub fn set_filter_key_track(&mut self, key_track: f32) {
        self.shaper.filter.set_key_track(key_track);
    }

    pub fn set_filter_env_amount(&mut self, env_amount: f32) {
        self.param_bases.set_filter_env_amount(env_amount);
        self.applied_params.set_filter_env_amount(env_amount);
        self.shaper.filter.set_env_amount(env_amount);
    }

    pub fn set_filter_velocity(&mut self, velocity: f32) {
        self.shaper.filter.set_env_velocity_amount(velocity);
    }

    pub fn set_filter_audio_mod(&mut self, audio_mod: f32) {
        self.shaper.filter.set_audio_mod(audio_mod);
    }

    pub fn set_filter_delay(&mut self, seconds: f32) {
        self.envelopes.filter.set_delay_seconds(seconds);
    }

    pub fn set_filter_attack(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::FilterAttack, seconds);
        self.envelopes.filter.set_attack_seconds(seconds);
    }

    pub fn set_filter_decay(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::FilterDecay, seconds);
        self.envelopes.filter.set_decay_seconds(seconds);
    }

    pub fn set_filter_sustain(&mut self, sustain: f32) {
        self.envelopes.filter.set_sustain_level(sustain);
    }

    pub fn set_filter_release(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::FilterRelease, seconds);
        self.envelopes.filter.set_release_seconds(seconds);
    }

    pub fn set_amp_attack(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::AmpAttack, seconds);
        self.envelopes.amp.set_attack_seconds(seconds);
    }

    pub fn set_amp_delay(&mut self, seconds: f32) {
        self.envelopes.amp.set_delay_seconds(seconds);
    }

    pub fn set_amp_decay(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::AmpDecay, seconds);
        self.envelopes.amp.set_decay_seconds(seconds);
    }

    pub fn set_amp_sustain(&mut self, sustain: f32) {
        self.envelopes.amp.set_sustain_level(sustain);
    }

    pub fn set_amp_release(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::AmpRelease, seconds);
        self.envelopes.amp.set_release_seconds(seconds);
    }

    pub fn set_vca_initial_level(&mut self, level: f32) {
        self.shaper.amplifier.set_initial_level(level);
    }

    pub fn set_amp_env_amount(&mut self, amount: f32) {
        self.param_bases.set_amp_env_amount(amount);
        self.applied_params.set_amp_env_amount(amount);
        self.shaper.amplifier.set_env_amount(amount);
    }

    pub fn set_amp_velocity_amount(&mut self, amount: f32) {
        self.shaper.amplifier.set_velocity_amount(amount);
    }

    pub fn set_pan_spread(&mut self, spread: f32) {
        self.shaper.pan.set_spread(spread);
    }

    pub fn set_pan_mod_mode(&mut self, mode: PanModMode) {
        self.shaper.pan.set_mod_mode(mode);
    }

    pub fn set_aux_velocity_amount(&mut self, amount: f32) {
        self.aux.set_velocity_amount(amount);
    }

    pub fn set_aux_delay(&mut self, seconds: f32) {
        self.aux.set_delay_seconds(seconds);
    }

    pub fn set_aux_attack(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::AuxAttack, seconds);
        self.aux.set_attack_seconds(seconds);
    }

    pub fn set_aux_decay(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::AuxDecay, seconds);
        self.aux.set_decay_seconds(seconds);
    }

    pub fn set_aux_sustain(&mut self, sustain: f32) {
        self.aux.set_sustain_level(sustain);
    }

    pub fn set_aux_release(&mut self, seconds: f32) {
        self.set_envelope_time_base(EnvelopeTimeTarget::AuxRelease, seconds);
        self.aux.set_release_seconds(seconds);
    }

    pub fn set_aux_repeat(&mut self, repeat: bool) {
        self.aux.set_repeat(repeat);
    }

    fn set_envelope_time_base(&mut self, target: EnvelopeTimeTarget, seconds: f32) {
        self.param_bases.set_envelope_time_seconds(target, seconds);
        self.applied_params
            .set_envelope_time_raw(target, self.param_bases.envelope_time_raw(target));
    }

    pub fn set_pitch_bend_range(&mut self, semitones: f32) {
        self.pitch_bend_range = semitones.clamp(0.0, 12.0);
    }

    /// Overrides the deterministic per-lane pan coefficients.
    pub(crate) fn set_pan_positions(&mut self, positions: VoicesArrayOf<f32>) {
        self.lanes.set_pan_positions(positions);
    }

    pub fn set_lfo_rate_hz(&mut self, index: usize, rate_hz: f32) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_base_rate_hz(rate_hz);
            if !lfo.clock_sync() {
                lfo.refresh_engine_rate(self.tempo_bpm, self.clock_division);
            }
        }
    }

    pub fn set_lfo_depth(&mut self, index: usize, depth: f32) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_depth(depth);
        }
    }

    pub fn set_lfo_waveform(&mut self, index: usize, waveform: LfoWaveform) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_waveform(waveform);
        }
    }

    pub fn set_lfo_destination(&mut self, index: usize, destination: ModDestination) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_destination(destination);
        }
    }

    pub fn set_lfo_clock_sync(&mut self, index: usize, clock_sync: bool) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_clock_sync(clock_sync);
            self.refresh_lfo_rate(index);
        }
    }

    pub fn set_lfo_sync_division(&mut self, index: usize, division: LfoSyncDivision) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_sync_division(division);
            if lfo.clock_sync() {
                self.refresh_lfo_rate(index);
            }
        }
    }

    pub fn set_tempo_bpm(&mut self, bpm: f32) {
        self.tempo_bpm = bpm.clamp(30.0, 250.0);
        self.refresh_synced_lfo_rates();
    }

    pub fn set_clock_division(&mut self, division: ClockDivision) {
        self.clock_division = division;
        self.refresh_synced_lfo_rates();
    }

    fn refresh_lfo_rate(&mut self, index: usize) {
        if index < self.lfos.len() {
            self.lfos[index].refresh_engine_rate(self.tempo_bpm, self.clock_division);
        }
    }

    fn refresh_synced_lfo_rates(&mut self) {
        for index in 0..self.lfos.len() {
            if self.lfos[index].clock_sync() {
                self.refresh_lfo_rate(index);
            }
        }
    }

    pub fn set_lfo_key_sync(&mut self, index: usize, key_sync: bool) {
        if let Some(lfo) = self.lfos.get_mut(index) {
            lfo.set_key_sync(key_sync);
        }
    }

    fn apply_voice_routes(
        &self,
        patch_modulation: &PatchModulation,
        modulation: &mut VoiceModulation,
        context: ModSignalContext,
        matrix_amounts: &[VoicesVecF32; MOD_MATRIX_FREE_SLOT_COUNT],
    ) {
        let plan = patch_modulation.plan();
        if let Some((lfo, amount)) = plan.single_lfo_to_cutoff() {
            // The loop below multiplies in another order, which rounds to
            // another cutoff.
            let depth = VoicesVecF32::splat(amount * LFO_CUTOFF_DEPTH_SEMITONES);
            modulation
                .filter_cutoff
                .add(self.lfos[lfo].output() * depth);
            return;
        }
        for route in plan.routes(RouteStage::Voice) {
            if let Some(signal) = route.signal(self, context, matrix_amounts) {
                modulation.apply_destination(
                    route.destination(),
                    signal,
                    route.osc_freq_pitch_scale(),
                );
            }
        }
    }

    /// Loads section parameters and remaining patch params into the voice.
    pub(crate) fn apply_voice_patch(&mut self, patch: &LayerPatch) {
        self.param_bases = ParamBases::from_patch(patch);
        self.applied_params = self.param_bases.resolved();
        self.source.apply_params(patch);
        self.pitch.apply_params(patch);
        self.sync_keyboard_pitch();
        self.shaper.apply_params(patch);
        self.envelopes.apply_params(&patch.filter, &patch.amplifier);
        self.aux.apply_params(&patch.aux_envelope);
        self.aux_amount.snap_all(patch.aux_envelope.amount);
        for (index, params) in patch.lfos.iter().enumerate() {
            self.lfos[index].apply_params(params, self.tempo_bpm, self.clock_division);
        }
        patch.for_each_param(|id, value| {
            if is_section_patch_param(id) {
                return;
            }
            self.set_param(id, value);
        });
    }

    /// Effect-bus modulation captured on the last control update: the sum
    /// over sounding lanes, and how many lanes that is. The layer averages
    /// over all its sounding lanes, so the depth does not depend on how many
    /// voices play.
    pub(crate) fn effect_modulation(&self) -> (EffectModulation, usize) {
        (self.last_effect_modulation, self.last_effect_lanes)
    }

    fn sounding_lane_effect_modulation(
        &self,
        lanes: LaneEffectModulation,
    ) -> (EffectModulation, usize) {
        let mut sum = EffectModulation::default();
        let mut count = 0;
        for lane in 0..VOICES_PER_BLOCK {
            if self.is_lane_silent(lane) {
                continue;
            }
            sum.add(EffectModulation {
                mix: lanes.mix.lane(lane),
                param1: lanes.param1.lane(lane),
                param2: lanes.param2.lane(lane),
            });
            count += 1;
        }
        (sum, count)
    }

    fn set_modulatable_param(&mut self, id: ParamId, value: f32) -> bool {
        if !is_modulatable_param(id) {
            return false;
        }
        match id {
            ParamId::Env(EnvId::Filter, EnvParam::Amount) => self.set_filter_env_amount(value),
            ParamId::Env(EnvId::Filter, EnvParam::Attack) => self.set_filter_attack(value),
            ParamId::Env(EnvId::Filter, EnvParam::Decay) => self.set_filter_decay(value),
            ParamId::Env(EnvId::Filter, EnvParam::Release) => self.set_filter_release(value),
            ParamId::Env(EnvId::Amp, EnvParam::Amount) => self.set_amp_env_amount(value),
            ParamId::Env(EnvId::Amp, EnvParam::Attack) => self.set_amp_attack(value),
            ParamId::Env(EnvId::Amp, EnvParam::Decay) => self.set_amp_decay(value),
            ParamId::Env(EnvId::Amp, EnvParam::Release) => self.set_amp_release(value),
            ParamId::Env(EnvId::Aux, EnvParam::Attack) => self.set_aux_attack(value),
            ParamId::Env(EnvId::Aux, EnvParam::Decay) => self.set_aux_decay(value),
            ParamId::Env(EnvId::Aux, EnvParam::Release) => self.set_aux_release(value),
            ParamId::Source(SourceParam::Hesper(HesperParam::Slop))
            | ParamId::Voice(VoiceParam::AnalogDrift) => {
                self.source.set_param(id, value);
            }
            _ => return false,
        }
        true
    }

    /// Applies a single parameter change to the matching voice subsection.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        if self.set_modulatable_param(id, value) {
            return;
        }
        if self.pitch.set_param(id, value) {
            self.sync_keyboard_pitch();
            self.source.set_param(id, value);
            return;
        }
        if self.source.set_param(id, value)
            || self.envelopes.set_param(id, value)
            || self.shaper.set_param(id, value)
            || self.aux.set_param(id, value)
        {
            return;
        }
        match id {
            ParamId::AuxEnv(AuxEnvParam::Destination)
            | ParamId::Env(EnvId::Aux, EnvParam::Amount) => {}
            ParamId::Lfo(slot, param) => {
                let lfo = slot.index();
                match param {
                    LfoParam::Rate => self.set_lfo_rate_hz(lfo, value),
                    LfoParam::Depth => self.set_lfo_depth(lfo, value),
                    LfoParam::Waveform => {
                        self.set_lfo_waveform(lfo, LfoWaveform::from_index(value as usize))
                    }
                    LfoParam::Destination => {
                        self.set_lfo_destination(lfo, ModDestination::from_index(value as usize))
                    }
                    LfoParam::ClockSync => self.set_lfo_clock_sync(lfo, value >= 0.5),
                    LfoParam::SyncDivision => {
                        self.set_lfo_sync_division(lfo, LfoSyncDivision::from_index(value as usize))
                    }
                    LfoParam::KeySync => self.set_lfo_key_sync(lfo, value >= 0.5),
                }
            }
            ParamId::Voice(VoiceParam::PitchBendRange) => self.set_pitch_bend_range(value),
            ParamId::Layer(LayerParam::ProgramVolume)
            | ParamId::Voice(VoiceParam::KeyMode)
            | ParamId::Voice(VoiceParam::UnisonEnabled)
            | ParamId::Voice(VoiceParam::UnisonMode)
            | ParamId::Voice(VoiceParam::UnisonDetune) => {}
            ParamId::Layer(LayerParam::Bpm) => self.set_tempo_bpm(value),
            ParamId::Layer(LayerParam::ClockDivide) => {
                self.set_clock_division(ClockDivision::from_index(value as usize))
            }
            _ => {}
        }
    }

    /// Resolves one modulation-matrix source to a wide per-lane signal.
    pub(crate) fn mod_source_signal(
        &self,
        source: ModSource,
        context: ModSignalContext,
    ) -> VoicesVecF32 {
        match source {
            // The plan reads Seq 1 to 4 from the rows of the pattern.
            ModSource::Off
            | ModSource::Noise
            | ModSource::AudioOut
            | ModSource::Seq1
            | ModSource::Seq2
            | ModSource::Seq3
            | ModSource::Seq4 => VoicesVecF32::ZERO,
            ModSource::Lfo1 => self.lfos[0].output(),
            ModSource::Lfo2 => self.lfos[1].output(),
            ModSource::Lfo3 => self.lfos[2].output(),
            ModSource::Lfo4 => self.lfos[3].output(),
            ModSource::EnvLpf => context.filter_env,
            ModSource::EnvVca => context.amp_env,
            ModSource::Env3 => context.aux_env,
            ModSource::PitchBend => VoicesVecF32::splat(context.performance.pitch_bend),
            ModSource::ModWheel => VoicesVecF32::splat(context.performance.mod_wheel),
            ModSource::Pressure => VoicesVecF32::splat(context.performance.pressure),
            ModSource::Breath => VoicesVecF32::splat(context.performance.breath),
            ModSource::FootPedal => VoicesVecF32::splat(context.performance.foot),
            ModSource::ExpressionPedal => VoicesVecF32::splat(context.performance.expression),
            ModSource::Velocity => context.velocities,
            ModSource::NoteNumber => {
                self.lanes.notes_as_f32() * VoicesVecF32::splat(1.0 / NOTE_NUMBER_MOD_SPAN)
            }
            ModSource::Dc => VoicesVecF32::splat(1.0),
        }
    }
}

#[cfg(test)]
impl VoiceDriver {
    pub(crate) fn lanes(&self) -> &Lanes {
        &self.lanes
    }

    pub(crate) fn filter(&self) -> &FilterControl {
        &self.shaper.filter
    }

    pub(crate) fn envelopes(&self) -> &VoiceEnvelopes {
        &self.envelopes
    }

    pub(crate) fn aux(&self) -> &AuxEnv {
        &self.aux
    }

    pub(crate) fn aux_mut(&mut self) -> &mut AuxEnv {
        &mut self.aux
    }

    pub(crate) fn pan(&self) -> &Pan {
        &self.shaper.pan
    }

    pub(crate) fn lfos(&self) -> &[Lfo; LFO_COUNT] {
        &self.lfos
    }

    pub(crate) fn source(&self) -> &SourceEngineSlot {
        &self.source
    }

    fn effective_lfo_rate_hz(&self, index: usize) -> f32 {
        self.lfos[index].effective_rate_hz(self.tempo_bpm, self.clock_division)
    }

    fn evaluate_lfo_routes_for_test(
        &self,
        modulation: &PatchModulation,
        context: ModSignalContext,
    ) -> LfoControlModulation {
        let matrix_amounts = &modulation.plan().matrix_amounts;
        self.evaluate_lfo_routes(modulation, context, matrix_amounts)
    }

    fn advance_lfos_for_test(
        &mut self,
        control: LfoControlModulation,
        modulation: &PatchModulation,
    ) {
        self.advance_lfos(control, modulation);
    }

    /// Semitones by which `modulation` moves oscillator 1 of the first voice
    /// now, without its envelopes and the pitch bend.
    pub(crate) fn osc1_pitch_modulation(
        &self,
        performance: PerformanceModulation,
        modulation: &PatchModulation,
    ) -> f32 {
        let context = ModSignalContext {
            performance,
            velocities: VoicesVecF32::ZERO,
            filter_env: VoicesVecF32::ZERO,
            amp_env: VoicesVecF32::ZERO,
            aux_env: VoicesVecF32::ZERO,
            aux_signal: VoicesVecF32::ZERO,
        };
        let mut audio = VoiceModulation::default();
        self.apply_voice_routes_for_test(modulation, &mut audio, context);
        audio.oscillators.osc1_frequency_semitones.lane(0)
    }

    fn apply_voice_routes_for_test(
        &self,
        patch_modulation: &PatchModulation,
        modulation: &mut VoiceModulation,
        context: ModSignalContext,
    ) {
        let matrix_amounts = &patch_modulation.plan().matrix_amounts;
        self.apply_voice_routes(patch_modulation, modulation, context, matrix_amounts);
    }

    #[cfg(test)]
    fn configured_aux_attack_seconds(&self, lane: usize) -> f32 {
        self.aux.attack_seconds(lane)
    }

    #[cfg(test)]
    fn param_bases_aux_attack_raw(&self) -> u16 {
        self.param_bases
            .envelope_time_raw(EnvelopeTimeTarget::AuxAttack)
    }
}

const fn is_section_patch_param(id: ParamId) -> bool {
    match id {
        ParamId::Source(_)
        | ParamId::Filter(_)
        | ParamId::Lfo(..)
        | ParamId::Env(EnvId::Filter | EnvId::Amp, _) => true,
        ParamId::Env(EnvId::Aux, param) => !matches!(param, EnvParam::Amount),
        ParamId::AuxEnv(param) => matches!(param, AuxEnvParam::Loop),
        ParamId::Amp(param) => !matches!(param, AmpParam::Drive),
        ParamId::Voice(param) => matches!(
            param,
            VoiceParam::AnalogDrift | VoiceParam::GlideMode | VoiceParam::GlideEnabled
        ),
        ParamId::Effect(_) | ParamId::Arp(_) | ParamId::Layer(_) => false,
    }
}

/// Accumulated LFO rate and depth modulation for one control tick.
#[derive(Clone, Copy, Default)]
struct LfoControlModulation {
    rate_mod: [VoicesVecF32; LFO_COUNT],
    depth_mod: [VoicesVecF32; LFO_COUNT],
}

impl LfoControlModulation {
    fn apply(&mut self, destination: ModDestination, value: VoicesVecF32) {
        match destination {
            ModDestination::Lfo1Frequency => self.rate_mod[0] += value,
            ModDestination::Lfo2Frequency => self.rate_mod[1] += value,
            ModDestination::Lfo3Frequency => self.rate_mod[2] += value,
            ModDestination::Lfo4Frequency => self.rate_mod[3] += value,
            ModDestination::LfoAllFrequency => {
                for rate_mod in &mut self.rate_mod {
                    *rate_mod += value;
                }
            }
            ModDestination::Lfo1Amount => self.depth_mod[0] += value,
            ModDestination::Lfo2Amount => self.depth_mod[1] += value,
            ModDestination::Lfo3Amount => self.depth_mod[2] += value,
            ModDestination::Lfo4Amount => self.depth_mod[3] += value,
            ModDestination::LfoAllAmount => {
                for depth_mod in &mut self.depth_mod {
                    *depth_mod += value;
                }
            }
            _ => {}
        }
    }
}

/// What the routes of [`RouteStage::Voice`] add up to.
#[derive(Default)]
struct VoiceModulation {
    oscillators: OscillatorModulation,
    filter_cutoff: PreparedCutoffModulation,
    filter_resonance: VoicesVecF32,
    filter_audio_mod: VoicesVecF32,
    amp_gain: VoicesVecF32,
    pan: VoicesVecF32,
    effects: LaneEffectModulation,
}

/// Effect-bus modulation per lane. Idle lanes still run their LFOs, so only
/// sounding lanes may contribute to the layer's effect modulation.
#[derive(Clone, Copy, Default)]
struct LaneEffectModulation {
    mix: VoicesVecF32,
    param1: VoicesVecF32,
    param2: VoicesVecF32,
}

impl VoiceModulation {
    fn apply_destination(
        &mut self,
        destination: ModDestination,
        signal: VoicesVecF32,
        pitch_scale: OscFreqPitchScale,
    ) {
        match destination {
            ModDestination::Off => {}
            ModDestination::Osc1Frequency => {
                self.oscillators.osc1_frequency_semitones +=
                    signal * VoicesVecF32::splat(pitch_scale.semitones_at_full());
            }
            ModDestination::Osc2Frequency => {
                self.oscillators.osc2_frequency_semitones +=
                    signal * VoicesVecF32::splat(pitch_scale.semitones_at_full());
            }
            ModDestination::OscAllFrequency => {
                let pitch = signal * VoicesVecF32::splat(pitch_scale.semitones_at_full());
                self.oscillators.osc1_frequency_semitones += pitch;
                self.oscillators.osc2_frequency_semitones += pitch;
            }
            ModDestination::OscMix => self.oscillators.mix += signal,
            ModDestination::NoiseLevel => self.oscillators.noise_level += signal,
            ModDestination::SubOscLevel => self.oscillators.sub_level += signal,
            ModDestination::Osc1ShapeMod => self.oscillators.osc1_shape += signal,
            ModDestination::Osc2ShapeMod => self.oscillators.osc2_shape += signal,
            ModDestination::OscAllShapeMod => {
                self.oscillators.osc1_shape += signal;
                self.oscillators.osc2_shape += signal;
            }
            ModDestination::FilterCutoff => {
                self.filter_cutoff
                    .add(signal * VoicesVecF32::splat(LFO_CUTOFF_DEPTH_SEMITONES));
            }
            ModDestination::FilterResonance => self.filter_resonance += signal,
            ModDestination::FilterAudioMod => self.filter_audio_mod += signal,
            ModDestination::Vca => self.amp_gain += signal,
            ModDestination::Pan => self.pan += signal,
            ModDestination::FxMix => self.effects.mix += signal,
            ModDestination::FxParam1 => self.effects.param1 += signal,
            ModDestination::FxParam2 => self.effects.param2 += signal,
            _ => {}
        }
    }
}

fn modulated_lfo_rate(base_rate_hz: f32, rate_mod: VoicesVecF32) -> VoicesVecF32 {
    if rate_mod == VoicesVecF32::ZERO {
        return VoicesVecF32::splat(base_rate_hz);
    }
    VoicesVecF32::splat(base_rate_hz)
        * (rate_mod * VoicesVecF32::splat(LFO_RATE_MOD_OCTAVES)).exp2()
}

fn modulated_lfo_depth(base_depth: f32, depth_mod: VoicesVecF32) -> VoicesVecF32 {
    (VoicesVecF32::splat(base_depth) + depth_mod)
        .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0))
}

/// Filter-cutoff modulation that tracks whether every lane still shares one value.
///
/// Uniform contributions stay on the cheap scalar path; mixed lanes fall back to
/// the wide vector.
#[derive(Clone, Copy)]
struct PreparedCutoffModulation {
    lanes: VoicesVecF32,
    uniform: Option<f32>,
}

impl Default for PreparedCutoffModulation {
    fn default() -> Self {
        Self {
            lanes: VoicesVecF32::ZERO,
            uniform: Some(0.0),
        }
    }
}

impl PreparedCutoffModulation {
    #[inline(always)]
    fn add(&mut self, contribution: VoicesVecF32) {
        self.lanes += contribution;
        self.uniform = self.uniform.and_then(|value| {
            contribution
                .uniform_value()
                .map(|contribution| value + contribution)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noctum_core::{ControlClock, dsp::MAX_LFO_RATE_HZ};

    use crate::instrument::{
        AmpParam, AuxEnvParam, ControlMessage, EnvId, EnvParam, FilterParam, HesperParam, LfoParam,
        LfoSlot, OscParam, OscSlot, ParamId,
        layer::TestLayerEngine,
        patch::{DedicatedModSource, ModMatrixSlot, ModRoute},
        units::attack_decay_seconds,
    };

    fn test_block(sample_rate: f32, patch: &LayerPatch) -> (VoiceBlock, PatchModulation) {
        let modulation = PatchModulation::new(patch);
        let mut block = VoiceBlock::new(sample_rate);
        block.apply_voice_patch(patch);
        block.refresh_lfo_engines();
        (block, modulation)
    }

    fn the_cutoff_moves(patch: &LayerPatch) -> bool {
        let (mut block, modulation) = test_block(1_000.0, patch);
        block.note_on(0, 60, 1.0, false);
        (0..1_000).any(|_| {
            voice_block_next(&mut block, &modulation);
            let context = ModSignalContext {
                aux_signal: block.last_param_signals.aux_signal,
                ..param_test_context()
            };
            let mut voice = VoiceModulation::default();
            block.apply_voice_routes_for_test(&modulation, &mut voice, context);
            voice.filter_cutoff.lanes.lane(0).abs() > 1.0
        })
    }

    fn stereo_rms(voices: &mut TestLayerEngine, frames: usize) -> (f32, f32) {
        let mut left_sum = 0.0;
        let mut right_sum = 0.0;
        let mut ctx = noctum_core::create_render_context!();
        for _ in 0..frames {
            let (left, right) = voices.next(&mut ctx);
            left_sum += left * left;
            right_sum += right * right;
        }
        (
            (left_sum / frames as f32).sqrt(),
            (right_sum / frames as f32).sqrt(),
        )
    }

    fn process_frames(voices: &mut TestLayerEngine, frames: usize) {
        let mut ctx = noctum_core::create_render_context!();
        for _ in 0..frames {
            voices.next(&mut ctx);
        }
    }

    fn voice_block_next(block: &mut VoiceBlock, modulation: &PatchModulation) -> (f32, f32) {
        let mut ctx = noctum_core::create_render_context!();
        block.next(PerformanceModulation::default(), modulation, &mut ctx)
    }

    #[test]
    fn synchronized_lfo_rate_tracks_bpm_and_clock_division() {
        let (mut block, _) = test_block(1_000.0, &LayerPatch::default());
        block.set_lfo_sync_division(0, LfoSyncDivision::Step1);
        block.set_lfo_clock_sync(0, true);
        assert_eq!(block.effective_lfo_rate_hz(0), 2.0);

        block.set_tempo_bpm(60.0);
        assert_eq!(block.effective_lfo_rate_hz(0), 1.0);
        block.set_clock_division(ClockDivision::Sixteenth);
        assert_eq!(block.effective_lfo_rate_hz(0), 4.0);

        block.set_tempo_bpm(30.0);
        block.set_clock_division(ClockDivision::Half);
        block.set_lfo_sync_division(0, LfoSyncDivision::Steps32);
        assert_eq!(block.effective_lfo_rate_hz(0), 1.0 / 128.0);

        block.set_tempo_bpm(250.0);
        block.set_clock_division(ClockDivision::SixtyFourthTriplet);
        block.set_lfo_sync_division(0, LfoSyncDivision::StepOneSixteenth);
        assert_eq!(block.effective_lfo_rate_hz(0), MAX_LFO_RATE_HZ);
    }

    #[test]
    fn master_clock_changes_do_not_reset_lfo_phase() {
        let (mut block, mut modulation) = test_block(1_000.0, &LayerPatch::default());
        block.set_lfo_depth(0, 1.0);
        modulation.set_lfo_depth(0, 1.0);
        block.set_lfo_clock_sync(0, true);
        block.refresh_lfo_engines();
        block.advance_lfos_for_test(LfoControlModulation::default(), &modulation);
        let before = block.lfos()[0].output();

        block.set_tempo_bpm(90.0);
        block.set_clock_division(ClockDivision::Sixteenth);
        assert_eq!(block.lfos()[0].output(), before);

        block.advance_lfos_for_test(LfoControlModulation::default(), &modulation);
        assert_ne!(block.lfos()[0].output(), before);
    }

    #[test]
    fn direct_patch_application_sets_the_master_clock() {
        let mut patch = LayerPatch {
            bpm: 90.0,
            clock_divide: ClockDivision::EighthTriplet,
            ..Default::default()
        };
        patch.lfos[0].clock_sync = true;
        patch.lfos[0].sync_division = LfoSyncDivision::StepTwoThirds;

        let (block, _) = test_block(1_000.0, &patch);
        assert_eq!(block.effective_lfo_rate_hz(0), 6.75);
    }

    #[test]
    fn free_lfo_rate_is_independent_of_master_clock() {
        let (mut block, _) = test_block(1_000.0, &LayerPatch::default());
        block.set_lfo_rate_hz(0, 3.25);
        block.set_tempo_bpm(250.0);
        block.set_clock_division(ClockDivision::SixtyFourthTriplet);
        assert_eq!(block.effective_lfo_rate_hz(0), 3.25);
    }

    #[test]
    fn synchronized_lfo_ignores_rate_modulation() {
        let (mut block, mut modulation) = test_block(1_000.0, &LayerPatch::default());
        block.set_lfo_depth(0, 1.0);
        block.set_lfo_sync_division(0, LfoSyncDivision::Step1);
        block.set_lfo_clock_sync(0, true);
        modulation.test_plan_mut().rate_target_mask = 1;
        modulation.test_plan_mut().active_lfo_mask = 1;

        // Advance once with rate_mod=1.0 (would 4× the rate if applied)
        let mut control = LfoControlModulation::default();
        control.rate_mod[0] = VoicesVecF32::splat(1.0);
        block.advance_lfos_for_test(control, &modulation);

        // Capture the output after rate-modulated advance
        let modulated_output = block.lfos()[0].output();

        // Reset a fresh block and advance once WITHOUT rate modulation
        let (mut block2, mut modulation2) = test_block(1_000.0, &LayerPatch::default());
        block2.set_lfo_depth(0, 1.0);
        block2.set_lfo_sync_division(0, LfoSyncDivision::Step1);
        block2.set_lfo_clock_sync(0, true);
        modulation2.test_plan_mut().rate_target_mask = 1;
        modulation2.test_plan_mut().active_lfo_mask = 1;
        block2.advance_lfos_for_test(LfoControlModulation::default(), &modulation2);

        let clean_output = block2.lfos()[0].output();

        assert_eq!(
            modulated_output, clean_output,
            "synced LFO rate must be unaffected by rate modulation"
        );
    }

    fn modulation_context(sample: usize) -> ModSignalContext<'static> {
        let ramp = (sample & 255) as f32 / 255.0;
        ModSignalContext {
            performance: PerformanceModulation {
                pitch_bend: ramp * 2.0 - 1.0,
                mod_wheel: ramp,
                pressure: 1.0 - ramp,
                breath: 0.25,
                foot: 0.5,
                expression: 0.75,
                ..PerformanceModulation::default()
            },
            velocities: VoicesVecF32::from_fn(|lane| [0.2, 0.4, 0.6, 0.8][(sample + lane) % 4]),
            filter_env: VoicesVecF32::from_fn(|lane| ((sample + 17 * lane) & 255) as f32 / 255.0),
            amp_env: VoicesVecF32::from_fn(|lane| {
                1.0 - ((sample + 31 * lane) & 255) as f32 / 255.0
            }),
            aux_env: VoicesVecF32::from_fn(|lane| 0.25 + 0.125 * lane as f32),
            aux_signal: VoicesVecF32::from_fn(|lane| 0.3 - 0.05 * lane as f32),
        }
    }

    fn modulation_step_compiled(
        block: &mut VoiceBlock,
        patch_modulation: &PatchModulation,
        context: ModSignalContext,
    ) -> VoiceModulation {
        let control = block.evaluate_lfo_routes_for_test(patch_modulation, context);
        block.advance_lfos_for_test(control, patch_modulation);
        let mut modulation = VoiceModulation::default();
        block.apply_voice_routes_for_test(patch_modulation, &mut modulation, context);
        modulation
    }

    fn modulation_step_reference(
        block: &mut VoiceBlock,
        patch_modulation: &PatchModulation,
        context: ModSignalContext,
    ) -> VoiceModulation {
        let mut control = LfoControlModulation::default();
        let matrix_amounts = &patch_modulation.plan().matrix_amounts;
        for route in patch_modulation.plan().routes(RouteStage::Lfos) {
            let signal = route.signal(block, context, matrix_amounts);
            let signal = signal.unwrap_or(VoicesVecF32::ZERO);
            control.apply(route.destination(), signal);
        }
        let base_rates = lfo::base_rates(&block.lfos);
        let base_depths = lfo::base_depths(&block.lfos);
        for (index, lfo) in block.lfos.iter_mut().enumerate() {
            let rate = VoicesVecF32::splat(base_rates[index])
                * (control.rate_mod[index] * VoicesVecF32::splat(4.0)).exp2();
            let depth = (VoicesVecF32::splat(base_depths[index]) + control.depth_mod[index])
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            lfo.apply_engine_rate(rate);
            lfo.apply_engine_depth(depth);
            lfo.generate();
        }
        let mut modulation = VoiceModulation::default();
        for route in patch_modulation.plan().routes(RouteStage::Voice) {
            let signal = route.signal(block, context, matrix_amounts);
            let signal = signal.unwrap_or(VoicesVecF32::ZERO);
            modulation.apply_destination(route.destination(), signal, route.osc_freq_pitch_scale());
        }
        modulation
    }

    fn assert_lanes_equal(actual: VoicesVecF32, expected: VoicesVecF32) {
        assert_eq!(
            actual.into_array::<VOICES_PER_BLOCK>().map(f32::to_bits),
            expected.into_array::<VOICES_PER_BLOCK>().map(f32::to_bits)
        );
    }

    fn assert_modulation_equal(actual: &VoiceModulation, expected: &VoiceModulation) {
        assert_lanes_equal(
            actual.oscillators.osc1_frequency_semitones,
            expected.oscillators.osc1_frequency_semitones,
        );
        assert_lanes_equal(
            actual.oscillators.osc1_shape,
            expected.oscillators.osc1_shape,
        );
        assert_lanes_equal(
            actual.oscillators.osc2_shape,
            expected.oscillators.osc2_shape,
        );
        assert_lanes_equal(actual.filter_cutoff.lanes, expected.filter_cutoff.lanes);
        assert_lanes_equal(actual.amp_gain, expected.amp_gain);
        assert_lanes_equal(actual.effects.mix, expected.effects.mix);
    }

    fn configure_compiled_reference_case(
        block: &mut VoiceBlock,
        patch_modulation: &mut PatchModulation,
    ) {
        block.set_lfo_rate_hz(0, 3.0);
        block.set_lfo_depth(0, 0.8);
        block.set_lfo_waveform(0, LfoWaveform::Triangle);
        block.set_lfo_destination(0, ModDestination::Osc1ShapeMod);
        patch_modulation.set_lfo_depth(0, 0.8);
        patch_modulation.set_lfo_destination(0, ModDestination::Osc1ShapeMod);
        block.set_lfo_rate_hz(1, 0.7);
        block.set_lfo_depth(1, 0.6);
        block.set_lfo_waveform(1, LfoWaveform::Saw);
        patch_modulation.set_lfo_depth(1, 0.6);
        patch_modulation.set_aux_destination(ModDestination::Lfo2Frequency);
        patch_modulation.set_aux_amount(0.3);
        patch_modulation.set_mod_route(
            ModRoute::Free(0),
            true,
            ModSource::Lfo2,
            ModDestination::FilterCutoff,
            -0.7,
        );
        patch_modulation.set_mod_route(
            ModRoute::Free(1),
            true,
            ModSource::Velocity,
            ModDestination::Osc2ShapeMod,
            0.4,
        );
        patch_modulation.set_mod_route(
            ModRoute::Free(2),
            false,
            ModSource::Lfo1,
            ModDestination::Vca,
            1.0,
        );
        patch_modulation.set_mod_route(
            ModRoute::Dedicated(DedicatedModSource::ModWheel),
            true,
            ModSource::Off,
            ModDestination::FxMix,
            0.25,
        );
        block.refresh_lfo_engines();
    }

    #[test]
    fn compiled_modulation_matches_two_pass_reference_for_4096_samples() {
        let (mut compiled, mut compiled_modulation) = test_block(48_000.0, &LayerPatch::default());
        let (mut reference, mut reference_modulation) =
            test_block(48_000.0, &LayerPatch::default());
        configure_compiled_reference_case(&mut compiled, &mut compiled_modulation);
        configure_compiled_reference_case(&mut reference, &mut reference_modulation);

        for sample in 0..4096 {
            let context = modulation_context(sample);
            let actual = modulation_step_compiled(&mut compiled, &compiled_modulation, context);
            let expected =
                modulation_step_reference(&mut reference, &reference_modulation, context);
            for index in 0..4 {
                assert_lanes_equal(
                    compiled.lfos()[index].output(),
                    reference.lfos()[index].output(),
                );
            }
            assert_modulation_equal(&actual, &expected);
        }
    }

    #[test]
    fn compiled_route_changes_apply_on_next_sample_and_preserve_sample_hold_phase() {
        let (mut compiled, mut compiled_modulation) = test_block(100.0, &LayerPatch::default());
        let (mut reference, mut reference_modulation) = test_block(100.0, &LayerPatch::default());
        for block in [&mut compiled, &mut reference] {
            block.set_lfo_rate_hz(0, 10.0);
            block.set_lfo_depth(0, 1.0);
            block.set_lfo_waveform(0, LfoWaveform::Triangle);
            block.set_lfo_rate_hz(1, 7.0);
            block.set_lfo_waveform(1, LfoWaveform::SampleAndHold);
        }
        compiled_modulation.set_lfo_depth(0, 1.0);
        reference_modulation.set_lfo_depth(0, 1.0);

        for sample in 0..64 {
            let context = modulation_context(sample);
            let _ = modulation_step_compiled(&mut compiled, &compiled_modulation, context);
            let _ = modulation_step_reference(&mut reference, &reference_modulation, context);
        }
        compiled.set_lfo_depth(1, 1.0);
        reference.set_lfo_depth(1, 1.0);
        compiled.set_lfo_destination(1, ModDestination::Osc1ShapeMod);
        reference.set_lfo_destination(1, ModDestination::Osc1ShapeMod);
        compiled_modulation.set_lfo_depth(1, 1.0);
        reference_modulation.set_lfo_depth(1, 1.0);
        compiled_modulation.set_lfo_destination(1, ModDestination::Osc1ShapeMod);
        reference_modulation.set_lfo_destination(1, ModDestination::Osc1ShapeMod);
        compiled.refresh_lfo_engines();
        reference.refresh_lfo_engines();
        assert_eq!(
            compiled_modulation.plan().routes(RouteStage::Voice).len(),
            1
        );
        assert_eq!(compiled_modulation.plan().active_lfo_mask & 0b11, 0b11);

        let context = modulation_context(64);
        let actual = modulation_step_compiled(&mut compiled, &compiled_modulation, context);
        let expected = modulation_step_reference(&mut reference, &reference_modulation, context);
        assert_lanes_equal(compiled.lfos()[1].output(), reference.lfos()[1].output());
        assert_modulation_equal(&actual, &expected);
    }

    #[test]
    fn whatever_moves_the_amount_of_an_lfo_at_zero_makes_it_heard() {
        let mut patch = LayerPatch::default();
        patch.lfos[0].rate_hz = 5.0;
        patch.lfos[0].destination = ModDestination::FilterCutoff;
        patch.lfos[1].rate_hz = 3.0;
        assert!(!the_cutoff_moves(&patch));

        for target in [ModDestination::Lfo1Amount, ModDestination::LfoAllAmount] {
            let mut by_slot = patch.clone();
            by_slot.mod_matrix.free_slots[0] = ModMatrixSlot {
                enabled: true,
                source: ModSource::Dc,
                destination: target,
                amount: 0.8,
            };
            assert!(the_cutoff_moves(&by_slot), "a slot on {target:?}");

            let mut by_lfo = patch.clone();
            by_lfo.lfos[1].depth = 0.8;
            by_lfo.lfos[1].destination = target;
            assert!(the_cutoff_moves(&by_lfo), "LFO 2 on {target:?}");

            let mut by_envelope = patch.clone();
            by_envelope.aux_envelope.amount = 0.8;
            by_envelope.aux_envelope.destination = target;
            assert!(the_cutoff_moves(&by_envelope), "envelope 3 on {target:?}");
        }

        // LFO 2 is at zero too, and opened by a slot.
        let mut by_opened_lfo = patch.clone();
        by_opened_lfo.lfos[1].destination = ModDestination::Lfo1Amount;
        assert!(!the_cutoff_moves(&by_opened_lfo));
        by_opened_lfo.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Lfo2Amount,
            amount: 0.8,
        };
        assert!(the_cutoff_moves(&by_opened_lfo));

        // Its own output is zero, so it cannot open itself.
        let mut by_itself = patch.clone();
        by_itself.lfos[0].destination = ModDestination::LfoAllAmount;
        assert!(!PatchModulation::new(&by_itself).plan().any_modulation());
    }

    #[test]
    fn whatever_moves_the_amount_of_envelope_3_at_zero_makes_it_heard() {
        let mut patch = LayerPatch::default();
        patch.aux_envelope.destination = ModDestination::FilterCutoff;
        patch.aux_envelope.sustain = 1.0;
        patch.lfos[0].rate_hz = 5.0;
        assert!(!the_cutoff_moves(&patch));

        for target in [ModDestination::Env3Amount, ModDestination::EnvAllAmount] {
            let slot = ModMatrixSlot {
                enabled: true,
                source: ModSource::Dc,
                destination: target,
                amount: 0.8,
            };
            let mut by_slot = patch.clone();
            by_slot.mod_matrix.free_slots[0] = slot;
            assert!(the_cutoff_moves(&by_slot), "a slot on {target:?}");

            let mut by_lfo = patch.clone();
            by_lfo.lfos[0].depth = 0.8;
            by_lfo.lfos[0].destination = target;
            assert!(the_cutoff_moves(&by_lfo), "LFO 1 on {target:?}");

            // The slot opens envelope 3, which opens LFO 1.
            let mut in_turn = by_slot.clone();
            in_turn.aux_envelope.destination = ModDestination::Lfo1Amount;
            in_turn.lfos[0].destination = ModDestination::FilterCutoff;
            assert!(the_cutoff_moves(&in_turn), "in turn, from {target:?}");
        }

        // Its own output is zero, so it cannot open itself.
        let mut by_itself = patch.clone();
        by_itself.aux_envelope.destination = ModDestination::Env3Amount;
        assert!(!PatchModulation::new(&by_itself).plan().any_modulation());
    }

    #[test]
    fn a_lone_lfo_route_to_the_cutoff_keeps_its_rounding() {
        let (mut block, mut patch_modulation) = test_block(48_000.0, &LayerPatch::default());
        block.set_lfo_depth(0, 1.0);
        block.set_lfo_rate_hz(0, 7.0);
        patch_modulation.set_lfo_depth(0, 1.0);
        patch_modulation.set_mod_route(
            ModRoute::Free(0),
            true,
            ModSource::Lfo1,
            ModDestination::FilterCutoff,
            0.49,
        );
        for sample in 0..64 {
            let context = modulation_context(sample);
            let modulation = modulation_step_compiled(&mut block, &patch_modulation, context);
            let depth = VoicesVecF32::splat(0.49 * LFO_CUTOFF_DEPTH_SEMITONES);
            assert_lanes_equal(
                modulation.filter_cutoff.lanes,
                VoicesVecF32::ZERO + block.lfos()[0].output() * depth,
            );
        }

        patch_modulation.set_mod_route(
            ModRoute::Free(1),
            true,
            ModSource::ModWheel,
            ModDestination::Pan,
            0.5,
        );
        assert_eq!(patch_modulation.plan().single_lfo_to_cutoff(), None);
    }

    #[test]
    fn lfo_dedicated_osc_freq_scale_reaches_one_octave_at_amount_96() {
        let mut modulation = VoiceModulation::default();
        modulation.apply_destination(
            ModDestination::Osc1Frequency,
            VoicesVecF32::splat(96.0 / 127.0),
            OscFreqPitchScale::Lfo,
        );
        let semitones = modulation.oscillators.osc1_frequency_semitones.lane(0);
        assert!(
            (semitones - 12.0).abs() < 1.0e-3,
            "LFO depth 96/127 at unit output should reach one octave, got {semitones}"
        );
    }

    #[test]
    fn dedicated_lfo_route_uses_lfo_pitch_scale() {
        let (mut block, mut patch_modulation) = test_block(48_000.0, &LayerPatch::default());
        block.set_lfo_depth(0, 1.0);
        block.set_lfo_destination(0, ModDestination::Osc1Frequency);
        patch_modulation.set_lfo_depth(0, 1.0);
        patch_modulation.set_lfo_destination(0, ModDestination::Osc1Frequency);
        let route = patch_modulation
            .plan()
            .routes(RouteStage::Voice)
            .iter()
            .find(|route| route.destination() == ModDestination::Osc1Frequency)
            .expect("dedicated LFO route");
        assert_eq!(route.osc_freq_pitch_scale(), OscFreqPitchScale::Lfo);
    }

    #[test]
    fn matrix_osc_freq_reaches_one_octave_at_amount_24() {
        let (mut block, mut patch_modulation) = test_block(48_000.0, &LayerPatch::default());
        patch_modulation.set_mod_route(
            ModRoute::Free(0),
            true,
            ModSource::Dc,
            ModDestination::Osc1Frequency,
            24.0 / 127.0,
        );

        let context = modulation_context(0);
        let modulation = modulation_step_compiled(&mut block, &patch_modulation, context);
        let semitones = modulation.oscillators.osc1_frequency_semitones.lane(0);
        assert!(
            (semitones - 12.0).abs() < 1.0e-3,
            "matrix amount 24 should reach one octave, got {semitones}"
        );
    }

    #[test]
    fn matrix_note_number_amount_256_follows_the_keyboard() {
        let (_, mut patch_modulation) = test_block(48_000.0, &LayerPatch::default());
        for (slot, raw) in [127.0, 127.0, 2.0].into_iter().enumerate() {
            patch_modulation.set_mod_route(
                ModRoute::Free(slot),
                true,
                ModSource::NoteNumber,
                ModDestination::Osc1Frequency,
                raw / 127.0,
            );
        }

        for note in [36, 60, 96] {
            let (mut block, _) = test_block(48_000.0, &LayerPatch::default());
            block.note_on(0, note, 1.0, false);
            let modulation =
                modulation_step_compiled(&mut block, &patch_modulation, modulation_context(0));
            let semitones = modulation.oscillators.osc1_frequency_semitones.lane(0);
            assert!(
                (semitones - f32::from(note)).abs() < 1.0e-3,
                "note {note} should add {note} semitones, got {semitones}"
            );
        }
    }

    #[test]
    fn matrix_route_uses_matrix_pitch_scale() {
        let (mut block, mut patch_modulation) = test_block(48_000.0, &LayerPatch::default());
        patch_modulation.set_mod_route(
            ModRoute::Free(0),
            true,
            ModSource::Lfo1,
            ModDestination::Osc1Frequency,
            24.0 / 127.0,
        );
        block.set_lfo_depth(0, 1.0);
        let route = patch_modulation
            .plan()
            .routes(RouteStage::Voice)
            .iter()
            .find(|route| route.destination() == ModDestination::Osc1Frequency)
            .expect("matrix LFO route");
        assert_eq!(route.osc_freq_pitch_scale(), OscFreqPitchScale::Matrix);

        let mut modulation = VoiceModulation::default();
        modulation.apply_destination(
            ModDestination::Osc1Frequency,
            VoicesVecF32::splat(24.0 / 127.0),
            OscFreqPitchScale::Matrix,
        );
        let semitones = modulation.oscillators.osc1_frequency_semitones.lane(0);
        assert!(
            (semitones - 12.0).abs() < 1.0e-3,
            "matrix amount 24/127 at unit output should reach one octave, got {semitones}"
        );
    }

    fn pan_lanes_reference(
        block: &VoiceBlock,
        lanes: VoicesVecF32,
        pan_mod: VoicesVecF32,
    ) -> (f32, f32) {
        let voice_position = VoicesVecF32::from_array(block.lanes().pan_positions_array());
        let position = match block.pan().mod_mode() {
            PanModMode::Alternate => {
                let spread = (VoicesVecF32::splat(block.pan().spread()) + pan_mod)
                    .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
                voice_position * spread
            }
            PanModMode::Fixed => (voice_position * VoicesVecF32::splat(block.pan().spread())
                + pan_mod)
                .clamp(VoicesVecF32::splat(-1.0), VoicesVecF32::splat(1.0)),
        };
        let angle = (position + VoicesVecF32::splat(1.0))
            * VoicesVecF32::splat(core::f32::consts::FRAC_PI_4);
        let (sin, cos) = angle.sin_cos();

        ((lanes * cos).reduce_add(), (lanes * sin).reduce_add())
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn pan_lanes_matches_rev2_mode_equations() {
        let lanes = VoicesVecF32::from_fn(|i| [0.75, -0.25, 0.125, -0.0625][i % 4]);
        let mut block = VoiceBlock::new(44_100.0);

        block.set_pan_spread(1.0);
        block.note_on(0, 60, 1.0, false);
        let expected = pan_lanes_reference(&block, lanes, VoicesVecF32::splat(0.75));
        let actual = block.pan_lanes(lanes, VoicesVecF32::splat(0.75));
        assert_eq!(actual.0.to_bits(), expected.0.to_bits());
        assert_eq!(actual.1.to_bits(), expected.1.to_bits());

        block.set_pan_mod_mode(PanModMode::Fixed);
        let expected = pan_lanes_reference(&block, lanes, VoicesVecF32::splat(-0.25));
        let actual = block.pan_lanes(lanes, VoicesVecF32::splat(-0.25));
        assert_eq!(actual.0.to_bits(), expected.0.to_bits());
        assert_eq!(actual.1.to_bits(), expected.1.to_bits());
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn a_single_voice_keeps_its_physical_pan_position() {
        let lanes = VoicesVecF32::from_fn(|i| if i == 0 { 1.0 } else { 0.0 });
        let mut block = VoiceBlock::new(44_100.0);
        block.set_pan_spread(1.0);

        let (left, right) = block.pan_lanes(lanes, VoicesVecF32::ZERO);

        assert!(
            left.abs() < 1.0e-6,
            "voice 1 should be hard right, got {left}"
        );
        assert!(
            (right - 1.0).abs() < 1.0e-6,
            "voice 1 right gain was {right}"
        );
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn alternate_modulation_changes_width_and_fixed_modulation_translates() {
        let lanes = VoicesVecF32::from_fn(|i| [1.0, 1.0, 0.0, 0.0][i % 4]);
        let mut block = VoiceBlock::new(44_100.0);
        block.set_pan_spread(0.5);

        let alternate = block.pan_lanes(lanes, VoicesVecF32::splat(0.25));
        assert!((alternate.0 - alternate.1).abs() < 1.0e-6);

        block.set_pan_mod_mode(PanModMode::Fixed);
        let fixed = block.pan_lanes(lanes, VoicesVecF32::splat(0.25));
        assert!(
            fixed.1 > fixed.0,
            "positive Fixed modulation should move the program right"
        );
    }

    #[test]
    fn matrix_route_can_modulate_lfo_frequency_before_lfo_outputs_are_used() {
        fn lfo2_peak(matrix_enabled: bool) -> f32 {
            let (mut block, mut patch_modulation) = test_block(100.0, &LayerPatch::default());
            block.set_lfo_rate_hz(0, 1.0);
            block.set_lfo_depth(0, 1.0);
            block.set_lfo_waveform(0, LfoWaveform::Square);
            block.set_lfo_rate_hz(1, 0.1);
            block.set_lfo_depth(1, 1.0);
            block.set_lfo_waveform(1, LfoWaveform::Saw);
            patch_modulation.set_lfo_depth(0, 1.0);
            patch_modulation.set_lfo_depth(1, 1.0);
            patch_modulation.set_mod_route(
                ModRoute::Free(0),
                matrix_enabled,
                ModSource::Lfo1,
                ModDestination::Lfo2Frequency,
                1.0,
            );
            block.refresh_lfo_engines();

            let mut peak = 0.0f32;
            for _ in 0..64 {
                voice_block_next(&mut block, &patch_modulation);
                peak = peak.max(block.lfos()[1].output().lane(0));
            }
            peak
        }

        let static_peak = lfo2_peak(false);
        let modulated_peak = lfo2_peak(true);

        assert!(
            modulated_peak > static_peak + 0.25,
            "LFO1 -> LFO2 Frequency should accelerate LFO2 before it modulates downstream destinations, static {static_peak}, modulated {modulated_peak}"
        );
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn aux_envelope_route_can_modulate_lfo_frequency_as_internal_route() {
        fn lfo2_peak(aux_enabled: bool) -> f32 {
            let (mut block, mut patch_modulation) = test_block(100.0, &LayerPatch::default());
            block.set_lfo_rate_hz(1, 0.1);
            block.set_lfo_depth(1, 1.0);
            block.set_lfo_waveform(1, LfoWaveform::Saw);
            patch_modulation.set_lfo_depth(1, 1.0);
            patch_modulation.set_aux_destination(if aux_enabled {
                ModDestination::Lfo2Frequency
            } else {
                ModDestination::Off
            });
            patch_modulation.set_aux_amount(1.0);
            block.set_aux_attack(0.0005);
            block.set_aux_decay(5.0);
            block.set_aux_sustain(1.0);
            block.note_on(0, 60, 1.0, false);
            block.refresh_lfo_engines();

            let mut peak = 0.0f32;
            for _ in 0..64 {
                voice_block_next(&mut block, &patch_modulation);
                peak = peak.max(block.lfos()[1].output().lane(0));
            }
            peak
        }

        let static_peak = lfo2_peak(false);
        let modulated_peak = lfo2_peak(true);

        assert!(
            modulated_peak > static_peak * 1.5,
            "Aux Envelope -> LFO2 Frequency should share the pre-LFO route phase, static {static_peak}, modulated {modulated_peak}"
        );
    }

    #[test]
    fn pan_spread_creates_stereo_separation() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::PanSpread),
            1.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        let mut left_sum = 0.0;
        let mut right_sum = 0.0;
        let mut diff_sum = 0.0;
        let frames = 4096;
        let mut ctx = noctum_core::create_render_context!();
        for _ in 0..frames {
            let (left, right) = voices.next(&mut ctx);
            left_sum += left * left;
            right_sum += right * right;
            let diff = left - right;
            diff_sum += diff * diff;
        }
        let left = (left_sum / frames as f32).sqrt();
        let right = (right_sum / frames as f32).sqrt();
        let difference = (diff_sum / frames as f32).sqrt();

        assert!(
            difference > left.max(right) * 0.5,
            "two voices should create stereo difference at full spread, left {left}, right {right}, diff {difference}"
        );
    }

    #[test]
    fn pan_spread_pans_a_single_voice_to_its_physical_position() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::PanSpread),
            1.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let (left, right) = stereo_rms(&mut voices, 4096);

        assert!(
            right > left * 100.0,
            "physical voice 1 should pan right at full spread, left {left}, right {right}"
        );
    }

    #[test]
    fn pan_lfo_modulates_spread_width_instead_of_offset() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::PanSpread),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
            3.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::Pan.index() as f32,
        ));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        let (left, right) = stereo_rms(&mut voices, 4096);

        assert!(
            (left - right).abs() < left.max(right) * 0.1,
            "positive pan modulation should widen alternating voices symmetrically, left {left}, right {right}"
        );
    }

    #[test]
    fn repeated_notes_advance_through_physical_voice_pan_positions() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::PanSpread),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            0.0005,
        ));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let (first_left, first_right) = stereo_rms(&mut voices, 2048);
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        process_frames(&mut voices, 512);

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let (second_left, second_right) = stereo_rms(&mut voices, 2048);

        assert!(
            first_right > first_left * 100.0,
            "physical voice 1 should pan right, left {first_left}, right {first_right}"
        );
        assert!(
            second_left > second_right * 100.0,
            "physical voice 2 should pan left, left {second_left}, right {second_right}"
        );
    }

    #[test]
    fn oscillator_tuning_param_does_not_replace_midi_note() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
            72.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });

        voices.update_oscillator_controls();
        let block = voices
            .iter()
            .find(|block| block.lanes().gates_array().iter().any(|gate| *gate))
            .unwrap();
        let lane = block
            .lanes()
            .gates_array()
            .iter()
            .position(|gate| *gate)
            .unwrap();
        let expected = noctum_core::tuning::midi_to_hz(112);
        let osc1_freq = block.source().osc1_frequency_hz().lane(lane);
        assert_eq!(block.lanes().note(lane), 64);
        assert!(
            (osc1_freq - expected).abs() < 0.1,
            "osc1 should track MIDI note + (freq - 24), got {} expected {expected}",
            osc1_freq
        );
    }

    #[test]
    fn oscillator_frequency_and_fine_tune_use_natural_units_and_clamp() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
            240.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune),
            99.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 24,
            velocity: 1.0,
        });

        voices.update_oscillator_controls();
        let block = voices
            .iter()
            .find(|block| block.lanes().gates_array().iter().any(|gate| *gate))
            .unwrap();
        let lane = block
            .lanes()
            .gates_array()
            .iter()
            .position(|gate| *gate)
            .unwrap();
        assert!(
            (block.source().params().osc1.frequency_semitones - 120.0).abs() < f32::EPSILON,
            "osc1 frequency param should clamp to 120"
        );
        assert!(
            (block.source().params().osc1.fine_tune_cents - 50.0).abs() < f32::EPSILON,
            "osc1 fine tune should clamp to +50 cents"
        );
        let expected = noctum_core::tuning::midi_to_hz(120) * 2.0f32.powf(50.0 / 1200.0);
        let osc1_freq = block.source().osc1_frequency_hz().lane(lane);

        assert!(
            (osc1_freq - expected).abs() < 0.5,
            "note 24 + clamped freq 120 should be MIDI 120 +50c, got {osc1_freq}, expected {expected}"
        );
    }

    #[test]
    fn osc_mix_is_canonical_balance_control() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper(HesperParam::Mix),
            0.25,
        ));

        let params = voices[0].source.params();
        assert_eq!(params.osc_mix, 0.25);
    }

    #[test]
    fn osc_slop_zero_is_stable_and_full_slop_offsets_lanes() {
        let mut stable = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        stable.update_oscillator_controls();
        for note in [60, 64, 67, 72] {
            stable.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        stable.update_oscillator_controls();
        let stable_block = &stable[0];
        for lane in 0..VOICES_PER_BLOCK {
            let expected =
                noctum_core::tuning::midi_to_hz(stable_block.lanes().notes_array()[lane]);
            let freq = stable_block.source().osc1_frequency_hz().lane(lane);
            assert!(
                (freq - expected).abs() < 0.1,
                "slop 0 should not detune lane {lane}, got {freq}, expected {expected}"
            );
        }

        let mut sloppy = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        sloppy.handle_control(ControlMessage::edit_param(
            ParamId::hesper(HesperParam::Slop),
            1.0,
        ));
        sloppy.update_oscillator_controls();
        for note in [60, 64, 67, 72] {
            sloppy.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        sloppy.update_oscillator_controls();
        let sloppy_block = &sloppy[0];
        let offsets: VoicesArrayOf<f32> = core::array::from_fn(|lane| {
            let expected =
                noctum_core::tuning::midi_to_hz(sloppy_block.lanes().notes_array()[lane]);
            sloppy_block.source().osc1_frequency_hz().lane(lane) - expected
        });

        assert!(
            offsets.iter().any(|offset| offset.abs() > 0.01),
            "full slop should offset at least one lane, offsets {offsets:?}"
        );
    }

    #[test]
    fn clearing_osc_slop_restores_intended_frequency() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper(HesperParam::Slop),
            1.0,
        ));
        for note in [60, 64, 67, 72] {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper(HesperParam::Slop),
            0.0,
        ));
        voices.update_oscillator_controls();
        let block = &voices[0];
        for lane in 0..VOICES_PER_BLOCK {
            let expected = noctum_core::tuning::midi_to_hz(block.lanes().notes_array()[lane]);
            let freq = block.source().osc1_frequency_hz().lane(lane);
            assert!(
                (freq - expected).abs() < 0.1,
                "clearing slop should restore lane {lane}, got {freq}, expected {expected}"
            );
        }
    }

    #[test]
    fn note_reset_flags_are_routed_to_oscillators() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::NoteReset),
            1.0,
        ));

        let params = voices[0].source.params();
        assert!(!params.osc1.note_reset);
        assert!(params.osc2.note_reset);
    }

    #[test]
    fn hard_sync_param_is_routed_to_oscillators() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper(HesperParam::HardSync),
            1.0,
        ));

        assert!(voices[0].source.params().sync);
    }

    #[test]
    fn aux_envelope_to_oscillator_frequency_modulates_pitch() {
        let mut voices = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::AuxEnv(AuxEnvParam::Destination),
            ModDestination::Osc1Frequency.index() as f32,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Amount),
            24.0 / 127.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Attack),
            0.0005,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Decay),
            5.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Sustain),
            1.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        process_frames(&mut voices, 1_000);

        let block = &voices[0];
        let freq = block.source().osc1_frequency_hz().lane(0);
        let expected = noctum_core::tuning::midi_to_hz(72);
        assert!(
            (freq - expected).abs() < 5.0,
            "matrix-scale aux pitch at amount 24 should raise osc1 by about one octave, got {freq}, expected {expected}"
        );
    }

    #[test]
    fn aux_repeat_keeps_envelope_cycling_while_held() {
        let mut repeating = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(1_000.0);
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::AuxEnv(AuxEnvParam::Destination),
            ModDestination::FilterCutoff.index() as f32,
        ));
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Amount),
            1.0,
        ));
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Attack),
            0.001,
        ));
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Decay),
            0.001,
        ));
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Sustain),
            0.5,
        ));
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Aux, EnvParam::Release),
            0.001,
        ));
        repeating.handle_control(ControlMessage::edit_param(
            ParamId::AuxEnv(AuxEnvParam::Loop),
            1.0,
        ));
        repeating.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let first = repeating[0].aux_mut().envelope_next().lane(0);
        let reset = repeating[0].aux_mut().envelope_next().lane(0);
        let second = repeating[0].aux_mut().envelope_next().lane(0);

        assert!(first > 0.9);
        assert_eq!(reset, 0.0);
        assert!(second > 0.9);

        repeating.handle_control(ControlMessage::NoteOff { note: 60 });
        assert_eq!(repeating[0].aux_mut().envelope_next().lane(0), 0.0);
        assert!(repeating[0].aux().envelope_is_idle_lane(0));
    }

    #[test]
    fn vca_initial_level_at_one_ignores_amp_envelope_amount() {
        let mut drone = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::Level),
            1.0,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            0.0,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            0.0,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.001,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            1.0,
        ));
        drone.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut drone, 4_096);
        let (drone_left, _) = stereo_rms(&mut drone, 4_096);
        assert!(
            drone_left > 0.05,
            "full VCA level should bypass amp envelope amount, RMS {drone_left}"
        );

        let mut gated = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        gated.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::Level),
            0.0,
        ));
        gated.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            0.0,
        ));
        gated.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            0.0,
        ));
        gated.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.001,
        ));
        gated.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            1.0,
        ));
        gated.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut gated, 4_096);
        let (gated_left, _) = stereo_rms(&mut gated, 4_096);
        assert!(
            gated_left < 0.001,
            "zero VCA level and envelope amount should be silent, RMS {gated_left}"
        );

        let mut enveloped = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        enveloped.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::Level),
            0.0,
        ));
        enveloped.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            1.0,
        ));
        enveloped.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            0.0,
        ));
        enveloped.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.001,
        ));
        enveloped.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            1.0,
        ));
        enveloped.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut enveloped, 4_096);
        let (enveloped_left, _) = stereo_rms(&mut enveloped, 4_096);
        assert!(
            enveloped_left > 0.05,
            "zero VCA level with full envelope amount should still gate audibly, RMS {enveloped_left}"
        );
    }

    #[test]
    fn vca_initial_level_keeps_drone_rendering_after_amp_release() {
        let mut drone = TestLayerEngine::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::Level),
            0.25,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            1.0,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        drone.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            0.0005,
        ));
        drone.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut drone, 512);
        drone.handle_control(ControlMessage::NoteOff { note: 60 });
        process_frames(&mut drone, 512);

        assert!(drone[0].envelopes().amp.is_idle_lane(0));
        assert!(!drone[0].is_lane_silent(0));
        let (left, _) = stereo_rms(&mut drone, 4_096);
        assert!(
            left > 0.01,
            "VCA bias should remain audible after the amp envelope release, RMS {left}"
        );
    }

    #[test]
    fn voice_reuse_fades_vca_bias_out_and_back_in() {
        let mut patch = LayerPatch::default();
        patch.amplifier.initial_level = 1.0;
        patch.amplifier.env_amount = 0.0;
        let (mut block, modulation) = test_block(44_100.0, &patch);
        block.note_on(0, 60, 1.0, false);
        for _ in 0..221 {
            voice_block_next(&mut block, &modulation);
        }
        let gains = block.lanes().lifecycle_gains_array();
        assert_eq!(gains[0], 1.0);
        for gain in gains.iter().skip(1) {
            assert_eq!(*gain, 0.0);
        }

        block.schedule_note_on(0, 64, 1.0, false);
        for _ in 0..221 {
            voice_block_next(&mut block, &modulation);
        }
        assert!(block.has_pending_note(0));
        assert_eq!(block.lanes().lifecycle_gains_array()[0], 0.0);

        voice_block_next(&mut block, &modulation);
        assert!(!block.has_pending_note(0));
        let fade_in_start = block.lanes().lifecycle_gains_array()[0];
        assert!(fade_in_start > 0.0 && fade_in_start < 0.001);
        for _ in 1..221 {
            voice_block_next(&mut block, &modulation);
        }
        assert_eq!(block.lanes().lifecycle_gains_array()[0], 1.0);
    }

    /// The phased render counts on a silent lane staying silent.
    #[test]
    fn a_note_released_before_its_fade_in_is_not_silent() {
        let mut patch = LayerPatch::default();
        patch.amplifier.initial_level = 1.0;
        let (mut block, modulation) = test_block(44_100.0, &patch);
        block.note_on(0, 60, 1.0, false);
        block.note_off(60);
        assert_eq!(block.lanes().lifecycle_gains_array()[0], 0.0);
        for _ in 0..500 {
            assert!(!block.is_lane_silent(0));
            voice_block_next(&mut block, &modulation);
        }
    }

    #[test]
    fn lifecycle_fade_on_wide_pulse_does_not_create_dc_click() {
        let sample_rate = 44_100.0;
        let mut patch = LayerPatch::default();
        patch.osc1.waveform = 3;
        patch.osc1.enabled = true;
        patch.osc1.shape_mod = 0.67;
        patch.osc2.enabled = false;
        patch.osc_mix = 0.0;
        patch.sub_osc_level = 0.0;
        patch.noise_level = 0.0;
        patch.filter.cutoff = 8_000.0;
        patch.filter.resonance = 0.0;
        patch.amplifier.initial_level = 1.0;
        patch.amplifier.env_amount = 0.0;
        let (mut block, modulation) = test_block(sample_rate, &patch);
        block.note_on(0, 96, 1.0, false);

        let settle = (sample_rate * 0.25) as usize;
        for _ in 0..settle {
            voice_block_next(&mut block, &modulation);
        }

        block.schedule_note_on(0, 100, 1.0, false);
        let fade_samples = block.lifecycle_shutdown_samples() as usize;
        let mut fade_sum = 0.0;
        for _ in 0..fade_samples {
            let (left, right) = voice_block_next(&mut block, &modulation);
            fade_sum += left + right;
        }
        let fade_mean = fade_sum / (2.0 * fade_samples as f32);
        assert!(
            fade_mean.abs() < 0.05,
            "lifecycle fade of a DC-blocked signal should not invent a DC click, mean={fade_mean}"
        );
    }

    #[test]
    fn amp_gain_step_on_wide_pulse_does_not_create_dc_click() {
        let sample_rate = 44_100.0;
        let mut patch = LayerPatch::default();
        patch.osc1.waveform = 3;
        patch.osc1.enabled = true;
        patch.osc1.shape_mod = 0.67;
        patch.osc2.enabled = false;
        patch.osc_mix = 0.0;
        patch.sub_osc_level = 0.0;
        patch.noise_level = 0.0;
        patch.filter.cutoff = 8_000.0;
        patch.filter.resonance = 0.0;
        patch.amplifier.env_amount = 1.0;
        patch.amplifier.eg_attack = 0.0005;
        patch.amplifier.eg_decay = 0.0005;
        patch.amplifier.eg_sustain = 1.0;
        let (mut block, modulation) = test_block(sample_rate, &patch);
        block.note_on(0, 96, 1.0, false);

        let settle = (sample_rate * 0.25) as usize;
        for _ in 0..settle {
            voice_block_next(&mut block, &modulation);
        }

        block.set_param(ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.25);
        let measure = (sample_rate * 0.005) as usize;
        let mut sum = 0.0;
        for _ in 0..measure {
            let (left, right) = voice_block_next(&mut block, &modulation);
            sum += left + right;
        }
        let mean = sum / (2.0 * measure as f32);
        assert!(
            mean.abs() < 0.05,
            "amp sustain steps after DC blocking should not invent a DC click, mean={mean}"
        );
    }

    #[test]
    fn live_amp_env_amount_step_ramps_gain_instead_of_jumping() {
        let sample_rate = 44_100.0;
        let mut patch = LayerPatch::default();
        patch.osc1.enabled = true;
        patch.osc2.enabled = false;
        patch.amplifier.env_amount = 0.0;
        patch.amplifier.eg_attack = 0.0005;
        patch.amplifier.eg_decay = 0.0005;
        patch.amplifier.eg_sustain = 1.0;
        let (mut block, modulation) = test_block(sample_rate, &patch);
        block.note_on(0, 60, 1.0, false);

        let settle = (sample_rate * 0.05) as usize;
        for _ in 0..settle {
            voice_block_next(&mut block, &modulation);
        }

        block.set_param(ParamId::Env(EnvId::Amp, EnvParam::Amount), 1.0);
        let (left_before, _) = voice_block_next(&mut block, &modulation);
        let (left_after, _) = voice_block_next(&mut block, &modulation);
        let step = (left_after - left_before).abs();
        assert!(
            step < 0.2,
            "live amp env amount step should ramp gradually, per-sample step={step}"
        );
    }

    #[test]
    fn patch_load_snaps_amp_env_amount_without_ramp() {
        let sample_rate = 44_100.0;
        let mut patch = LayerPatch::default();
        patch.osc1.enabled = true;
        patch.osc2.enabled = false;
        patch.amplifier.env_amount = 0.0;
        patch.amplifier.eg_attack = 0.0005;
        patch.amplifier.eg_decay = 0.0005;
        patch.amplifier.eg_sustain = 1.0;
        let (mut block, modulation) = test_block(sample_rate, &patch);
        block.note_on(0, 60, 1.0, false);

        let settle = (sample_rate * 0.05) as usize;
        for _ in 0..settle {
            voice_block_next(&mut block, &modulation);
        }

        block.set_param(ParamId::Env(EnvId::Amp, EnvParam::Amount), 1.0);
        for _ in 0..64 {
            voice_block_next(&mut block, &modulation);
        }

        patch.amplifier.env_amount = 0.25;
        block.apply_voice_patch(&patch);
        let (snapped, _) = voice_block_next(&mut block, &modulation);
        let (next, _) = voice_block_next(&mut block, &modulation);
        let step = (next - snapped).abs();
        assert!(
            step < snapped.abs() * 0.2 + 1e-4,
            "patch load should snap amp env amount instead of continuing the prior ramp, snapped={snapped}, next={next}"
        );
    }

    #[test]
    fn filter_envelope_amount_opens_closed_filter() {
        let mut with_env = VoiceBlock::new(44_100.0);
        with_env.set_param(ParamId::Filter(FilterParam::Cutoff), 112.0);
        with_env.set_param(ParamId::Env(EnvId::Filter, EnvParam::Amount), 1.0);
        with_env.set_param(ParamId::Env(EnvId::Filter, EnvParam::Attack), 0.0005);
        with_env.set_param(ParamId::Env(EnvId::Filter, EnvParam::Decay), 5.0);
        with_env.set_param(ParamId::Env(EnvId::Filter, EnvParam::Sustain), 1.0);
        with_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Amount), 1.0);
        with_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.0005);
        with_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Decay), 0.0005);
        with_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Sustain), 1.0);
        with_env.set_param(ParamId::hesper(HesperParam::Mix), 0.0);
        with_env.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.0);
        with_env.set_param(ParamId::hesper(HesperParam::SubLevel), 0.0);
        assert!((with_env.filter().env_amount().lane(0) - 1.0).abs() < 1e-6);

        let mut without_env = VoiceBlock::new(44_100.0);
        without_env.set_param(ParamId::Filter(FilterParam::Cutoff), 112.0);
        without_env.set_param(ParamId::Env(EnvId::Filter, EnvParam::Amount), 0.0);
        without_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Amount), 1.0);
        without_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.0005);
        without_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Decay), 0.0005);
        without_env.set_param(ParamId::Env(EnvId::Amp, EnvParam::Sustain), 1.0);
        without_env.set_param(ParamId::hesper(HesperParam::Mix), 0.0);
        without_env.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.0);
        without_env.set_param(ParamId::hesper(HesperParam::SubLevel), 0.0);

        with_env.note_on(0, 60, 1.0, false);
        without_env.note_on(0, 60, 1.0, false);
        let modulation = PatchModulation::default();
        let mut with_sum = 0.0f32;
        let mut without_sum = 0.0f32;
        for _ in 0..2048 {
            with_sum += voice_block_next(&mut with_env, &modulation).0.powi(2);
            without_sum += voice_block_next(&mut without_env, &modulation).0.powi(2);
        }
        let with_rms = (with_sum / 2048.0).sqrt();
        let without_rms = (without_sum / 2048.0).sqrt();
        assert!(
            with_rms > without_rms * 1.5,
            "with_env {with_rms}, without_env {without_rms}"
        );
    }

    #[test]
    fn dc_modulation_shortens_aux_attack_time() {
        let sample_rate = 48_000.0;
        let mut baseline_patch = LayerPatch::default();
        baseline_patch.aux_envelope.attack = 5.0;
        baseline_patch.aux_envelope.decay = 0.0;
        baseline_patch.aux_envelope.sustain = 1.0;

        let mut modulated_patch = baseline_patch.clone();
        modulated_patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Env3Attack,
            amount: -1.0,
        };

        let (mut baseline, baseline_mod) = test_block(sample_rate, &baseline_patch);
        let (mut modulated, modulated_mod) = test_block(sample_rate, &modulated_patch);
        baseline.note_on(0, 60, 1.0, false);
        modulated.note_on(0, 60, 1.0, false);
        voice_block_next(&mut baseline, &baseline_mod);
        voice_block_next(&mut modulated, &modulated_mod);

        assert!(
            modulated.configured_aux_attack_seconds(0)
                < baseline.configured_aux_attack_seconds(0) * 0.1,
            "baseline={}, modulated={}",
            baseline.configured_aux_attack_seconds(0),
            modulated.configured_aux_attack_seconds(0)
        );
    }

    fn param_test_context() -> ModSignalContext<'static> {
        ModSignalContext {
            performance: PerformanceModulation::default(),
            velocities: VoicesVecF32::ZERO,
            filter_env: VoicesVecF32::ZERO,
            amp_env: VoicesVecF32::ZERO,
            aux_env: VoicesVecF32::ZERO,
            aux_signal: VoicesVecF32::ZERO,
        }
    }

    #[test]
    fn mod_amount_route_opens_zero_amount_slot() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::FilterCutoff,
            amount: 0.0,
        };
        patch.mod_matrix.free_slots[1] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Mod1Amount,
            amount: 0.5,
        };
        let (block, modulation) = test_block(48_000.0, &patch);
        let mut context = param_test_context();
        context.velocities = VoicesVecF32::splat(1.0);

        let (_, amounts) = block.evaluate_param_routes(&modulation, context);
        assert!((amounts[0].lane(0) - 0.5).abs() < 1.0e-6);

        let mut lfo_modulation = VoiceModulation::default();
        block.apply_voice_routes(&modulation, &mut lfo_modulation, context, &amounts);
        let cutoff = lfo_modulation.filter_cutoff.lanes.lane(0);
        assert!(
            (cutoff - 0.5 * LFO_CUTOFF_DEPTH_SEMITONES).abs() < 1.0e-4,
            "opened slot cutoff contribution was {cutoff}"
        );
    }

    #[test]
    fn mod_amount_route_updates_sibling_param_route_same_frame() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Env3Attack,
            amount: 0.5,
        };
        patch.mod_matrix.free_slots[1] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Mod1Amount,
            amount: 0.5,
        };
        let (block, modulation) = test_block(48_000.0, &patch);

        let (param, _) = block.evaluate_param_routes(&modulation, param_test_context());
        let aux_attack = param.envelope_time[EnvelopeTimeTarget::AuxAttack.index()];
        assert!((aux_attack.lane(0) - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn set_param_updates_param_modulation_bases() {
        let mut patch = LayerPatch::default();
        patch.aux_envelope.attack = 5.0;
        let (mut block, _) = test_block(48_000.0, &patch);
        let before = block.param_bases_aux_attack_raw();

        block.set_param(ParamId::Env(EnvId::Aux, EnvParam::Attack), 2.0);

        let after = block.param_bases_aux_attack_raw();
        assert_ne!(before, after);
        assert_eq!(
            after,
            crate::instrument::units::attack_decay_raw(2.0),
            "set_param should refresh param-mod bases, not only the envelope DSP"
        );
    }

    #[test]
    fn note_number_param_route_is_per_lane() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::NoteNumber,
            destination: ModDestination::Env3Attack,
            amount: 1.0,
        };
        let (mut block, modulation) = test_block(48_000.0, &patch);
        block.note_on(0, 60, 1.0, false);
        if VOICES_PER_BLOCK > 1 {
            block.note_on(1, 64, 1.0, false);
        }

        let (param, _) = block.evaluate_param_routes(&modulation, param_test_context());
        let delta = param.envelope_time[EnvelopeTimeTarget::AuxAttack.index()]
            .into_array::<VOICES_PER_BLOCK>();
        for (lane, delta) in delta.into_iter().enumerate() {
            let note = if lane == 1 { 64.0 } else { 60.0 };
            assert!(
                (delta - note / 128.0).abs() < 1.0e-6,
                "lane {lane} delta {delta} expected {}",
                note / 128.0
            );
        }
    }

    #[test]
    fn osc_slop_param_route_skips_envelope_time_writes() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::OscSlop,
            amount: 0.5,
        };
        let (mut block, modulation) = test_block(48_000.0, &patch);
        block.note_on(0, 60, 1.0, false);
        for _ in 0..8 {
            voice_block_next(&mut block, &modulation);
        }
        assert_eq!(block.envelope_time_writes, 0);
    }

    #[test]
    fn constant_envelope_time_modulation_writes_coefficients_once() {
        let mut patch = LayerPatch::default();
        patch.aux_envelope.attack = 5.0;
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::Env3Attack,
            amount: -1.0,
        };
        let (mut block, modulation) = test_block(48_000.0, &patch);
        block.note_on(0, 60, 1.0, false);
        for _ in 0..8 {
            voice_block_next(&mut block, &modulation);
        }
        assert_eq!(block.envelope_time_writes, 1);
    }

    #[test]
    fn envelope_time_returns_to_base_when_modulation_drops() {
        let mut patch = LayerPatch::default();
        patch.aux_envelope.attack = 5.0;
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Breath,
            destination: ModDestination::Env3Attack,
            amount: -0.5,
        };
        let (mut block, modulation) = test_block(48_000.0, &patch);
        block.note_on(0, 60, 1.0, false);

        let mut performance = PerformanceModulation {
            breath: 1.0,
            ..Default::default()
        };
        let mut ctx = noctum_core::create_render_context!();
        block.next(performance, &modulation, &mut ctx);
        let modulated = block.configured_aux_attack_seconds(0);

        performance.breath = 0.0;
        block.next(performance, &modulation, &mut ctx);

        assert_eq!(block.envelope_time_writes, 2);
        assert!(modulated < 5.0);
        let restored = block.configured_aux_attack_seconds(0);
        let expected = attack_decay_seconds(crate::instrument::units::attack_decay_raw(5.0));
        assert!(
            (restored - expected).abs() < 1.0e-6,
            "restored={restored} expected={expected}"
        );
    }

    fn ascending_velocities() -> VoicesVecF32 {
        VoicesVecF32::from_fn(|lane| 0.1 * (lane + 1) as f32)
    }

    #[test]
    fn matrix_amounts_opened_by_amount_routes_are_per_lane() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::FilterCutoff,
            amount: 0.0,
        };
        patch.mod_matrix.free_slots[1] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::Mod1Amount,
            amount: 1.0,
        };
        let (block, modulation) = test_block(48_000.0, &patch);
        let mut context = param_test_context();
        context.velocities = ascending_velocities();

        let (_, amounts) = block.evaluate_param_routes(&modulation, context);
        let mut audio = VoiceModulation::default();
        block.apply_voice_routes(&modulation, &mut audio, context, &amounts);

        let velocities = context.velocities.into_array::<VOICES_PER_BLOCK>();
        let cutoff = audio.filter_cutoff.lanes.into_array::<VOICES_PER_BLOCK>();
        for lane in 0..VOICES_PER_BLOCK {
            assert!((amounts[0].lane(lane) - velocities[lane]).abs() < 1.0e-6);
            let expected = velocities[lane] * velocities[lane] * LFO_CUTOFF_DEPTH_SEMITONES;
            assert!(
                (cutoff[lane] - expected).abs() < 1.0e-3,
                "lane {lane} cutoff {} expected {expected}",
                cutoff[lane]
            );
        }
    }

    #[test]
    fn env_amount_param_route_resolves_per_lane() {
        let mut patch = LayerPatch::default();
        patch.filter.env_amount = 0.0;
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::LpFilterEnvAmount,
            amount: 1.0,
        };
        let (mut block, modulation) = test_block(48_000.0, &patch);
        let mut context = param_test_context();
        context.velocities = ascending_velocities();

        let (param, _) = block.evaluate_param_routes(&modulation, context);
        block.apply_param_modulation(&param);

        let expected = context.velocities.into_array::<VOICES_PER_BLOCK>();
        let actual = block.filter().env_amount().into_array::<VOICES_PER_BLOCK>();
        for lane in 0..VOICES_PER_BLOCK {
            assert!(
                (actual[lane] - expected[lane]).abs() < 1.0e-6,
                "lane {lane} env amount {} expected {}",
                actual[lane],
                expected[lane]
            );
        }
    }

    #[test]
    fn envelope_time_param_route_resolves_per_lane() {
        if VOICES_PER_BLOCK < 2 {
            return;
        }
        let mut patch = LayerPatch::default();
        patch.aux_envelope.attack = 5.0;
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::Env3Attack,
            amount: -0.5,
        };
        let (mut block, modulation) = test_block(48_000.0, &patch);
        let mut context = param_test_context();
        context.velocities = ascending_velocities();

        let (param, _) = block.evaluate_param_routes(&modulation, context);
        block.apply_param_modulation(&param);

        let times: VoicesArrayOf<f32> =
            core::array::from_fn(|lane| block.configured_aux_attack_seconds(lane));
        for pair in times.windows(2) {
            assert!(
                pair[1] < pair[0],
                "higher velocity lanes shorten the attack further, got {times:?}"
            );
        }
        assert_eq!(block.envelope_time_writes, 1);
    }

    #[test]
    fn dropping_param_routes_restores_base_amounts() {
        let mut patch = LayerPatch::default();
        patch.mod_matrix.free_slots[0] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Dc,
            destination: ModDestination::LpFilterEnvAmount,
            amount: 0.5,
        };
        let base_env_amount = patch.filter.env_amount;
        let (mut block, modulation) = test_block(48_000.0, &patch);
        voice_block_next(&mut block, &modulation);
        assert!(
            (block.filter().env_amount().lane(0) - (base_env_amount + 0.5).min(1.0)).abs() < 1.0e-6
        );

        let unmodulated = PatchModulation::new(&LayerPatch::default());
        voice_block_next(&mut block, &unmodulated);
        assert!(
            (block.filter().env_amount().lane(0) - base_env_amount).abs() < 1.0e-6,
            "base env amount must return once no param route remains"
        );
    }

    #[test]
    fn lfo_rate_modulation_is_per_lane() {
        if VOICES_PER_BLOCK < 2 {
            return;
        }
        let (mut block, mut modulation) = test_block(1_000.0, &LayerPatch::default());
        block.set_lfo_waveform(0, LfoWaveform::Saw);
        block.set_lfo_depth(0, 1.0);
        block.set_lfo_rate_hz(0, 5.0);
        modulation.test_plan_mut().rate_target_mask = 1;
        modulation.test_plan_mut().active_lfo_mask = 1;

        let mut control = LfoControlModulation::default();
        let second_lane = usize::from(VOICES_PER_BLOCK > 1);
        control.rate_mod[0] =
            VoicesVecF32::from_fn(|lane| if lane == second_lane { 0.25 } else { 0.0 });
        for _ in 0..20 {
            block.advance_lfos_for_test(control, &modulation);
        }

        let output = block.lfos()[0].output().into_array::<VOICES_PER_BLOCK>();
        assert!(
            output[second_lane] > output[0],
            "the lane with positive rate modulation runs faster, got {output:?}"
        );
    }

    #[test]
    fn lfo_depth_modulation_is_per_lane() {
        if VOICES_PER_BLOCK < 2 {
            return;
        }
        let (mut block, mut modulation) = test_block(1_000.0, &LayerPatch::default());
        block.set_lfo_waveform(0, LfoWaveform::Square);
        block.set_lfo_depth(0, 0.0);
        block.set_lfo_rate_hz(0, 1.0);
        modulation.test_plan_mut().depth_target_mask = 1;
        modulation.test_plan_mut().active_lfo_mask = 1;

        let mut control = LfoControlModulation::default();
        let second_lane = usize::from(VOICES_PER_BLOCK > 1);
        control.depth_mod[0] =
            VoicesVecF32::from_fn(|lane| if lane == second_lane { 1.0 } else { 0.0 });
        for _ in 0..50 {
            block.advance_lfos_for_test(control, &modulation);
        }

        let output = block.lfos()[0].output().into_array::<VOICES_PER_BLOCK>();
        assert_eq!(output[0], 0.0);
        assert!(
            output[second_lane] > 0.5,
            "lane 1 depth opens to full, got {output:?}"
        );
    }

    #[test]
    fn block_seeds_decorrelate_sample_and_hold_lfos() {
        let make = |block_index: usize| {
            let mut block = VoiceBlock::new_seeded(48_000.0, block_index);
            block.set_lfo_waveform(0, LfoWaveform::SampleAndHold);
            block.set_lfo_depth(0, 1.0);
            block.set_lfo_rate_hz(0, MAX_LFO_RATE_HZ);
            block.refresh_lfo_engines();
            block
        };
        let mut legacy = VoiceBlock::new(48_000.0);
        legacy.set_lfo_waveform(0, LfoWaveform::SampleAndHold);
        legacy.set_lfo_depth(0, 1.0);
        legacy.set_lfo_rate_hz(0, MAX_LFO_RATE_HZ);
        legacy.refresh_lfo_engines();
        let mut first = make(0);
        let mut second = make(1);

        let mut differs = false;
        for _ in 0..400 {
            let legacy_output = legacy.lfos[0].generate();
            let first_output = first.lfos[0].generate();
            let second_output = second.lfos[0].generate();
            assert_eq!(
                legacy_output
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                first_output
                    .into_array::<VOICES_PER_BLOCK>()
                    .map(f32::to_bits),
                "block 0 keeps the unsalted sequence"
            );
            differs |= first_output != second_output;
        }
        assert!(differs, "blocks must not share sample-and-hold sequences");
    }

    #[test]
    fn lfo_roles_decorrelate_sample_and_hold_lfos_within_a_block() {
        let mut block = VoiceBlock::new(48_000.0);
        for index in 0..2 {
            block.set_lfo_waveform(index, LfoWaveform::SampleAndHold);
            block.set_lfo_depth(index, 1.0);
            block.set_lfo_rate_hz(index, MAX_LFO_RATE_HZ);
        }
        block.refresh_lfo_engines();

        let mut differs = false;
        for _ in 0..400 {
            let first = block.lfos[0].generate();
            let second = block.lfos[1].generate();
            differs |= first != second;
        }
        assert!(
            differs,
            "LFOs in one block must not share sample-and-hold sequences"
        );
    }

    fn control_clock_ctx(clock: ControlClock) -> RenderContext<'static> {
        let mut ctx = RenderContext::unprofiled();
        ctx.set_control_clock(clock);
        ctx
    }

    fn divided_block(patch: &LayerPatch, divisor: u32) -> (VoiceBlock, PatchModulation) {
        let (mut block, modulation) = test_block(48_000.0, patch);
        block.set_control_rate(48_000.0 / divisor as f32);
        (block, modulation)
    }

    fn render_frames<const SAMPLES: usize>(
        block: &mut VoiceBlock,
        modulation: &PatchModulation,
        divisor: u32,
    ) -> [ShaperControls; SAMPLES] {
        let mut clock = ControlClock::new(divisor);
        core::array::from_fn(|_| {
            let mut ctx = control_clock_ctx(clock);
            block.next(PerformanceModulation::default(), modulation, &mut ctx);
            clock.advance();
            block.shaper_controls()
        })
    }

    fn rising_amp_patch() -> LayerPatch {
        let mut patch = LayerPatch::default();
        patch.amplifier.initial_level = 0.0;
        patch.amplifier.env_amount = 1.0;
        patch.amplifier.eg_attack = 0.05;
        patch.amplifier.eg_sustain = 1.0;
        patch
    }

    #[test]
    fn control_frame_changes_only_on_control_ticks() {
        let patch = rising_amp_patch();
        let (mut block, modulation) = divided_block(&patch, 4);
        block.note_on(0, 60, 1.0, false);

        let frames = render_frames::<64>(&mut block, &modulation, 4);

        for index in 1..frames.len() {
            if index % 4 == 0 {
                assert_ne!(frames[index], frames[index - 1], "tick at sample {index}");
            } else {
                assert_eq!(frames[index], frames[index - 1], "hold at sample {index}");
            }
        }
    }

    #[test]
    fn driver_runs_without_a_shaper_stage() {
        let patch = rising_amp_patch();
        let (_, modulation) = test_block(48_000.0, &patch);
        let mut driver = VoiceDriver::new(48_000.0);
        driver.apply_voice_patch(&patch);
        driver.set_control_rate(12_000.0);
        driver.note_on(0, 60, 1.0, false);
        let mut clock = ControlClock::new(4);
        let mut energy = 0.0_f32;
        for _ in 0..1_200 {
            let mut ctx = control_clock_ctx(clock);
            let osc = driver.next_source(PerformanceModulation::default(), &modulation, &mut ctx);
            clock.advance();
            energy += osc.audio.lane(0).abs();
        }
        assert!(energy > 0.0);
        assert!(driver.shaper_controls().cutoff_hz[0].is_finite());
    }

    #[test]
    fn driver_with_separate_stage_matches_voice_block() {
        let mut patch = rising_amp_patch();
        patch.lfos[0].rate_hz = 5.0;
        patch.lfos[0].depth = 0.5;
        patch.lfos[0].destination = ModDestination::FilterCutoff;

        let second_lane = usize::from(VOICES_PER_BLOCK > 1);
        for divisor in [1, 4] {
            let (mut block, modulation) = divided_block(&patch, divisor);
            block.note_on(0, 60, 1.0, false);
            block.note_on(second_lane, 67, 0.7, false);

            let mut driver = VoiceDriver::new(48_000.0);
            driver.apply_voice_patch(&patch);
            driver.refresh_lfo_engines();
            driver.set_control_rate(48_000.0 / divisor as f32);
            driver.note_on(0, 60, 1.0, false);
            driver.note_on(second_lane, 67, 0.7, false);
            let mut stage = ShaperStage::new(48_000.0);
            stage.set_poles(patch.filter.poles);

            let mut clock = ControlClock::new(divisor);
            for sample in 0..2_400 {
                let mut ctx = control_clock_ctx(clock);
                let expected = block.next(PerformanceModulation::default(), &modulation, &mut ctx);
                let osc =
                    driver.next_source(PerformanceModulation::default(), &modulation, &mut ctx);
                let actual = stage.process(&osc, driver.shaper_drive());
                clock.advance();

                assert_eq!(actual, expected, "divisor {divisor} sample {sample}");
                assert_eq!(driver.shaper_controls(), block.shaper_controls());
            }
        }
    }

    #[test]
    fn envelope_timing_is_invariant_across_divisors() {
        let patch = rising_amp_patch();
        let gain_after = |divisor: u32| {
            let (mut block, modulation) = divided_block(&patch, divisor);
            block.note_on(0, 60, 1.0, false);
            let frames = render_frames::<2_400>(&mut block, &modulation, divisor);
            [479, 1_199, 2_399].map(|index| frames[index].gain[0])
        };

        let reference = gain_after(1);
        for divisor in [2, 4, 8] {
            let gains = gain_after(divisor);
            for (samples, (gain, reference)) in [480, 1_200, 2_400]
                .into_iter()
                .zip(gains.into_iter().zip(reference))
            {
                assert!(
                    (gain - reference).abs() < 0.03,
                    "divisor {divisor} at {samples} samples: {gain} vs {reference}"
                );
            }
        }
    }

    #[test]
    fn lfo_rate_is_invariant_across_divisors() {
        let mut patch = LayerPatch::default();
        patch.lfos[0].rate_hz = 5.0;
        patch.lfos[0].depth = 1.0;
        patch.lfos[0].waveform = LfoWaveform::Triangle;
        patch.lfos[0].destination = ModDestination::FilterCutoff;

        let crossings = |divisor: u32| {
            let (mut block, modulation) = divided_block(&patch, divisor);
            let mut clock = ControlClock::new(divisor);
            let mut previous = 0.0f32;
            let mut count: i32 = 0;
            for _ in 0..48_000 {
                let mut ctx = control_clock_ctx(clock);
                block.next(PerformanceModulation::default(), &modulation, &mut ctx);
                let output = block.lfos()[0].output().lane(0);
                if previous.signum() != output.signum() && previous != 0.0 {
                    count += 1;
                }
                previous = output;
                clock.advance();
            }
            count
        };

        let reference = crossings(1);
        assert!(reference >= 8, "reference LFO must cycle: {reference}");
        for divisor in [2, 4, 8] {
            let count = crossings(divisor);
            assert!(
                (count - reference).abs() <= 1,
                "divisor {divisor}: {count} vs {reference}"
            );
        }
    }

    #[test]
    fn filter_drive_is_held_between_ticks_while_audio_keeps_rendering() {
        let mut patch = rising_amp_patch();
        // The default cutoff is fully open, which the 18 kHz clamp would pin.
        patch.filter.cutoff = 400.0;
        patch.filter.env_amount = 0.5;
        patch.filter.eg_attack = 0.05;
        let (mut block, modulation) = divided_block(&patch, 8);
        block.note_on(0, 60, 1.0, false);

        let mut clock = ControlClock::new(8);
        let mut outputs = [(0.0f32, 0.0f32); 64];
        let mut frames = [block.shaper_controls(); 64];
        for index in 0..64 {
            let mut ctx = control_clock_ctx(clock);
            outputs[index] = block.next(PerformanceModulation::default(), &modulation, &mut ctx);
            frames[index] = block.shaper_controls();
            clock.advance();
        }

        for tick in (8..64).step_by(8) {
            assert_ne!(frames[tick].cutoff_hz, frames[tick - 1].cutoff_hz);
            for held in tick..tick + 7 {
                assert_eq!(frames[held].cutoff_hz, frames[tick].cutoff_hz);
            }
        }
        let distinct = outputs.windows(2).filter(|pair| pair[0] != pair[1]).count();
        assert!(distinct > 48, "audio must advance every sample");
    }
}
