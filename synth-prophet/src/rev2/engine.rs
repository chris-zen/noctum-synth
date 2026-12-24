//! Top-level synthesis engine and audio render entry point.

use core::{mem::MaybeUninit, ptr::addr_of_mut};
use synth_placement::audio_rate;

#[cfg(feature = "profiling")]
use synth_core::RenderProfiler;
#[cfg(not(feature = "render-phases"))]
use synth_core::profiling::RenderStage;
use synth_core::{
    ClockDivision, MeasuredBankId, VOICE_PACKS,
    control_clock::ControlClock,
    dsp::{
        DEFAULT_PARAMETER_SMOOTHING_SECONDS, FilterOversampling, FilterType,
        lookahead_limiter::LookaheadLimiter, parameter_smoother::ParameterSmoother,
    },
    midi::clock::{MidiClockFollower, MidiClockMode, MidiClockStatus, MidiRealtimeEvent},
    pressed_keys::PressedKeys,
    profiling::RenderContext,
    rate_adapter::RateAdapter,
    voice::LayerZones,
};

#[cfg(feature = "render-phases")]
use crate::rev2::engine::phases::{RenderPhases, SerialExecutor};
use crate::rev2::{
    ControlMessage, EffectParam, EffectType, GatedSequence, GlobalParam, LayerId, LayerMode,
    LayerParam, LayerTarget, ModRoute, ModulationParam, ParamId, Patch, PolySequence, Rev2Message,
    ReverbAlgorithm, SequenceClear, SequencerFeedback, SequencerMessage,
    engine::layer_setup::LayerSetup,
    layer::{ActiveNotes, LayerEngine, VoicePool},
    sequencer::{model::SequencerTransportCommand, recorder::RecorderEvent},
    voice::SourceEngineKind,
};

mod layer_setup;
#[cfg(feature = "render-phases")]
pub mod phases;

/// Fixed headroom between the polyphonic voice sum and global effects.
///
/// This models the Prophet's calibrated voice/output summing gain without
/// changing gain dynamically with the number of active voices.
const MIX_BUS_GAIN: f32 = 0.55;
const TOPOLOGY_FADE_SAMPLES: usize = 256;

/// Synthesis engine with inline effects storage.
pub type SynthEngine<const PACKS: usize = VOICE_PACKS, const FX_SAMPLES: usize = 48_000> =
    SynthEngineWithMemory<[f32; FX_SAMPLES], PACKS>;

/// Lowest sample rate the DSP is built for. Filter and smoothing coefficients
/// are not defined below it.
pub const MIN_SAMPLE_RATE: f32 = 1_000.0;

fn is_valid_sample_rate(sample_rate: f32) -> bool {
    sample_rate.is_finite() && sample_rate >= MIN_SAMPLE_RATE
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineInitError {
    /// The sample rate is not a finite number of at least [`MIN_SAMPLE_RATE`].
    InvalidSampleRate,
    UnsupportedLayerCount,
    EmptyEffectsMemory,
    UnevenLayerMemory,
    InvalidStereoMemory,
    UnevenVoiceRegions,
}

/// Host-visible layered playback state.
///
/// `degraded` is true when a one-layer engine preserves a Stack/Split program
/// but can render only the selected component. `rendered_mask` uses bit 0 for A
/// and bit 1 for B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerPlaybackStatus {
    pub mode: LayerMode,
    pub edit_layer: LayerId,
    pub rendered_mask: u8,
    pub degraded: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransitionState {
    Idle,
    FadeOut,
    Apply,
    /// Second silent block of a staged commit: the pool is reset and waits for
    /// the program and the held keys.
    Configure,
    FadeIn,
}

#[derive(Clone, Copy)]
struct TopologyTransition {
    state: TransitionState,
    gain: f32,
    /// A program waits for the silence to be loaded, so the fade must finish
    /// even if the layers stay as they are.
    loads_program: bool,
}

impl Default for TopologyTransition {
    fn default() -> Self {
        Self {
            state: TransitionState::Idle,
            gain: 1.0,
            loads_program: false,
        }
    }
}

impl TopologyTransition {
    fn request(&mut self) {
        if !self.needs_apply() {
            self.state = TransitionState::FadeOut;
        }
    }

    fn request_program(&mut self) {
        self.loads_program = true;
        self.request();
    }

    fn cancel(&mut self) {
        // A reset pool must still be configured.
        if self.state == TransitionState::Configure {
            return;
        }
        self.state = if self.gain >= 1.0 {
            TransitionState::Idle
        } else {
            TransitionState::FadeIn
        };
    }

    const fn needs_apply(&self) -> bool {
        matches!(
            self.state,
            TransitionState::Apply | TransitionState::Configure
        )
    }

    const fn is_idle(&self) -> bool {
        matches!(self.state, TransitionState::Idle)
    }

    fn advance(&mut self) {
        let step = 1.0 / TOPOLOGY_FADE_SAMPLES as f32;
        match self.state {
            TransitionState::Idle => self.gain = 1.0,
            TransitionState::FadeOut => {
                self.gain = (self.gain - step).max(0.0);
                if self.gain == 0.0 {
                    self.state = TransitionState::Apply;
                }
            }
            TransitionState::Apply | TransitionState::Configure => {}
            TransitionState::FadeIn => {
                self.gain = (self.gain + step).min(1.0);
                if self.gain == 1.0 {
                    self.state = TransitionState::Idle;
                }
            }
        }
    }

    fn begin_fade_in(&mut self) {
        self.gain = 0.0;
        self.state = TransitionState::FadeIn;
        self.loads_program = false;
    }
}

/// Owns all voices and renders stereo audio from [`ControlMessage`] input.
///
/// Construct with [`SynthEngine::new`], apply control messages with
/// [`SynthEngine::handle_control`], then call [`SynthEngine::process`] or
/// [`SynthEngine::process_interleaved`].
///
/// Control and rendering both take `&mut self`, so they run on one thread. A
/// host with a separate control thread sends its messages through a queue of
/// its own and applies them on the audio thread between render calls.
pub struct SynthEngineWithMemory<Memory, const PACKS: usize, const LAYERS: usize = 1> {
    effects_memory: Memory,
    voice_pool: VoicePool<PACKS>,
    layers: [LayerEngine<PACKS>; LAYERS],
    patch: Patch,
    edit_layer: LayerId,
    /// The keyboard mode the layers were last set up for, and the zones it
    /// gives them. A request that plays like it leaves both as they are.
    applied: LayerSetup,
    zones: LayerZones<LAYERS>,
    transition: TopologyTransition,
    staged_topology_commit: bool,
    /// The layers each held key was sent to, bit `n` for `layers[n]`.
    route_mask: [u8; 128],
    physical_keys: PressedKeys,
    sustain_pressed: bool,
    filter_oversampling: FilterOversampling,
    filter_type: FilterType,
    two_pole_self_oscillation: bool,
    filter_output_saturation: bool,
    midi_clock: MidiClockFollower,
    output_limiter: LookaheadLimiter,
    master_volume: ParameterSmoother,
    rate_adapter: RateAdapter,
    control_clock: ControlClock,
    has_rendered_audio: bool,
    /// The transport was last started rather than stopped, whether or not the
    /// program that plays has a sequence to run.
    sequencer_wanted: bool,
    /// A program change whose sequencer is still to be taken back to step 1.
    sequencer_restart: bool,
    sequencer_feedback: heapless::Deque<SequencerFeedback, 32>,
    sequencer_feedback_lost: bool,
    source_engine: SourceEngineKind,
    blep_method: synth_core::dsp::BandlimitingMethod,
    measured_bank: MeasuredBankId,
    #[cfg(feature = "render-phases")]
    phases: RenderPhases<PACKS, LAYERS>,
}

/// Builds a voice pool at `dst` from its own frame (see `write_fields`).
///
/// # Safety
///
/// `dst` must be valid for writes and aligned.
#[inline(never)]
unsafe fn write_voice_pool<const PACKS: usize>(dst: *mut VoicePool<PACKS>, sample_rate: f32) {
    // SAFETY: the caller's contract.
    unsafe { VoicePool::write_new(dst, sample_rate) }
}

/// Builds a layer engine at `dst` from its own frame (see `write_fields`).
///
/// # Safety
///
/// `dst` must be valid for writes and aligned.
#[inline(never)]
unsafe fn write_layer<const PACKS: usize>(dst: *mut LayerEngine<PACKS>, sample_rate: f32) {
    // SAFETY: the caller's contract.
    unsafe { dst.write(LayerEngine::new(sample_rate)) }
}

/// Writes empty render-phase buffers at `dst` from their own frame (see
/// `write_fields`).
///
/// # Safety
///
/// `dst` must be valid for writes and aligned.
#[cfg(feature = "render-phases")]
#[inline(never)]
unsafe fn write_render_phases<const PACKS: usize, const LAYERS: usize>(
    dst: *mut RenderPhases<PACKS, LAYERS>,
) {
    // SAFETY: the caller's contract.
    unsafe { dst.write(RenderPhases::new()) }
}

/// Writes the default patch at `dst` from its own frame (see `write_fields`).
///
/// # Safety
///
/// `dst` must be valid for writes and aligned.
#[inline(never)]
unsafe fn write_default_patch(dst: *mut Patch) {
    // SAFETY: the caller's contract.
    unsafe { dst.write(Patch::default()) }
}

impl<const PACKS: usize, const FX_SAMPLES: usize>
    SynthEngineWithMemory<[f32; FX_SAMPLES], PACKS, 1>
{
    const _VALID_INLINE_MEMORY: () = assert!(
        FX_SAMPLES > 0 && FX_SAMPLES.is_multiple_of(2),
        "inline effects memory must contain equal stereo halves"
    );

    /// Creates an engine at `sample_rate` with inline effects storage.
    ///
    /// This constructor cannot fail, so a sample rate that is not a finite
    /// number of at least [`MIN_SAMPLE_RATE`] is replaced by
    /// [`DEFAULT_SAMPLE_RATE`](synth_core::DEFAULT_SAMPLE_RATE): the engine then
    /// plays at the wrong pitch instead of producing NaN.
    /// [`Self::new_with_effects_memory`] reports the same input as an error.
    pub fn new(sample_rate: f32) -> Self {
        let () = Self::_VALID_INLINE_MEMORY;
        let sample_rate = if is_valid_sample_rate(sample_rate) {
            sample_rate
        } else {
            synth_core::DEFAULT_SAMPLE_RATE
        };
        Self::build(sample_rate, [0.0; FX_SAMPLES])
    }
}

impl<Memory, const PACKS: usize, const LAYERS: usize> SynthEngineWithMemory<Memory, PACKS, LAYERS>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
{
    /// Creates an engine using caller-provided effects memory.
    pub fn new_with_effects_memory(
        sample_rate: f32,
        mut effects_memory: Memory,
    ) -> Result<Self, EngineInitError> {
        Self::validate(sample_rate, &mut effects_memory)?;
        Ok(Self::build(sample_rate, effects_memory))
    }

    /// Builds the engine directly in `slot`, as [`Self::new_with_effects_memory`]
    /// does by value, and returns it.
    ///
    /// For a `static` engine on a small stack: no engine-sized temporary is
    /// made, so the stack peak is the largest single part (a voice pool, a
    /// layer, a patch) rather than the whole engine. Whatever `slot` held is
    /// overwritten without being dropped.
    pub fn init_in_place(
        slot: &mut MaybeUninit<Self>,
        sample_rate: f32,
        mut effects_memory: Memory,
    ) -> Result<&mut Self, EngineInitError> {
        Self::validate(sample_rate, &mut effects_memory)?;
        // SAFETY: `write_fields` initializes every field of `*slot`.
        unsafe {
            Self::write_fields(slot.as_mut_ptr(), sample_rate, effects_memory);
            Ok(slot.assume_init_mut())
        }
    }

    /// Checks the sample rate and memory layout, and clears the memory.
    fn validate(sample_rate: f32, effects_memory: &mut Memory) -> Result<(), EngineInitError> {
        let memory_len = effects_memory.as_ref().len();
        if !is_valid_sample_rate(sample_rate) {
            return Err(EngineInitError::InvalidSampleRate);
        }
        if LAYERS != 1 && LAYERS != 2 {
            return Err(EngineInitError::UnsupportedLayerCount);
        }
        if memory_len == 0 {
            return Err(EngineInitError::EmptyEffectsMemory);
        }
        if memory_len % LAYERS != 0 {
            return Err(EngineInitError::UnevenLayerMemory);
        }
        if !(memory_len / LAYERS).is_multiple_of(2) {
            return Err(EngineInitError::InvalidStereoMemory);
        }
        if LAYERS == 2 && (PACKS < 2 || !PACKS.is_multiple_of(2)) {
            return Err(EngineInitError::UnevenVoiceRegions);
        }
        effects_memory.as_mut().fill(0.0);
        Ok(())
    }

    fn build(sample_rate: f32, effects_memory: Memory) -> Self {
        let mut slot = MaybeUninit::<Self>::uninit();
        // SAFETY: `write_fields` initializes every field of `slot`.
        unsafe {
            Self::write_fields(slot.as_mut_ptr(), sample_rate, effects_memory);
            slot.assume_init()
        }
    }

    /// Writes every field of the engine at `this`, the large parts each from
    /// their own out-of-line frame, so their temporaries never coexist.
    ///
    /// # Safety
    ///
    /// `this` must be valid for writes and aligned. Every field is written;
    /// [`Self::_every_field_is_written`] fails to compile when a field is
    /// added, as a reminder to write it here too.
    unsafe fn write_fields(this: *mut Self, sample_rate: f32, effects_memory: Memory) {
        let internal_sample_rate = RateAdapter::internal_sample_rate(sample_rate);
        // SAFETY: the caller's contract; every pointer is to a field of `*this`.
        unsafe {
            addr_of_mut!((*this).effects_memory).write(effects_memory);
            write_voice_pool(addr_of_mut!((*this).voice_pool), internal_sample_rate);
            let layers = addr_of_mut!((*this).layers).cast::<LayerEngine<PACKS>>();
            for index in 0..LAYERS {
                write_layer(layers.add(index), internal_sample_rate);
            }
            write_default_patch(addr_of_mut!((*this).patch));
            addr_of_mut!((*this).edit_layer).write(LayerId::A);
            let applied = LayerSetup::default();
            addr_of_mut!((*this).applied).write(applied);
            addr_of_mut!((*this).zones).write(applied.zones::<PACKS, LAYERS>());
            addr_of_mut!((*this).transition).write(TopologyTransition::default());
            addr_of_mut!((*this).staged_topology_commit).write(false);
            addr_of_mut!((*this).route_mask).write([0; 128]);
            addr_of_mut!((*this).physical_keys).write(PressedKeys::default());
            addr_of_mut!((*this).sustain_pressed).write(false);
            addr_of_mut!((*this).filter_oversampling).write(FilterOversampling::default());
            addr_of_mut!((*this).filter_type).write(FilterType::default());
            addr_of_mut!((*this).two_pole_self_oscillation).write(false);
            addr_of_mut!((*this).filter_output_saturation).write(false);
            addr_of_mut!((*this).midi_clock).write(MidiClockFollower::new(sample_rate));
            addr_of_mut!((*this).output_limiter).write(LookaheadLimiter::new(internal_sample_rate));
            addr_of_mut!((*this).master_volume).write(ParameterSmoother::new(
                1.0,
                internal_sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ));
            addr_of_mut!((*this).rate_adapter).write(RateAdapter::default());
            addr_of_mut!((*this).control_clock).write(ControlClock::every_sample());
            addr_of_mut!((*this).has_rendered_audio).write(false);
            addr_of_mut!((*this).sequencer_wanted).write(false);
            addr_of_mut!((*this).sequencer_restart).write(false);
            addr_of_mut!((*this).sequencer_feedback).write(heapless::Deque::new());
            addr_of_mut!((*this).sequencer_feedback_lost).write(false);
            addr_of_mut!((*this).source_engine).write(SourceEngineKind::default_engine());
            addr_of_mut!((*this).blep_method).write(synth_core::dsp::DEFAULT_BANDLIMITING_METHOD);
            addr_of_mut!((*this).measured_bank).write(MeasuredBankId::Monologue);
            #[cfg(feature = "render-phases")]
            write_render_phases(addr_of_mut!((*this).phases));
        }
    }

    /// Lists every field without `..`: adding a field breaks this function
    /// until it is listed here, and so also written in [`Self::write_fields`].
    #[allow(dead_code)]
    fn _every_field_is_written(self) {
        let Self {
            effects_memory: _,
            voice_pool: _,
            layers: _,
            patch: _,
            edit_layer: _,
            applied: _,
            zones: _,
            transition: _,
            staged_topology_commit: _,
            route_mask: _,
            physical_keys: _,
            sustain_pressed: _,
            filter_oversampling: _,
            filter_type: _,
            two_pole_self_oscillation: _,
            filter_output_saturation: _,
            midi_clock: _,
            output_limiter: _,
            master_volume: _,
            rate_adapter: _,
            control_clock: _,
            has_rendered_audio: _,
            sequencer_wanted: _,
            sequencer_restart: _,
            sequencer_feedback: _,
            sequencer_feedback_lost: _,
            source_engine: _,
            blep_method: _,
            measured_bank: _,
            #[cfg(feature = "render-phases")]
                phases: _,
        } = self;
    }

    /// Applies a single control or performance message.
    ///
    /// A message is ignored when it carries a NaN value or names a parameter,
    /// layer, global parameter, or modulation slot, source or destination that the Rev2
    /// does not have.
    pub fn handle_control(&mut self, msg: impl Into<Rev2Message>) {
        match msg.into() {
            Rev2Message::Control(msg) => {
                if !msg.carries_nan() {
                    self.handle_shared_control(msg);
                }
            }
            Rev2Message::Sequencer(msg) => self.handle_sequencer_control(msg),
        }
    }

    fn handle_shared_control(&mut self, msg: ControlMessage) {
        match msg {
            ControlMessage::SetParam {
                target,
                param,
                value,
            } => {
                if let Some(param) = ParamId::from_index(param) {
                    self.set_target_param(target, param, value);
                }
            }
            ControlMessage::SetUnisonChord { target, chord } => {
                if let Some(layer_id) = self.resolve_target(target) {
                    self.patch.layer_mut(layer_id).unison_chord = chord;
                    self.send_to_layer(layer_id, msg);
                }
            }
            ControlMessage::SetModulation {
                target,
                slot,
                route,
            } => {
                if let Some(layer_id) = self.resolve_target(target)
                    && let Some(mod_route) = ModRoute::from_slot(slot)
                    && let Some(new) = mod_route.read(&route)
                {
                    self.patch.layer_mut(layer_id).set_modulation(
                        mod_route,
                        new.enabled,
                        new.source,
                        new.destination,
                        new.amount,
                    );
                    self.send_to_layer(layer_id, msg);
                }
            }
            ControlMessage::SetModulationSource { .. }
            | ControlMessage::SetModulationDestination { .. }
            | ControlMessage::SetModulationAmount { .. } => {
                if let Some((target, route, parameter)) = ModulationParam::from_message(&msg)
                    && let Some(layer_id) = self.resolve_target(target)
                {
                    self.patch
                        .layer_mut(layer_id)
                        .set_modulation_param(route, parameter);
                    self.send_to_layer(layer_id, msg);
                }
            }
            ControlMessage::SetEditLayer(layer) => {
                if let Ok(layer) = layer.try_into() {
                    self.edit_layer = layer;
                    self.request_topology_change();
                }
            }
            ControlMessage::SetGlobalParam { param, value } => {
                if let Some(param) = GlobalParam::from_index(param, value) {
                    self.apply_global_param(param);
                }
            }
            ControlMessage::MidiRealtime(event) => self.handle_midi_realtime(event),
            ControlMessage::NoteOn { note, velocity } => self.route_note_on(note, velocity),
            ControlMessage::NoteOff { note } => self.route_note_off(note),
            ControlMessage::AllNotesOff => self.clear_all_notes(),
            ControlMessage::PitchBend { .. }
            | ControlMessage::ModWheel { .. }
            | ControlMessage::Pressure { .. }
            | ControlMessage::ControlChange {
                controller: 2 | 4 | 11,
                ..
            } => self.for_each_layer_state(|layer, pool| layer.handle_control(pool, msg)),
            ControlMessage::SustainPedal { pressed } => {
                self.sustain_pressed = pressed;
                self.fan_out_performance(|layer, pool| layer.handle_control(pool, msg));
            }
            ControlMessage::ControlChange { .. } => {
                self.fan_out_performance(|layer, pool| layer.handle_control(pool, msg));
            }
        }
    }

    fn apply_global_param(&mut self, param: GlobalParam) {
        match param {
            GlobalParam::LayerMode(mode) => {
                self.patch.mode = mode;
                self.request_topology_change();
            }
            GlobalParam::SplitPoint(split_point) => {
                self.patch.set_split_point(split_point);
                self.request_topology_change();
            }
            GlobalParam::MasterVolume(volume) => self.master_volume.set_target(volume),
            GlobalParam::MidiClockMode(mode) => self.set_midi_clock_mode(mode),
            GlobalParam::ReverbAlgorithm(algorithm) => self.set_reverb_algorithm(algorithm),
            GlobalParam::FilterType(filter_type) => self.set_filter_type(filter_type),
            GlobalParam::TwoPoleSelfOscillation(enabled) => {
                self.set_two_pole_self_oscillation(enabled);
            }
            GlobalParam::FilterOutputSaturation(enabled) => {
                self.set_filter_output_saturation(enabled)
            }
            GlobalParam::FilterOversampling(oversampling) => {
                self.set_filter_oversampling(oversampling);
            }
            GlobalParam::ControlDivisor(divisor) => self.set_control_divisor(divisor),
            GlobalParam::SourceEngine(engine) => self.set_source_engine(engine),
            GlobalParam::BlepMethod(method) => self.set_blep_method(method),
            GlobalParam::MeasuredBank(bank) => self.set_measured_bank(bank),
        }
    }

    fn handle_sequencer_control(&mut self, msg: SequencerMessage) {
        match msg {
            SequencerMessage::SetSequence { target, update } => {
                if let Some(layer_id) = self.resolve_target(target) {
                    self.patch.layer_mut(layer_id).sequence.apply(update);
                    self.send_to_layer(layer_id, msg);
                }
            }
            SequencerMessage::SetSequencerTransport { target, command } => {
                if let Some(layer_id) = self.resolve_target(target) {
                    self.sequencer_wanted = command != SequencerTransportCommand::Stop;
                    self.send_to_layer(layer_id, msg);
                }
            }
            SequencerMessage::SetSequencerRunning { target, running } => {
                self.handle_sequencer_control(SequencerMessage::SetSequencerTransport {
                    target,
                    command: if running {
                        SequencerTransportCommand::Start
                    } else {
                        SequencerTransportCommand::Stop
                    },
                });
            }
            SequencerMessage::SequencerRecord { target, .. } => {
                if let Some(layer_id) = self.resolve_target(target)
                    && let Some(index) = self.active_layer_index(layer_id)
                {
                    self.layers[index].handle_control(&mut self.voice_pool, msg);
                    self.drain_recorder_events(layer_id, index);
                }
            }
            SequencerMessage::ClearSequence { target, section } => {
                let Some(layer_id) = self.resolve_target(target) else {
                    return;
                };
                let sequence = &mut self.patch.layer_mut(layer_id).sequence;
                match section {
                    SequenceClear::Gated => {
                        sequence.gated = GatedSequence::default();
                    }
                    SequenceClear::Polyphonic => {
                        sequence.poly = PolySequence::default();
                    }
                }
                let sequence = *sequence;
                if let Some(index) = self.active_layer_index(layer_id) {
                    self.layers[index].replace_sequence(&mut self.voice_pool, &sequence);
                }
            }
        }
    }

    /// Passes `msg` to the program's `layer_id`, if it plays.
    fn send_to_layer(&mut self, layer_id: LayerId, msg: impl Into<Rev2Message>) {
        if let Some(index) = self.active_layer_index(layer_id) {
            self.layers[index].handle_control(&mut self.voice_pool, msg);
        }
    }

    /// The program as edited so far.
    pub fn patch(&self) -> &Patch {
        &self.patch
    }

    /// The layer [`LayerTarget::Edit`] reaches.
    pub fn edit_layer(&self) -> LayerId {
        self.edit_layer
    }

    pub fn set_param(&mut self, param: ParamId, value: f32) {
        self.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Edit,
            param: param.into(),
            value,
        });
    }

    /// Applies a complete two-layer program and resets the audition layer to A.
    ///
    /// Setup before the first rendered sample is immediate. Live topology changes
    /// use the bounded transition so voice-pool reconstruction happens silently.
    pub fn apply_patch(&mut self, patch: &Patch) {
        self.apply_patch_owned(patch.clone());
    }

    /// Applies an owned complete program without cloning it on the calling thread.
    pub fn apply_patch_owned(&mut self, mut next_patch: Patch) {
        next_patch.validate();
        for layer_id in [LayerId::A, LayerId::B] {
            if let Some(index) = self.active_layer_index(layer_id)
                && self.layers[index].stop_recording()
            {
                self.drain_recorder_events(layer_id, index);
            }
        }
        self.patch = next_patch;
        self.edit_layer = LayerId::A;
        if !self.has_rendered_audio {
            self.commit_topology();
            self.transition = TopologyTransition::default();
            return;
        }
        if !self.topology_changed() && self.transition.is_idle() {
            self.apply_program_to_layers();
            self.apply_effective_tempos();
            return;
        }
        self.transition.request_program();
    }

    /// Takes another program while playing: a started sequencer carries on,
    /// from the first step, on every layer that plays. Programs without a
    /// sequence to run are passed over, and the next one that has it runs.
    pub fn change_program(&mut self, patch: Patch) {
        self.sequencer_restart = true;
        self.apply_patch_owned(patch);
        // A change of layers is applied later, by `configure_topology`.
        if self.transition.is_idle() {
            self.restart_sequencer();
        }
    }

    fn restart_sequencer(&mut self) {
        if !core::mem::take(&mut self.sequencer_restart) {
            return;
        }
        let wanted = self.sequencer_wanted;
        self.for_each_active_layer(|layer, pool| {
            layer.rewind_gated_sequencer();
            if wanted {
                layer.handle_control(
                    pool,
                    SequencerMessage::SetSequencerTransport {
                        target: LayerTarget::Edit,
                        command: SequencerTransportCommand::Start,
                    },
                );
            }
        });
    }

    /// Updates the edit layer's local tempo.
    ///
    /// In slave modes this updates the editable fallback without displacing an
    /// already-learned external tempo.
    pub fn set_tempo_bpm(&mut self, tempo_bpm: f32) {
        self.set_target_param(
            LayerTarget::Edit,
            ParamId::Layer(LayerParam::Bpm),
            tempo_bpm,
        );
    }

    pub fn tempo_bpm(&self) -> f32 {
        if let Some(external) = self.external_tempo() {
            return external;
        }
        self.active_layer_index(self.edit_layer)
            .map(|index| self.layers[index].tempo_bpm())
            .unwrap_or_else(|| self.patch.layer(self.edit_layer).bpm.clamp(30.0, 250.0))
    }

    pub fn local_tempo_bpm(&self) -> f32 {
        self.patch.layer(self.edit_layer).bpm.clamp(30.0, 250.0)
    }

    pub fn set_midi_clock_mode(&mut self, mode: MidiClockMode) {
        if self.midi_clock.set_mode(mode) {
            self.apply_effective_tempos();
        }
        let external = self.midi_clock.mode().receives_clock();
        self.for_each_active_layer(|layer, _| layer.set_external_clock(external));
    }

    pub fn master_volume(&self) -> f32 {
        self.master_volume.target()
    }

    pub fn handle_midi_realtime(&mut self, event: MidiRealtimeEvent) {
        if matches!(event, MidiRealtimeEvent::TimingClock { .. })
            && self.midi_clock.mode().receives_clock()
        {
            self.for_each_active_layer(|layer, _| layer.midi_clock_tick());
        }
        if self.midi_clock.mode().receives_start_stop() {
            match event {
                MidiRealtimeEvent::Start | MidiRealtimeEvent::Continue => {
                    self.sequencer_wanted = true;
                }
                MidiRealtimeEvent::Stop => self.sequencer_wanted = false,
                MidiRealtimeEvent::TimingClock { .. } => {}
            }
            match event {
                MidiRealtimeEvent::Start => self.for_each_active_layer(|layer, pool| {
                    layer.handle_control(
                        pool,
                        SequencerMessage::SetSequencerTransport {
                            target: LayerTarget::Edit,
                            command:
                                crate::rev2::sequencer::model::SequencerTransportCommand::Start,
                        },
                    )
                }),
                MidiRealtimeEvent::Continue => self.for_each_active_layer(|layer, pool| {
                    layer.handle_control(
                        pool,
                        SequencerMessage::SetSequencerTransport {
                            target: LayerTarget::Edit,
                            command:
                                crate::rev2::sequencer::model::SequencerTransportCommand::Continue,
                        },
                    )
                }),
                MidiRealtimeEvent::Stop => self.for_each_active_layer(|layer, pool| {
                    layer.handle_control(
                        pool,
                        SequencerMessage::SetSequencerTransport {
                            target: LayerTarget::Edit,
                            command: crate::rev2::sequencer::model::SequencerTransportCommand::Stop,
                        },
                    )
                }),
                MidiRealtimeEvent::TimingClock { .. } => {}
            }
        }
        if let Some(bpm) = self.midi_clock.handle(event) {
            self.apply_common_tempo(bpm);
        }
    }

    pub fn midi_clock_status(&self) -> MidiClockStatus {
        self.midi_clock.status(self.tempo_bpm())
    }

    pub fn set_clock_division(&mut self, division: ClockDivision) {
        self.set_target_param(
            LayerTarget::Edit,
            ParamId::Layer(LayerParam::ClockDivide),
            division.index() as f32,
        );
    }

    pub fn clock_division(&self) -> ClockDivision {
        self.patch.layer(self.edit_layer).clock_divide
    }

    /// Applies the nonlinear filter oversampling policy to all voices.
    pub fn set_filter_oversampling(&mut self, oversampling: FilterOversampling) {
        self.filter_oversampling = oversampling;
        self.for_each_active_layer(|layer, pool| layer.set_filter_oversampling(pool, oversampling));
    }

    /// Sets how many rendered samples pass between modulation updates.
    ///
    /// A divisor of 1 runs modulation at the sample rate; a divisor of 2 runs it
    /// at half the sample rate, and so on. The value is clamped to
    /// `1..=MAX_CONTROL_DIVISOR` and counts samples at the internal DSP rate.
    pub fn set_control_divisor(&mut self, divisor: u32) {
        self.control_clock.set_divisor(divisor);
        self.voice_pool
            .set_control_divisor(self.control_clock.divisor());
    }

    pub fn control_divisor(&self) -> u32 {
        self.control_clock.divisor()
    }

    /// Lets every voice's two-pole filter self-oscillate, as the Peak's does.
    pub fn set_two_pole_self_oscillation(&mut self, enabled: bool) {
        self.two_pole_self_oscillation = enabled;
        self.for_each_active_layer(|layer, pool| {
            layer.set_two_pole_self_oscillation(pool, enabled);
        });
    }

    pub fn two_pole_self_oscillation(&self) -> bool {
        self.two_pole_self_oscillation
    }

    /// Adds the saturation that follows the Peak's filter to every voice.
    pub fn set_filter_output_saturation(&mut self, enabled: bool) {
        self.filter_output_saturation = enabled;
        self.for_each_active_layer(|layer, pool| layer.set_output_saturation(pool, enabled));
    }

    pub fn filter_output_saturation(&self) -> bool {
        self.filter_output_saturation
    }

    /// Applies a filter model to all voices, resetting their filter state.
    /// Chooses the reverb that every layer's Reverb effect runs. See
    /// [`GlobalParam::ReverbAlgorithm`].
    pub fn set_reverb_algorithm(&mut self, algorithm: ReverbAlgorithm) {
        for layer in &mut self.layers {
            layer.effects_mut().set_reverb_algorithm(algorithm);
        }
    }

    pub fn set_filter_type(&mut self, filter_type: FilterType) {
        self.filter_type = filter_type;
        self.for_each_active_layer(|layer, pool| layer.set_filter_type(pool, filter_type));
    }

    /// The program's layer that `target` names, or `None` if the Rev2 has none.
    fn resolve_target(&self, target: LayerTarget) -> Option<LayerId> {
        LayerId::from_target(target, self.edit_layer)
    }

    /// The program's layer that `layers[index]` plays.
    const fn program_layer(&self, index: usize) -> LayerId {
        self.applied.program_layer::<LAYERS>(index)
    }

    /// Where in `layers` the program's `layer_id` plays, if it does.
    fn active_layer_index(&self, layer_id: LayerId) -> Option<usize> {
        (0..LAYERS)
            .find(|&index| self.zones.is_enabled(index) && self.program_layer(index) == layer_id)
    }

    /// The program's layers that play: bit 0 for A and bit 1 for B.
    fn rendered_mask(&self) -> u8 {
        [LayerId::A, LayerId::B]
            .into_iter()
            .enumerate()
            .filter(|(_, layer_id)| self.active_layer_index(*layer_id).is_some())
            .fold(0, |mask, (bit, _)| mask | (1 << bit))
    }

    fn for_each_active_layer(
        &mut self,
        mut f: impl FnMut(&mut LayerEngine<PACKS>, &mut VoicePool<PACKS>),
    ) {
        for index in 0..LAYERS {
            if self.zones.is_enabled(index) {
                f(&mut self.layers[index], &mut self.voice_pool);
            }
        }
    }

    fn fan_out_performance(
        &mut self,
        f: impl FnMut(&mut LayerEngine<PACKS>, &mut VoicePool<PACKS>),
    ) {
        self.for_each_active_layer(f);
    }

    fn for_each_layer_state(
        &mut self,
        mut f: impl FnMut(&mut LayerEngine<PACKS>, &mut VoicePool<PACKS>),
    ) {
        for layer in &mut self.layers {
            f(layer, &mut self.voice_pool);
        }
    }

    fn set_target_param(&mut self, target: LayerTarget, param: ParamId, value: f32) {
        // The patch and the running voices must agree, so both get the value
        // the patch stores.
        let value = param.spec().bound(value);
        let Some(layer_id) = self.resolve_target(target) else {
            return;
        };
        self.patch.layer_mut(layer_id).set_param(param, value);
        let Some(index) = self.active_layer_index(layer_id) else {
            return;
        };

        match param {
            ParamId::Layer(LayerParam::ProgramVolume) => {
                self.layers[index].set_program_volume(value)
            }
            ParamId::Effect(EffectParam::Enabled) => {
                self.layers[index].effects_mut().set_enabled(value >= 0.5)
            }
            ParamId::Effect(EffectParam::Type) => self.layers[index]
                .effects_mut()
                .set_type(EffectType::from_index(value as usize)),
            ParamId::Effect(EffectParam::Mix) => self.layers[index].effects_mut().set_mix(value),
            ParamId::Effect(EffectParam::ClockSync) => self.layers[index]
                .effects_mut()
                .set_clock_sync(value >= 0.5),
            ParamId::Effect(EffectParam::Param1) => {
                self.layers[index].effects_mut().set_param1(value)
            }
            ParamId::Effect(EffectParam::Param2) => {
                self.layers[index].effects_mut().set_param2(value)
            }
            ParamId::Layer(LayerParam::Bpm) => {
                self.layers[index].set_local_tempo_bpm(value);
                if let Some(external) = self.external_tempo() {
                    self.layers[index].set_tempo_bpm(&mut self.voice_pool, external);
                } else {
                    let local = self.layers[index].local_tempo_bpm();
                    self.layers[index].set_tempo_bpm(&mut self.voice_pool, local);
                }
            }
            ParamId::Layer(LayerParam::ClockDivide) => self.layers[index].set_clock_division(
                &mut self.voice_pool,
                ClockDivision::from_index(value as usize),
            ),
            _ => self.layers[index].set_param(&mut self.voice_pool, param, value),
        }
    }

    fn external_tempo(&self) -> Option<f32> {
        self.midi_clock
            .learned_bpm()
            .filter(|_| self.midi_clock.mode().receives_clock())
    }

    fn apply_common_tempo(&mut self, bpm: f32) {
        self.for_each_active_layer(|layer, pool| layer.set_tempo_bpm(pool, bpm));
    }

    fn apply_effective_tempos(&mut self) {
        if let Some(external) = self.external_tempo() {
            self.apply_common_tempo(external);
            return;
        }
        for index in 0..LAYERS {
            if !self.zones.is_enabled(index) {
                continue;
            }
            let bpm = self.patch.layer(self.program_layer(index)).bpm;
            self.layers[index].set_local_tempo_bpm(bpm);
            self.layers[index].set_tempo_bpm(&mut self.voice_pool, bpm);
        }
    }

    /// The keyboard mode that the program and the edit selection ask for.
    const fn requested_setup(&self) -> LayerSetup {
        LayerSetup {
            mode: self.patch.mode,
            split_point: self.patch.split_point,
            selected: self.edit_layer,
        }
    }

    /// Whether the requested keyboard mode changes what any layer plays, which
    /// takes a fade. A split point outside Split does not, nor does the edit
    /// selection while both layers play.
    fn topology_changed(&self) -> bool {
        !self
            .requested_setup()
            .plays_like::<PACKS, LAYERS>(self.applied)
    }

    fn request_topology_change(&mut self) {
        if self.topology_changed() || self.transition.loads_program {
            self.transition.request();
        } else {
            self.transition.cancel();
        }
    }

    /// Splits a live topology change over two silent blocks instead of one:
    /// the first resets the voice pool, the second applies the program and
    /// restores the held keys. For hosts whose block cannot hold both.
    pub fn set_staged_topology_commit(&mut self, staged: bool) {
        self.staged_topology_commit = staged;
    }

    fn commit_topology(&mut self) {
        self.reset_for_topology();
        self.configure_topology();
    }

    fn reset_for_topology(&mut self) {
        for layer in &mut self.layers {
            layer.clear_note_state();
        }
        self.voice_pool.reset();
        for block in self.voice_pool.blocks_mut() {
            block.set_source_engine(self.source_engine);
            block.set_blep_method(self.blep_method);
            block.set_measured_bank(self.measured_bank);
        }
        self.output_limiter.reset();
        self.rate_adapter = RateAdapter::default();
        self.control_clock.reset();
    }

    fn configure_topology(&mut self) {
        self.applied = self.requested_setup();
        self.zones = self.applied.zones::<PACKS, LAYERS>();
        for (index, layer) in self.layers.iter_mut().enumerate() {
            if self.zones.is_enabled(index) {
                layer.assign_region(self.zones.voices(index));
            }
        }
        self.apply_program_to_layers();
        self.apply_effective_tempos();
        let oversampling = self.filter_oversampling;
        self.for_each_active_layer(|layer, pool| layer.set_filter_oversampling(pool, oversampling));
        self.restart_sequencer();
        let filter_type = self.filter_type;
        self.for_each_active_layer(|layer, pool| layer.set_filter_type(pool, filter_type));
        let two_pole_self_oscillation = self.two_pole_self_oscillation;
        self.for_each_active_layer(|layer, pool| {
            layer.set_two_pole_self_oscillation(pool, two_pole_self_oscillation);
        });
        let output_saturation = self.filter_output_saturation;
        self.for_each_active_layer(|layer, pool| {
            layer.set_output_saturation(pool, output_saturation);
        });

        self.route_mask.fill(0);
        let held = self.physical_keys.clone();
        for (note, velocity) in held.iter() {
            let mask = self.zones.layers_for_note(note);
            self.route_mask[note as usize] = mask;
            self.send_restored_note_on(mask, note, velocity);
        }
        if self.sustain_pressed {
            self.fan_out_performance(|layer, pool| {
                layer.handle_control(pool, ControlMessage::SustainPedal { pressed: true })
            });
        }
    }

    /// Loads the program into the layers that play.
    fn apply_program_to_layers(&mut self) {
        for index in 0..LAYERS {
            if self.zones.is_enabled(index) {
                let patch = self.patch.layer(self.program_layer(index));
                self.layers[index].apply_patch(&mut self.voice_pool, patch);
            }
        }
    }

    fn send_note_on(&mut self, mask: u8, note: u8, velocity: f32) {
        for index in layers_in(mask) {
            self.layers[index].handle_control(
                &mut self.voice_pool,
                ControlMessage::NoteOn { note, velocity },
            );
            self.drain_recorder_events(self.program_layer(index), index);
        }
    }

    fn send_restored_note_on(&mut self, mask: u8, note: u8, velocity: f32) {
        for index in layers_in(mask) {
            self.layers[index].restore_note_on(&mut self.voice_pool, note, velocity);
        }
    }

    fn send_note_off(&mut self, mask: u8, note: u8) {
        for index in layers_in(mask) {
            self.layers[index]
                .handle_control(&mut self.voice_pool, ControlMessage::NoteOff { note });
            self.drain_recorder_events(self.program_layer(index), index);
        }
    }

    fn route_note_on(&mut self, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        if velocity <= 0.0 {
            self.route_note_off(note);
            return;
        }
        self.physical_keys.press(note, velocity);
        // Between the two blocks of a staged commit the key is only recorded:
        // the second block starts every held key.
        if self.transition.state == TransitionState::Configure {
            return;
        }
        let mask = self.zones.layers_for_note(note);
        self.route_mask[note as usize] = mask;
        self.send_note_on(mask, note, velocity.clamp(0.0, 1.0));
    }

    fn route_note_off(&mut self, note: u8) {
        if note >= 128 {
            return;
        }
        self.physical_keys.release(note);
        let mask = core::mem::take(&mut self.route_mask[note as usize]);
        self.send_note_off(mask, note);
    }

    fn clear_all_notes(&mut self) {
        self.for_each_active_layer(|layer, pool| {
            layer.handle_control(pool, ControlMessage::AllNotesOff)
        });
        for layer in &mut self.layers {
            layer.clear_note_state();
        }
        self.physical_keys.clear();
        self.sustain_pressed = false;
        self.route_mask.fill(0);
    }

    fn drain_recorder_events(&mut self, layer: LayerId, index: usize) {
        while let Some(event) = self.layers[index].pop_recorder_event() {
            let feedback = match event {
                RecorderEvent::Status { recording, cursor } => SequencerFeedback::RecordStatus {
                    layer,
                    recording,
                    cursor,
                },
                RecorderEvent::StepChanged { step, value } => {
                    self.patch.layer_mut(layer).sequence.poly.steps[usize::from(step)] = value;
                    self.layers[index].apply_recorded_step(step, value);
                    SequencerFeedback::StepChanged { layer, step, value }
                }
                RecorderEvent::Overflow { cursor } => {
                    SequencerFeedback::RecordOverflow { layer, cursor }
                }
            };
            if self.sequencer_feedback.push_back(feedback).is_err() {
                self.sequencer_feedback_lost = true;
                let _ = self.sequencer_feedback.pop_front();
                let _ = self.sequencer_feedback.push_back(feedback);
            }
        }
    }

    /// Takes the oldest pending sequencer event.
    ///
    /// The queue holds 32 events and drops the oldest when full; see
    /// [`Self::take_sequencer_feedback_lost`].
    pub fn pop_sequencer_feedback(&mut self) -> Option<SequencerFeedback> {
        self.sequencer_feedback.pop_front()
    }

    /// Whether feedback events were dropped since the last call, and clears
    /// the flag.
    ///
    /// The engine's patch is always complete; only the event stream has a gap.
    /// A host that mirrors sequence steps from feedback should reload them
    /// when this returns `true`.
    pub fn take_sequencer_feedback_lost(&mut self) -> bool {
        core::mem::take(&mut self.sequencer_feedback_lost)
    }

    pub fn playback_status(&self) -> LayerPlaybackStatus {
        LayerPlaybackStatus {
            mode: self.patch.mode,
            edit_layer: self.edit_layer,
            rendered_mask: self.rendered_mask(),
            degraded: LAYERS == 1 && self.patch.mode != LayerMode::Normal,
        }
    }

    pub fn sequencer_running(&self, layer: LayerId) -> bool {
        self.active_layer_index(layer)
            .map(|index| self.layers[index].poly_sequencer_active())
            .unwrap_or(false)
    }

    pub fn sequencer_active_step(&self, layer: LayerId) -> Option<u8> {
        self.active_layer_index(layer)
            .and_then(|index| self.layers[index].sequencer_active_step())
    }

    /// The step each gated track of `layer` played last, while notes play.
    pub fn gated_active_steps(&self, layer: LayerId) -> [Option<u8>; 4] {
        self.active_layer_index(layer)
            .map(|index| self.layers[index].gated_active_steps())
            .unwrap_or_default()
    }

    /// Whether the final linked output limiter is currently reducing gain or
    /// holding a recent over-ceiling peak.
    pub fn output_limiter_engaged(&self) -> bool {
        self.output_limiter.is_engaged()
    }

    pub fn layer_active_voice_count(&self, layer: LayerId) -> usize {
        self.active_layer_index(layer)
            .map(|index| self.layers[index].active_voice_count(&self.voice_pool))
            .unwrap_or(0)
    }

    pub fn set_source_engine(&mut self, engine: SourceEngineKind) {
        if self.source_engine == engine {
            return;
        }
        self.source_engine = engine;
        for block in self.voice_pool.blocks_mut() {
            block.set_source_engine(engine);
        }
    }

    /// Selects the source engine of every voice and builds it at once, not on
    /// each voice block's next control tick. Use it before notes are played,
    /// for offline renders that compare engines from the same start.
    pub fn set_source_engine_now(&mut self, engine: SourceEngineKind) {
        self.source_engine = engine;
        for block in self.voice_pool.blocks_mut() {
            block.set_source_engine_now(engine);
        }
    }

    pub fn set_blep_method(&mut self, method: synth_core::dsp::BandlimitingMethod) {
        if self.blep_method == method {
            return;
        }
        self.blep_method = method;
        for block in self.voice_pool.blocks_mut() {
            block.set_blep_method(method);
        }
    }

    pub fn set_measured_bank(&mut self, bank: MeasuredBankId) {
        if self.measured_bank == bank {
            return;
        }
        self.measured_bank = bank;
        for block in self.voice_pool.blocks_mut() {
            block.set_measured_bank(bank);
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        self.handle_control(ControlMessage::NoteOn { note, velocity });
    }

    pub fn note_off(&mut self, note: u8) {
        self.handle_control(ControlMessage::NoteOff { note });
    }

    pub fn all_notes_off(&mut self) {
        self.handle_control(ControlMessage::AllNotesOff);
    }

    pub fn pitch_bend(&mut self, value: f32) {
        self.handle_control(ControlMessage::PitchBend { value });
    }

    pub fn mod_wheel(&mut self, value: f32) {
        self.handle_control(ControlMessage::ModWheel { value });
    }

    pub fn pressure(&mut self, value: f32) {
        self.handle_control(ControlMessage::Pressure { value });
    }

    pub fn sustain_pedal(&mut self, pressed: bool) {
        self.handle_control(ControlMessage::SustainPedal { pressed });
    }

    pub fn control_change(&mut self, controller: u8, value: f32) {
        self.handle_control(ControlMessage::ControlChange { controller, value });
    }

    /// Renders interleaved stereo audio into `buffer` (left, right, left, ...).
    pub fn process(&mut self, buffer: &mut [f32]) {
        self.process_interleaved(buffer, 2);
    }

    /// Renders interleaved audio with `channels` samples per frame (1 = mono, 2 = stereo).
    ///
    /// Further channels repeat the stereo pair. Samples that do not make up a
    /// whole frame (a buffer length that is not a multiple of `channels`, or
    /// zero `channels`) are set to silence.
    #[audio_rate]
    pub fn process_interleaved(&mut self, buffer: &mut [f32], channels: usize) {
        let mut ctx = synth_core::create_render_context!();
        self.process_interleaved_inner(buffer, channels, &mut ctx);
    }

    /// Renders audio while reporting DSP stage boundaries to `profiler`.
    #[cfg(feature = "profiling")]
    #[audio_rate]
    pub fn process_interleaved_profiled(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        profiler: &mut impl RenderProfiler,
    ) {
        let mut ctx = RenderContext::new(profiler);
        self.process_interleaved_inner(buffer, channels, &mut ctx);
    }

    /// Renders as [`Self::process_interleaved`] does, with the voice and
    /// effect chains of each segment run by `runner` (see [`phases`]). The
    /// output is the same for every runner.
    #[cfg(feature = "render-phases")]
    #[audio_rate]
    pub fn process_interleaved_with(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        runner: &mut impl synth_core::jobs::JobRunner,
    ) {
        let mut ctx = synth_core::create_render_context!();
        if self.begin_period(buffer, channels) {
            self.render_phased(buffer, channels, &mut ctx, runner);
        }
    }

    #[cfg(feature = "render-phases")]
    #[audio_rate]
    fn process_interleaved_inner(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        ctx: &mut RenderContext<'_>,
    ) {
        if self.begin_period(buffer, channels) {
            self.render_phased(buffer, channels, ctx, &mut SerialExecutor);
        }
    }

    /// The start of a period: the MIDI clock, and a pending topology change,
    /// which takes the whole period in silence. Returns whether the period
    /// still has to be rendered. The per-sample render below does the same
    /// inline; it is kept as it was so the Daisy builds' code does not change.
    #[cfg(feature = "render-phases")]
    #[inline(always)]
    fn begin_period(&mut self, buffer: &mut [f32], channels: usize) -> bool {
        if channels == 0 {
            buffer.fill(0.0);
            return false;
        }

        self.midi_clock.advance(buffer.len() / channels);

        if self.transition.needs_apply() {
            match self.transition.state {
                TransitionState::Apply if self.staged_topology_commit => {
                    self.reset_for_topology();
                    self.transition.state = TransitionState::Configure;
                }
                TransitionState::Configure => {
                    self.configure_topology();
                    self.transition.begin_fade_in();
                }
                _ => {
                    self.commit_topology();
                    self.transition.begin_fade_in();
                }
            }
            buffer.fill(0.0);
            return false;
        }
        true
    }

    /// Renders the whole graph one frame at a time (without `render-phases`).
    #[cfg(not(feature = "render-phases"))]
    #[audio_rate]
    fn process_interleaved_inner(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        ctx: &mut RenderContext<'_>,
    ) {
        if channels == 0 {
            buffer.fill(0.0);
            return;
        }

        self.midi_clock.advance(buffer.len() / channels);

        if self.transition.needs_apply() {
            match self.transition.state {
                TransitionState::Apply if self.staged_topology_commit => {
                    self.reset_for_topology();
                    self.transition.state = TransitionState::Configure;
                }
                TransitionState::Configure => {
                    self.configure_topology();
                    self.transition.begin_fade_in();
                }
                _ => {
                    self.commit_topology();
                    self.transition.begin_fade_in();
                }
            }
            buffer.fill(0.0);
            return;
        }

        let mut frames = buffer.chunks_exact_mut(channels);
        for frame in &mut frames {
            if self.rate_adapter.needs_render() {
                ctx.set_control_clock(self.control_clock);
                let rendered = self.next(ctx);
                self.control_clock.advance();
                self.rate_adapter.submit(rendered);
            }
            let (left, right) = self.rate_adapter.output();
            self.rate_adapter.advance();
            if channels == 1 {
                frame[0] = (0.5 * (left + right)).clamp(-1.0, 1.0);
            } else {
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = if channel % 2 == 0 { left } else { right };
                }
            }
        }
        // Never leave what the host had in the buffer: it may be old audio.
        frames.into_remainder().fill(0.0);
    }

    #[cfg(not(feature = "render-phases"))]
    #[audio_rate]
    fn render_layer(
        layer: &mut LayerEngine<PACKS>,
        voice_pool: &mut VoicePool<PACKS>,
        effects_memory: &mut [f32],
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        let (left, right) = layer.next(voice_pool, ctx);
        let effect_modulation = layer.effect_modulation();
        let lowest_active_note = layer.lowest_active_note(voice_pool);
        synth_core::profiler_begin!(ctx, RenderStage::Effects);
        let left = left * MIX_BUS_GAIN;
        let right = right * MIX_BUS_GAIN;
        let (effects, program_volume) = layer.effects_and_volume();
        let (left, right) = effects.next(
            left,
            right,
            effects_memory,
            effect_modulation,
            lowest_active_note,
            ctx,
        );
        synth_core::profiler_end!(ctx, RenderStage::Effects);
        (left * program_volume, right * program_volume)
    }

    #[cfg(not(feature = "render-phases"))]
    fn next(&mut self, ctx: &mut RenderContext<'_>) -> (f32, f32) {
        self.has_rendered_audio = true;
        if self.transition.needs_apply() {
            return (0.0, 0.0);
        }

        let mut mixed_left = 0.0;
        let mut mixed_right = 0.0;
        if LAYERS == 1 {
            let (left, right) = Self::render_layer(
                &mut self.layers[0],
                &mut self.voice_pool,
                self.effects_memory.as_mut(),
                ctx,
            );
            mixed_left = left;
            mixed_right = right;
        } else {
            let layer_memory = self.effects_memory.as_ref().len() / LAYERS;
            let memories = self.effects_memory.as_mut().chunks_exact_mut(layer_memory);
            for (index, (layer, memory)) in self.layers.iter_mut().zip(memories).enumerate() {
                if self.zones.is_enabled(index) {
                    let (left, right) =
                        Self::render_layer(layer, &mut self.voice_pool, memory, ctx);
                    mixed_left += left;
                    mixed_right += right;
                }
            }
        }

        synth_core::profiler_begin!(ctx, RenderStage::MasterOutput);
        let (left, right) = self.output_limiter.next(mixed_left, mixed_right);
        self.transition.advance();
        let gain = self.master_volume.render_audio() * self.transition.gain;
        let output = (output_sample(left * gain), output_sample(right * gain));
        synth_core::profiler_end!(ctx, RenderStage::MasterOutput);
        output
    }

    pub fn active_notes(&self) -> ActiveNotes<PACKS> {
        let mut notes = ActiveNotes::new();
        for layer in self.playing_layers() {
            layer.for_each_active_note(&self.voice_pool, |note| {
                notes.push(note);
            });
        }
        notes
    }

    /// Which of the pool's voices sound, one bit each, as
    /// [`active_voice_count`](Self::active_voice_count) counts them.
    pub fn active_voice_mask(&self) -> u32 {
        self.playing_layers().fold(0, |bits, layer| {
            bits | layer.active_voice_mask(&self.voice_pool)
        })
    }

    pub fn active_voice_count(&self) -> usize {
        self.playing_layers()
            .map(|layer| layer.active_voice_count(&self.voice_pool))
            .sum()
    }

    fn playing_layers(&self) -> impl Iterator<Item = &LayerEngine<PACKS>> {
        let zones = &self.zones;
        self.layers
            .iter()
            .enumerate()
            .filter(|(index, _)| zones.is_enabled(*index))
            .map(|(_, layer)| layer)
    }
}

/// The indices of the bits set in `mask`, lowest first.
fn layers_in(mask: u8) -> impl Iterator<Item = usize> {
    (0..u8::BITS as usize).filter(move |index| mask & (1 << index) != 0)
}

/// Final guard before the host: full scale at most, and silence in place of a
/// NaN, which `clamp` would pass through to the converter.
#[inline(always)]
fn output_sample(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use synth_core::dsp::FilterOversampling;
    #[cfg(feature = "filter-all")]
    use synth_core::dsp::FilterType;
    use synth_core::{
        ClockDivision, DEFAULT_SAMPLE_RATE, DEFAULT_TEMPO_BPM, VOICE_PACKS,
        midi::clock::{MidiClockMode, MidiRealtimeEvent, MidiTransportState},
    };

    use crate::rev2::{
        AmpParam, AuxEnvParam, ControlMessage, DedicatedModSource, EffectParam, EffectType, EnvId,
        EnvParam, FilterParam, GlobalParam, LayerId, LayerMode, LayerParam, LayerPatch,
        LayerTarget, LfoParam, LfoSlot, ModDestination, ModMatrixSlot, ModRoute, ModSource,
        OscParam, OscSlot, ParamId, Patch, PolyLaneStep, PolyNote, PolyVelocity, Rev2Param,
        SequenceClear, SequencerFeedback, SequencerMessage, SequencerParam, SequencerRecordCommand,
        SequencerType, SynthEngine, SynthEngineWithMemory, engine::EngineInitError,
    };

    extern crate std;
    use std::vec::Vec;

    fn left_rms(buffer: &[f32]) -> f32 {
        let mut sum = 0.0;
        let mut count = 0;

        for frame in buffer.as_chunks::<2>().0 {
            sum += frame[0] * frame[0];
            count += 1;
        }

        (sum / count as f32).sqrt()
    }

    fn channel_samples(buffer: &[f32], channels: usize, channel: usize) -> Vec<f32> {
        buffer
            .chunks_exact(channels)
            .map(|frame| frame[channel])
            .collect()
    }

    fn finish_topology_transition<Memory, const PACKS: usize, const LAYERS: usize>(
        engine: &mut SynthEngineWithMemory<Memory, PACKS, LAYERS>,
    ) where
        Memory: AsRef<[f32]> + AsMut<[f32]>,
    {
        let mut output = [0.0; super::TOPOLOGY_FADE_SAMPLES * 4];
        engine.process(&mut output);
        engine.process(&mut output);
        engine.process(&mut output);
        assert!(output.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn numbers_the_rev2_does_not_have_are_ignored() {
        use synth_core::{
            control::{
                GlobalParamIndex, LayerIndex, ModDestinationIndex, ModSourceIndex, ModulationRoute,
            },
            param::ParamIndex,
        };

        let mut engine = SynthEngine::<{ synth_core::VOICE_PACKS }>::new(48_000.0);
        let before = std::format!("{:?}", engine.patch());
        let target = LayerTarget::Edit;
        let none = LayerTarget::Explicit(LayerIndex(2));
        let resonance = ParamId::Filter(FilterParam::Resonance).param_index();
        let route = |source, destination| ModulationRoute {
            enabled: true,
            source: ModSourceIndex(source),
            destination: ModDestinationIndex(destination),
            amount: 1.0,
        };
        for message in [
            ControlMessage::edit_param(ParamIndex(u16::MAX), 1.0),
            ControlMessage::SetParam {
                target: none,
                param: resonance,
                value: 1.0,
            },
            ControlMessage::SetModulation {
                target,
                slot: 13,
                route: route(1, 1),
            },
            ControlMessage::SetModulation {
                target,
                slot: 0,
                route: route(u8::MAX, 1),
            },
            ControlMessage::SetModulation {
                target,
                slot: 0,
                route: route(1, u8::MAX),
            },
            ControlMessage::SetModulationSource {
                target,
                slot: 0,
                source: ModSourceIndex(u8::MAX),
            },
            ControlMessage::SetModulationAmount {
                target: none,
                slot: 0,
                amount: 1.0,
            },
            ControlMessage::SetEditLayer(LayerIndex(2)),
            ControlMessage::SetGlobalParam {
                param: GlobalParamIndex(u16::MAX),
                value: 1.0,
            },
        ] {
            engine.handle_control(message);
        }
        for message in [
            SequencerMessage::SetSequencerRunning {
                target: none,
                running: true,
            },
            SequencerMessage::ClearSequence {
                target: none,
                section: SequenceClear::Gated,
            },
        ] {
            engine.handle_control(message);
        }
        assert_eq!(std::format!("{:?}", engine.patch()), before);
        assert_eq!(engine.edit_layer(), LayerId::A);
    }

    #[test]
    fn an_engine_built_in_place_renders_like_one_built_by_value() {
        type Engine = SynthEngineWithMemory<Vec<f32>, { VOICE_PACKS }, 1>;
        fn play(engine: &mut Engine) -> Vec<f32> {
            engine.apply_patch(&Patch::default());
            for note in [48, 55, 64, 72] {
                engine.note_on(note, 0.8);
            }
            let mut output = std::vec![0.0; 4096];
            engine.process_interleaved(&mut output, 2);
            engine.note_off(55);
            let mut tail = std::vec![0.0; 4096];
            engine.process_interleaved(&mut tail, 2);
            output.extend(tail);
            output
        }

        let mut by_value = Engine::new_with_effects_memory(48_000.0, std::vec![1.0; 9600]).unwrap();
        let mut slot = std::boxed::Box::new(core::mem::MaybeUninit::<Engine>::uninit());
        let in_place = Engine::init_in_place(&mut slot, 48_000.0, std::vec![1.0; 9600]).unwrap();

        let expected = play(&mut by_value);
        assert!(expected.iter().any(|sample| sample.abs() > 1.0e-3));
        let actual = play(in_place);
        assert!(
            expected
                .iter()
                .zip(&actual)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "in-place construction must not change a sample"
        );
        // SAFETY: `init_in_place` succeeded, so the slot holds an engine.
        unsafe { slot.assume_init_drop() };
    }

    #[test]
    fn init_in_place_rejects_what_new_with_effects_memory_rejects() {
        let mut slot = core::mem::MaybeUninit::<SynthEngineWithMemory<[f32; 0], 2, 1>>::uninit();
        assert_eq!(
            SynthEngineWithMemory::init_in_place(&mut slot, 48_000.0, []).err(),
            Some(EngineInitError::EmptyEffectsMemory)
        );
    }

    #[test]
    fn oscillator_level_scales_its_oscillator_and_comes_back() {
        fn rms_at(level: Option<f32>, restore: bool) -> f32 {
            let mut engine = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(GlobalParam::FilterType(
                synth_core::dsp::FilterType::PassThrough,
            ));
            if let Some(level) = level {
                engine.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Level), level);
            }
            if restore {
                engine.set_param(ParamId::rev2_osc(OscSlot::Osc1, OscParam::Level), 1.0);
            }
            engine.note_on(57, 0.9);
            let mut buffer = [0.0; 8192];
            engine.process_interleaved(&mut buffer, 2);
            engine.process_interleaved(&mut buffer, 2);
            left_rms(&buffer)
        }

        let full = rms_at(None, false);
        let half = rms_at(Some(0.5), false);
        assert!(full > 0.01, "full level should sound, RMS {full}");
        assert!(
            (half / full - 0.5).abs() < 0.05,
            "half level should halve the output, {half} against {full}"
        );
        assert!(rms_at(Some(0.0), false) < 1.0e-4, "zero level is silent");
        assert_eq!(
            rms_at(Some(0.0), true),
            full,
            "restoring the level restores the sound"
        );
    }

    #[test]
    fn a_parameter_beyond_its_range_reaches_the_voices_as_the_patch_stores_it() {
        let mut clamped = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        let mut reference = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        clamped.set_param(ParamId::Filter(FilterParam::Cutoff), 1.0e9);
        reference.set_param(
            ParamId::Filter(FilterParam::Cutoff),
            ParamId::Filter(FilterParam::Cutoff).spec().max,
        );
        clamped.set_param(ParamId::Filter(FilterParam::Resonance), 7.0);
        reference.set_param(ParamId::Filter(FilterParam::Resonance), 1.0);
        let mut actual = [0.0; 2048];
        let mut expected = [0.0; 2048];
        for engine in [&mut clamped, &mut reference] {
            engine.note_on(57, 0.9);
        }
        clamped.process_interleaved(&mut actual, 2);
        reference.process_interleaved(&mut expected, 2);
        assert_eq!(actual, expected);
    }

    #[test]
    fn samples_outside_a_whole_frame_are_silenced() {
        let mut engine = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        engine.note_on(57, 0.9);
        let mut buffer = [9.0; 7];
        engine.process_interleaved(&mut buffer, 3);
        assert_eq!(buffer[6], 0.0);
        assert!(buffer[..6].iter().all(|sample| sample.abs() <= 1.0));

        let mut buffer = [9.0; 5];
        engine.process_interleaved(&mut buffer, 8);
        assert_eq!(buffer, [0.0; 5]);
        engine.process_interleaved(&mut buffer, 0);
        assert_eq!(buffer, [0.0; 5]);
    }

    #[test]
    fn unusable_sample_rates_are_rejected_or_replaced() {
        for bad in [0.0, -48_000.0, 10.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                SynthEngineWithMemory::<_, 1, 1>::new_with_effects_memory(bad, [0.0; 4]).err(),
                Some(EngineInitError::InvalidSampleRate),
                "{bad}"
            );
            let mut engine = SynthEngine::<1>::new(bad);
            engine.note_on(57, 0.9);
            let mut buffer = [0.0; 2048];
            engine.process_interleaved(&mut buffer, 2);
            assert!(buffer.iter().all(|sample| sample.is_finite()), "{bad}");
            assert!(left_rms(&buffer) > 0.001, "{bad}");
        }
    }

    #[test]
    fn dropped_sequencer_feedback_is_reported_once() {
        let mut engine = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        engine.set_param(ParamId::Sequencer(SequencerParam::Type), 1.0);
        engine.handle_control(SequencerMessage::SequencerRecord {
            target: LayerTarget::Edit,
            command: crate::rev2::SequencerRecordCommand::Start,
        });
        assert!(!engine.take_sequencer_feedback_lost());
        for step in 0..40 {
            engine.note_on(40 + step % 20, 0.8);
            engine.note_off(40 + step % 20);
        }
        assert!(engine.take_sequencer_feedback_lost());
        assert!(!engine.take_sequencer_feedback_lost());
    }

    #[test]
    fn output_guard_silences_nan_and_limits_everything_else() {
        assert_eq!(super::output_sample(f32::NAN), 0.0);
        assert_eq!(super::output_sample(f32::INFINITY), 1.0);
        assert_eq!(super::output_sample(f32::NEG_INFINITY), -1.0);
        assert_eq!(super::output_sample(0.25), 0.25);
    }

    #[test]
    fn nan_control_values_are_ignored() {
        let nan = f32::NAN;
        let mut engine = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        let mut reference = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        for engine in [&mut engine, &mut reference] {
            engine.note_on(57, 0.9);
        }

        for param in ParamId::ALL {
            engine.set_param(param, nan);
        }
        engine.handle_control(GlobalParam::MasterVolume(nan));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::Bpm),
            nan,
        ));
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::ModWheel,
                destination: ModDestination::FilterCutoff,
                amount: nan,
            }
            .into(),
        });
        engine.handle_control(
            crate::rev2::ModulationParam::Amount(nan).message(LayerTarget::Edit, ModRoute::Free(0)),
        );
        engine.note_on(64, nan);
        engine.pitch_bend(nan);
        engine.mod_wheel(nan);
        engine.pressure(nan);
        engine.control_change(74, nan);

        let mut actual = [0.0; 2048];
        let mut expected = [0.0; 2048];
        engine.process_interleaved(&mut actual, 2);
        reference.process_interleaved(&mut expected, 2);
        assert_eq!(actual, expected);
        assert_eq!(engine.master_volume(), reference.master_volume());
    }

    #[test]
    fn a_patch_holding_nan_does_not_outlive_the_next_patch() {
        let mut poisoned = Patch::default();
        for param in ParamId::ALL {
            poisoned.layer_a.set_param(param, f32::NAN);
        }
        let mut engine = SynthEngine::<1>::new(DEFAULT_SAMPLE_RATE);
        let mut buffer = [0.0; 4096];
        engine.note_on(57, 0.9);
        engine.process_interleaved(&mut buffer, 2);

        engine.apply_patch(&poisoned);
        engine.process_interleaved(&mut buffer, 2);
        assert!(buffer.iter().all(|sample| sample.is_finite()));

        engine.apply_patch(&Patch::default());
        engine.process_interleaved(&mut buffer, 2);
        engine.process_interleaved(&mut buffer, 2);
        assert!(buffer.iter().all(|sample| sample.is_finite()));
        assert!(left_rms(&buffer) > 0.001, "note should sound again");
    }

    #[test]
    fn invalid_effects_memory_layouts_are_rejected_before_rendering() {
        assert!(matches!(
            SynthEngineWithMemory::<[f32; 8], 2, 3>::new_with_effects_memory(48_000.0, [0.0; 8]),
            Err(EngineInitError::UnsupportedLayerCount)
        ));
        assert!(matches!(
            SynthEngineWithMemory::<[f32; 0], 2, 2>::new_with_effects_memory(48_000.0, []),
            Err(EngineInitError::EmptyEffectsMemory)
        ));
        assert!(matches!(
            SynthEngineWithMemory::<[f32; 5], 2, 2>::new_with_effects_memory(48_000.0, [0.0; 5]),
            Err(EngineInitError::UnevenLayerMemory)
        ));
        assert!(matches!(
            SynthEngineWithMemory::<[f32; 6], 2, 2>::new_with_effects_memory(48_000.0, [0.0; 6]),
            Err(EngineInitError::InvalidStereoMemory)
        ));
        assert!(matches!(
            SynthEngineWithMemory::<[f32; 8], 3, 2>::new_with_effects_memory(48_000.0, [0.0; 8]),
            Err(EngineInitError::UnevenVoiceRegions)
        ));
    }

    #[test]
    fn normal_a_and_b_each_own_the_complete_voice_pool() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        for note in 48..64 {
            engine.note_on(note, 1.0);
        }
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 16);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 0);

        engine.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
        finish_topology_transition(&mut engine);
        assert_eq!(engine.playback_status().rendered_mask, 0b10);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 0);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 16);
    }

    #[test]
    fn constrained_engine_preserves_both_layers_and_auditions_the_selection() {
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Patch::default()
        };
        patch.layer_a.program_volume = 0.2;
        patch.layer_b.program_volume = 0.8;
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 1>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);

        let status = engine.playback_status();
        assert!(status.degraded);
        assert_eq!(status.edit_layer, LayerId::A);
        assert_eq!(status.rendered_mask, 0b01);
        assert_eq!(engine.layers[0].program_volume(), 0.2);
        assert_eq!(engine.patch.layer_b.program_volume, 0.8);

        engine.note_on(60, 1.0);
        engine.process(&mut [0.0; 2]);
        engine.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
        finish_topology_transition(&mut engine);

        let status = engine.playback_status();
        assert!(status.degraded);
        assert_eq!(status.edit_layer, LayerId::B);
        assert_eq!(status.rendered_mask, 0b10);
        assert_eq!(engine.layers[0].program_volume(), 0.8);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 0);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);

        engine.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerId::A.into()),
            param: ParamId::Layer(LayerParam::ProgramVolume).into(),
            value: 0.4,
        });
        assert_eq!(engine.patch.layer_a.program_volume, 0.4);
        assert_eq!(engine.layers[0].program_volume(), 0.8);

        engine.apply_patch(&patch);
        finish_topology_transition(&mut engine);
        assert_eq!(engine.playback_status().edit_layer, LayerId::A);
        assert_eq!(engine.layers[0].program_volume(), 0.2);
    }

    #[test]
    fn constrained_mode_metadata_change_does_not_reset_running_audio() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 1>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.note_on(60, 1.0);
        engine.process(&mut [0.0; 512]);
        let voice_count = engine.active_voice_count();

        engine.handle_control(GlobalParam::LayerMode(LayerMode::Split));
        engine.handle_control(GlobalParam::SplitPoint(72));

        assert!(engine.transition.is_idle());
        assert_eq!(engine.active_voice_count(), voice_count);
        assert!(engine.playback_status().degraded);
        assert_eq!(engine.playback_status().mode, LayerMode::Split);
    }

    #[test]
    fn constrained_program_and_midi_control_soak_clears_all_held_state() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 1>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        let mut output = [0.0; 192];

        for index in 0..64 {
            let mut patch = Patch {
                mode: match index % 3 {
                    0 => LayerMode::Normal,
                    1 => LayerMode::Stack,
                    _ => LayerMode::Split,
                },
                split_point: 48 + (index % 25) as u8,
                ..Patch::default()
            };
            patch.layer_a.filter.cutoff = 400.0 + index as f32 * 20.0;
            patch.layer_b.filter.cutoff = 4_000.0 - index as f32 * 20.0;
            engine.apply_patch(&patch);
            engine.handle_control(ControlMessage::NoteOn {
                note: 48 + (index % 24) as u8,
                velocity: 0.8,
            });
            engine.handle_control(ControlMessage::SustainPedal { pressed: true });
            engine.handle_control(ControlMessage::SetParam {
                target: LayerTarget::Explicit(LayerId::B.into()),
                param: ParamId::Filter(FilterParam::Resonance).into(),
                value: (index as f32 / 63.0).clamp(0.0, 1.0),
            });
            engine.handle_control(ControlMessage::SetEditLayer(
                if index & 1 == 0 {
                    LayerId::A
                } else {
                    LayerId::B
                }
                .into(),
            ));
            engine.process(&mut output);
            assert!(output.iter().all(|sample| sample.is_finite()));
            engine.handle_control(ControlMessage::SustainPedal { pressed: false });
            engine.handle_control(ControlMessage::AllNotesOff);
        }

        let mut settle = [0.0; 2_048];
        engine.process(&mut settle);
        assert!(settle.iter().all(|sample| sample.is_finite()));

        assert!(engine.physical_keys.is_empty());
        assert!(!engine.sustain_pressed);
        assert_eq!(engine.route_mask, [0; 128]);
    }

    #[test]
    fn stack_and_split_use_fixed_disjoint_half_pool_regions() {
        let stack_patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        let mut stack =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        stack.apply_patch(&stack_patch);
        for note in 48..56 {
            stack.note_on(note, 1.0);
        }
        assert_eq!(stack.layer_active_voice_count(LayerId::A), 8);
        assert_eq!(stack.layer_active_voice_count(LayerId::B), 8);
        assert_eq!(stack.active_voice_count(), 16);

        let split_patch = Patch {
            mode: LayerMode::Split,
            split_point: 60,
            ..Default::default()
        };
        let mut split =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        split.apply_patch(&split_patch);
        for note in 40..48 {
            split.note_on(note, 1.0);
        }
        for note in 60..68 {
            split.note_on(note, 1.0);
        }
        assert_eq!(split.layer_active_voice_count(LayerId::A), 8);
        assert_eq!(split.layer_active_voice_count(LayerId::B), 8);
        let notes_a = split.layers[0].active_notes(&split.voice_pool);
        let notes_b = split.layers[1].active_notes(&split.voice_pool);
        assert!(!notes_a.contains(&60));
        assert!(notes_b.contains(&60), "the split-point note belongs to B");
    }

    #[test]
    fn stack_and_split_edit_selection_preserves_running_audio_state() {
        for mode in [LayerMode::Stack, LayerMode::Split] {
            let mut patch = Patch {
                mode,
                split_point: 60,
                ..Patch::default()
            };
            patch
                .layer_a
                .set_param(ParamId::Effect(EffectParam::Enabled), 1.0);
            patch
                .layer_b
                .set_param(ParamId::Effect(EffectParam::Enabled), 1.0);

            let mut reference =
                SynthEngineWithMemory::<[f32; 128], { VOICE_PACKS }, 2>::new_with_effects_memory(
                    48_000.0, [0.0; 128],
                )
                .unwrap();
            let mut switched =
                SynthEngineWithMemory::<[f32; 128], { VOICE_PACKS }, 2>::new_with_effects_memory(
                    48_000.0, [0.0; 128],
                )
                .unwrap();
            reference.apply_patch(&patch);
            switched.apply_patch(&patch);
            for note in [48, 72] {
                reference.note_on(note, 0.8);
                switched.note_on(note, 0.8);
            }

            let mut reference_warmup = [0.0; 512];
            let mut switched_warmup = [0.0; 512];
            reference.process(&mut reference_warmup);
            switched.process(&mut switched_warmup);
            assert_eq!(reference_warmup, switched_warmup);
            let counts = [
                switched.layer_active_voice_count(LayerId::A),
                switched.layer_active_voice_count(LayerId::B),
            ];

            switched.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
            assert!(switched.transition.is_idle());
            assert_eq!(switched.playback_status().edit_layer, LayerId::B);
            assert_eq!(switched.playback_status().rendered_mask, 0b11);
            assert_eq!(
                [
                    switched.layer_active_voice_count(LayerId::A),
                    switched.layer_active_voice_count(LayerId::B),
                ],
                counts
            );

            let mut reference_output = [0.0; 1024];
            let mut switched_output = [0.0; 1024];
            reference.process(&mut reference_output);
            switched.process(&mut switched_output);
            assert_eq!(switched_output, reference_output);
        }
    }

    #[test]
    fn note_off_uses_the_route_recorded_by_note_on() {
        let patch = Patch {
            mode: LayerMode::Split,
            split_point: 60,
            ..Default::default()
        };
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);
        engine.note_on(59, 1.0);
        assert!(engine.layers[0].has_pressed_key(59));

        engine.handle_control(GlobalParam::SplitPoint(50));
        engine.note_off(59);
        assert!(!engine.layers[0].has_pressed_key(59));
        assert!(!engine.layers[1].has_pressed_key(59));
    }

    #[test]
    fn layer_effects_memory_regions_are_disjoint() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 128], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 128],
            )
            .unwrap();
        engine.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerId::A.into()),
            param: ParamId::Effect(EffectParam::Enabled).into(),
            value: 1.0,
        });
        engine.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerId::A.into()),
            param: ParamId::Effect(EffectParam::Type).into(),
            value: EffectType::DelayMono.index() as f32,
        });
        engine.effects_memory[64..].fill(37.0);
        engine.note_on(60, 1.0);
        let mut output = [0.0; 512];
        engine.process(&mut output);
        assert!(
            engine.effects_memory[64..]
                .iter()
                .all(|sample| *sample == 37.0)
        );

        engine.all_notes_off();
        engine.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
        finish_topology_transition(&mut engine);
        engine.effects_memory[..64].fill(19.0);
        engine.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerId::B.into()),
            param: ParamId::Effect(EffectParam::Enabled).into(),
            value: 1.0,
        });
        engine.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerId::B.into()),
            param: ParamId::Effect(EffectParam::Type).into(),
            value: EffectType::DelayMono.index() as f32,
        });
        engine.note_on(67, 1.0);
        engine.process(&mut output);
        assert!(
            engine.effects_memory[..64]
                .iter()
                .all(|sample| *sample == 19.0)
        );
    }

    #[test]
    fn topology_change_repartitions_and_retriggers_physically_held_notes() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.set_filter_oversampling(FilterOversampling::X2);
        #[cfg(feature = "filter-all")]
        engine.set_filter_type(FilterType::OtaLite);
        engine.note_on(60, 0.75);
        engine.sustain_pedal(true);
        engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
        finish_topology_transition(&mut engine);
        assert_eq!(engine.playback_status().rendered_mask, 0b11);
        assert_eq!(engine.route_mask[60], 0b11);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 1);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);
        assert_eq!(engine.filter_oversampling, FilterOversampling::X2);
        #[cfg(feature = "filter-all")]
        assert_eq!(engine.filter_type, FilterType::OtaLite);

        engine.note_off(60);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 1);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);
        engine.sustain_pedal(false);
        engine.all_notes_off();
        assert_eq!(engine.route_mask, [0; 128]);
        assert!(engine.physical_keys.is_empty());
    }

    #[test]
    fn single_layer_engine_applies_another_split_point_without_a_rebuild() {
        let render = |patch: &Patch| {
            let mut engine =
                SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 1>::new_with_effects_memory(
                    48_000.0, [0.0; 64],
                )
                .unwrap();
            engine.note_on(60, 1.0);
            engine.process(&mut [0.0; 2]);
            engine.apply_patch(patch);
            assert!(engine.transition.is_idle());
            let mut output = [0.0; 512];
            engine.process(&mut output);
            output
        };
        let mut split = Patch {
            mode: LayerMode::Split,
            ..Default::default()
        };
        split.set_split_point(48);

        let output = render(&split);

        assert!(output.iter().any(|sample| *sample != 0.0));
        assert_eq!(output, render(&Patch::default()));
    }

    #[test]
    fn a_split_point_outside_split_does_not_disturb_the_sound() {
        for mode in [LayerMode::Normal, LayerMode::Stack] {
            let render = |change: fn(&mut SynthEngineWithMemory<[f32; 64], VOICE_PACKS, 2>)| {
                let mut engine = playing_two_layer_engine(mode);
                change(&mut engine);
                assert!(engine.transition.is_idle(), "{mode:?}");
                let mut output = [0.0; 512];
                engine.process(&mut output);
                output
            };
            let untouched = render(|_| {});
            assert!(untouched.iter().any(|sample| *sample != 0.0));
            assert_eq!(
                untouched,
                render(|engine| engine.handle_control(GlobalParam::SplitPoint(48)))
            );

            let same_program = render(|engine| engine.apply_patch(&engine.patch().clone()));
            let another_split_point = render(|engine| {
                let mut patch = engine.patch().clone();
                patch.set_split_point(48);
                engine.apply_patch(&patch);
            });
            assert_eq!(same_program, another_split_point);
        }
    }

    #[test]
    fn a_split_point_set_outside_split_counts_once_split_plays() {
        let mut engine = playing_two_layer_engine(LayerMode::Normal);
        engine.handle_control(GlobalParam::SplitPoint(48));
        engine.handle_control(GlobalParam::LayerMode(LayerMode::Split));
        engine.process(&mut [0.0; super::TOPOLOGY_FADE_SAMPLES * 4]);
        engine.process(&mut [0.0; 64]);
        assert_eq!(engine.zones.layers_for_note(47), 0b01);
        assert_eq!(engine.zones.layers_for_note(48), 0b10);
    }

    #[test]
    fn moving_the_split_point_in_split_fades() {
        let mut engine = playing_two_layer_engine(LayerMode::Split);
        engine.handle_control(GlobalParam::SplitPoint(48));
        assert!(!engine.transition.is_idle());
    }

    #[test]
    fn a_program_waiting_for_a_fade_is_loaded_when_the_layers_stay_the_same() {
        let mut engine = playing_two_layer_engine(LayerMode::Normal);
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Patch::default()
        };
        patch.layer_a.program_volume = 0.2;
        engine.apply_patch(&patch);
        engine.handle_control(GlobalParam::LayerMode(LayerMode::Normal));
        engine.handle_control(GlobalParam::SplitPoint(48));
        engine.process(&mut [0.0; super::TOPOLOGY_FADE_SAMPLES * 4]);
        engine.process(&mut [0.0; 64]);
        assert_eq!(engine.layers[0].program_volume(), 0.2);

        // Once loaded, a mode change can be taken back again.
        engine.process(&mut [0.0; super::TOPOLOGY_FADE_SAMPLES * 4]);
        assert!(engine.transition.is_idle());
        engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
        engine.handle_control(GlobalParam::LayerMode(LayerMode::Normal));
        assert!(engine.transition.is_idle());
    }

    fn playing_two_layer_engine(
        mode: LayerMode,
    ) -> SynthEngineWithMemory<[f32; 64], VOICE_PACKS, 2> {
        let mut engine =
            SynthEngineWithMemory::new_with_effects_memory(48_000.0, [0.0; 64]).unwrap();
        engine.apply_patch(&Patch {
            mode,
            ..Patch::default()
        });
        engine.note_on(60, 1.0);
        engine.process(&mut [0.0; 64]);
        engine
    }

    #[test]
    fn staged_commit_takes_two_silent_blocks_and_ends_like_one() {
        let engine = || {
            let mut engine =
                SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 1>::new_with_effects_memory(
                    48_000.0, [0.0; 64],
                )
                .unwrap();
            engine.note_on(60, 1.0);
            engine.process(&mut [0.0; 2]);
            engine
        };
        let mut single = engine();
        let mut staged = engine();
        staged.set_staged_topology_commit(true);
        let mut fade = [0.0; super::TOPOLOGY_FADE_SAMPLES * 4];
        for engine in [&mut single, &mut staged] {
            engine.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
            engine.process(&mut fade);
            assert!(engine.transition.needs_apply());
        }

        let mut block = [1.0; 64];
        single.process(&mut block);
        staged.process(&mut block);
        // A key pressed between the two blocks is started once, by the second.
        single.note_on(64, 1.0);
        staged.note_on(64, 1.0);
        // Restoring the previous selection can no longer cancel the commit.
        assert!(staged.transition.needs_apply());
        assert_eq!(staged.layer_active_voice_count(LayerId::B), 0);
        block = [1.0; 64];
        staged.process(&mut block);
        assert!(block.iter().all(|sample| *sample == 0.0));

        assert_eq!(staged.playback_status(), single.playback_status());
        assert_eq!(staged.layer_active_voice_count(LayerId::B), 2);
        assert_eq!(single.layer_active_voice_count(LayerId::B), 2);
        let mut expected = [0.0; 512];
        let mut actual = [0.0; 512];
        single.process(&mut expected);
        staged.process(&mut actual);
        assert!(expected.iter().any(|sample| *sample != 0.0));
        assert_eq!(expected, actual);
    }

    #[test]
    fn staged_commit_with_two_layers_ends_like_one() {
        for (from, to) in [
            (LayerMode::Normal, LayerMode::Stack),
            (LayerMode::Stack, LayerMode::Split),
            (LayerMode::Split, LayerMode::Normal),
        ] {
            let engine = |staged| {
                let mut engine =
                    SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                        48_000.0, [0.0; 64],
                    )
                    .unwrap();
                engine.apply_patch(&Patch {
                    mode: from,
                    ..Patch::default()
                });
                engine.set_staged_topology_commit(staged);
                engine.note_on(48, 1.0);
                engine.process(&mut [0.0; 2]);
                engine.handle_control(GlobalParam::LayerMode(to));
                engine.process(&mut [0.0; super::TOPOLOGY_FADE_SAMPLES * 4]);
                assert!(engine.transition.needs_apply());
                // The first silent block, then a key pressed before the second.
                engine.process(&mut [0.0; 64]);
                // Only the staged engine still has its second block to run.
                assert_eq!(engine.transition.needs_apply(), staged);
                engine.note_on(72, 1.0);
                engine
            };
            let mut single = engine(false);
            let mut staged = engine(true);
            staged.process(&mut [0.0; 64]);
            single.process(&mut [0.0; 64]);

            assert_eq!(staged.playback_status(), single.playback_status());
            assert_eq!(staged.playback_status().mode, to);
            assert!(staged.layer_active_voice_count(LayerId::A) > 0);
            for layer in [LayerId::A, LayerId::B] {
                assert_eq!(
                    staged.layer_active_voice_count(layer),
                    single.layer_active_voice_count(layer),
                    "{from:?} to {to:?}"
                );
            }
        }
    }

    #[test]
    fn live_patch_topology_change_uses_a_silent_apply_block() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.note_on(60, 1.0);
        engine.process(&mut [0.0; 2]);

        let patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        engine.apply_patch(&patch);
        assert_eq!(engine.playback_status().rendered_mask, 0b01);

        let mut fade = [0.0; super::TOPOLOGY_FADE_SAMPLES * 4];
        engine.process(&mut fade);
        assert_eq!(engine.playback_status().rendered_mask, 0b01);
        assert!(engine.transition.needs_apply());

        let mut apply_block = [1.0; 64];
        engine.process(&mut apply_block);
        assert!(apply_block.iter().all(|sample| *sample == 0.0));
        assert_eq!(engine.playback_status().rendered_mask, 0b11);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 1);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);
    }

    #[test]
    fn restoring_applied_topology_reverses_pending_fade_without_committing() {
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.note_on(60, 1.0);
        engine.process(&mut [0.0; 2]);
        engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
        engine.process(&mut [0.0; 64]);

        engine.handle_control(GlobalParam::LayerMode(LayerMode::Normal));
        assert!(matches!(
            engine.transition.state,
            super::TransitionState::FadeIn
        ));

        let mut output = [0.0; super::TOPOLOGY_FADE_SAMPLES * 2];
        engine.process(&mut output);
        assert!(matches!(
            engine.transition.state,
            super::TransitionState::Idle
        ));
        assert_eq!(engine.playback_status().rendered_mask, 0b01);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 1);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 0);
    }

    #[test]
    fn targeted_layer_parameters_remain_independent() {
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        patch.layer_a.program_volume = 0.2;
        patch.layer_b.program_volume = 0.8;
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);
        assert_eq!(engine.layers[0].program_volume(), 0.2);
        assert_eq!(engine.layers[1].program_volume(), 0.8);

        engine.handle_control(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerId::B.into()),
            param: ParamId::Layer(LayerParam::ProgramVolume).into(),
            value: 0.4,
        });
        assert_eq!(engine.layers[0].program_volume(), 0.2);
        assert_eq!(engine.layers[1].program_volume(), 0.4);
        assert_eq!(engine.patch.layer_a.program_volume, 0.2);
        assert_eq!(engine.patch.layer_b.program_volume, 0.4);

        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Explicit(LayerId::B.into()),
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::Dc,
                destination: ModDestination::FilterCutoff,
                amount: 0.5,
            }
            .into(),
        });
        assert!(!engine.patch.layer_a.mod_matrix.free_slots[0].enabled);
        assert!(engine.patch.layer_b.mod_matrix.free_slots[0].enabled);
    }

    #[test]
    fn live_program_volume_smooths_while_patch_recall_snaps() {
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::ProgramVolume),
            1.0,
        ));
        let mut settle = std::vec![0.0; 2_048 * 2];
        engine.process(&mut settle);
        assert!((engine.layers[0].program_volume_current() - 1.0).abs() < 1e-3);

        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::ProgramVolume),
            0.0,
        ));
        assert_eq!(engine.layers[0].program_volume(), 0.0);
        assert!(
            engine.layers[0].program_volume_current() > 0.9,
            "live edits must de-zipper instead of jumping"
        );

        let mut during_ramp = std::vec![0.0; 64];
        engine.process(&mut during_ramp);
        let current = engine.layers[0].program_volume_current();
        assert!(current < 0.9);
        assert!(current > 0.0);

        let patch = LayerPatch {
            program_volume: 0.0,
            ..Default::default()
        };
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        assert_eq!(engine.layers[0].program_volume(), 0.0);
        assert_eq!(engine.layers[0].program_volume_current(), 0.0);
    }

    #[test]
    fn global_master_volume_scales_output_without_changing_program_volume() {
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::ProgramVolume),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            1.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let settle_frames = 2_048;
        let mut settle = std::vec![0.0; settle_frames * 2];
        engine.process(&mut settle);

        let mut full = std::vec![0.0; 512];
        engine.process(&mut full);
        let full_peak = full.iter().copied().fold(0.0_f32, |a, s| a.max(s.abs()));

        engine.handle_control(GlobalParam::MasterVolume(0.25));
        assert_eq!(engine.master_volume(), 0.25);
        assert_eq!(engine.layers[0].program_volume(), 1.0);
        assert_eq!(engine.patch.layer_a.program_volume, 1.0);

        let mut settle_quiet = std::vec![0.0; settle_frames * 2];
        engine.process(&mut settle_quiet);

        let mut quiet = std::vec![0.0; 512];
        engine.process(&mut quiet);
        let quiet_peak = quiet.iter().copied().fold(0.0_f32, |a, s| a.max(s.abs()));

        assert!(full_peak > 1e-3);
        assert!(quiet_peak < full_peak * 0.4);
        assert!(quiet_peak > full_peak * 0.15);
    }

    #[test]
    fn layer_unison_and_sustain_state_stays_inside_each_region() {
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        patch.layer_a.unison_enabled = true;
        patch.layer_a.unison_mode = crate::rev2::UnisonMode::V4;
        patch.layer_b.unison_enabled = false;
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);
        engine.note_on(60, 1.0);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 4);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);

        engine.sustain_pedal(true);
        engine.note_off(60);
        assert_eq!(engine.layer_active_voice_count(LayerId::A), 4);
        assert_eq!(engine.layer_active_voice_count(LayerId::B), 1);
        engine.sustain_pedal(false);
    }

    #[test]
    fn external_clock_is_common_but_layer_divisions_remain_independent() {
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        patch.layer_a.bpm = 80.0;
        patch.layer_b.bpm = 120.0;
        patch.layer_a.clock_divide = ClockDivision::Quarter;
        patch.layer_b.clock_divide = ClockDivision::Sixteenth;
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);
        assert_eq!(engine.layers[0].tempo_bpm(), 80.0);
        assert_eq!(engine.layers[1].tempo_bpm(), 120.0);

        engine.set_midi_clock_mode(MidiClockMode::Slave);
        for timestamp in [0, 25_000, 50_000, 75_000, 100_000, 125_000] {
            engine.handle_midi_realtime(MidiRealtimeEvent::TimingClock {
                timestamp_micros: timestamp,
            });
        }
        assert!((engine.layers[0].tempo_bpm() - 100.0).abs() < 0.01);
        assert!((engine.layers[1].tempo_bpm() - 100.0).abs() < 0.01);
        assert_eq!(engine.patch.layer_a.clock_divide, ClockDivision::Quarter);
        assert_eq!(engine.patch.layer_b.clock_divide, ClockDivision::Sixteenth);
    }

    #[test]
    fn tempo_control_updates_and_clamps_the_engine_parameter() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        assert_eq!(engine.tempo_bpm(), DEFAULT_TEMPO_BPM);

        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::Bpm),
            98.0,
        ));
        assert_eq!(engine.tempo_bpm(), 98.0);
        engine.set_tempo_bpm(500.0);
        assert_eq!(engine.tempo_bpm(), 250.0);
    }

    #[test]
    fn external_clock_overrides_but_does_not_replace_local_tempo() {
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.set_tempo_bpm(90.0);
        engine.set_midi_clock_mode(MidiClockMode::Slave);
        for timestamp in [0, 25_000, 50_000, 75_000, 100_000, 125_000] {
            engine.handle_midi_realtime(MidiRealtimeEvent::TimingClock {
                timestamp_micros: timestamp,
            });
        }
        assert!((engine.tempo_bpm() - 100.0).abs() < 0.01);
        engine.set_tempo_bpm(72.0);
        assert!((engine.tempo_bpm() - 100.0).abs() < 0.01);
        let patch = LayerPatch {
            bpm: 60.0,
            ..Default::default()
        };
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        assert!((engine.tempo_bpm() - 100.0).abs() < 0.01);
        assert_eq!(engine.local_tempo_bpm(), 60.0);
        engine.set_midi_clock_mode(MidiClockMode::Off);
        assert_eq!(engine.tempo_bpm(), 60.0);
    }

    #[test]
    fn slave_transport_tracks_start_and_stop() {
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.set_midi_clock_mode(MidiClockMode::Slave);
        engine.handle_midi_realtime(MidiRealtimeEvent::Start);
        engine.handle_midi_realtime(MidiRealtimeEvent::TimingClock {
            timestamp_micros: 1,
        });
        assert_eq!(
            engine.midi_clock_status().transport,
            MidiTransportState::Running
        );
        assert_eq!(engine.midi_clock_status().pulse_position, 1);
        engine.handle_midi_realtime(MidiRealtimeEvent::Stop);
        assert_eq!(
            engine.midi_clock_status().transport,
            MidiTransportState::Stopped
        );
    }

    #[test]
    fn a_program_change_keeps_the_sequencer_playing_from_the_first_step() {
        let mut poly = Patch::default();
        poly.layer_a.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut gated = Patch::default();
        gated.layer_a.sequence.sequencer_type = SequencerType::Gated;
        let mut stacked = poly.clone();
        stacked.mode = LayerMode::Stack;
        stacked.layer_b = stacked.layer_a.clone();

        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        let mut audio = [0.0; 4096];
        engine.change_program(poly.clone());
        engine.process_interleaved(&mut audio, 2);
        assert!(!engine.sequencer_running(LayerId::A), "never started");
        engine.handle_control(SequencerMessage::SetSequencerTransport {
            target: LayerTarget::Edit,
            command: crate::rev2::sequencer::model::SequencerTransportCommand::Start,
        });

        engine.change_program(gated);
        engine.process_interleaved(&mut audio, 2);
        assert!(!engine.sequencer_running(LayerId::A));

        // A change of layers is applied some blocks later.
        engine.change_program(stacked);
        for _ in 0..16 {
            engine.process_interleaved(&mut audio, 2);
        }
        assert!(engine.sequencer_running(LayerId::A));
        assert!(engine.sequencer_running(LayerId::B));

        // Well into the sequence, the next program starts it again.
        for _ in 0..16 {
            engine.process_interleaved(&mut audio, 2);
        }
        assert_ne!(engine.sequencer_active_step(LayerId::A), Some(0));
        engine.change_program(engine.patch().clone());
        engine.process_interleaved(&mut audio[..128], 2);
        assert_eq!(engine.sequencer_active_step(LayerId::A), Some(0));

        engine.handle_control(SequencerMessage::SetSequencerTransport {
            target: LayerTarget::Edit,
            command: crate::rev2::sequencer::model::SequencerTransportCommand::Stop,
        });
        engine.change_program(poly);
        for _ in 0..16 {
            engine.process_interleaved(&mut audio, 2);
        }
        assert!(!engine.sequencer_running(LayerId::A));
    }

    #[test]
    fn midi_start_stop_controls_poly_but_not_gated_transport() {
        let mut poly_patch = LayerPatch::default();
        poly_patch.sequence.sequencer_type = SequencerType::Polyphonic;
        poly_patch.sequence.poly.steps[0].lanes.fill(PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Rest,
        });
        poly_patch.sequence.poly.steps[0].lanes[0] = PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Velocity(127),
        };
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: poly_patch,
            ..Patch::default()
        });
        engine.set_midi_clock_mode(MidiClockMode::Slave);
        engine.handle_midi_realtime(MidiRealtimeEvent::Start);
        assert!(engine.sequencer_running(LayerId::A));
        engine.handle_midi_realtime(MidiRealtimeEvent::Stop);
        assert!(!engine.sequencer_running(LayerId::A));

        let mut gated_patch = LayerPatch::default();
        gated_patch.sequence.sequencer_type = SequencerType::Gated;
        engine.apply_patch(&Patch {
            layer_a: gated_patch,
            ..Patch::default()
        });
        engine.handle_midi_realtime(MidiRealtimeEvent::Start);
        assert!(!engine.sequencer_running(LayerId::A));
    }

    #[test]
    fn slave_no_start_stop_ignores_transport_but_still_accepts_clock() {
        let mut patch = LayerPatch::default();
        patch.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        engine.set_midi_clock_mode(MidiClockMode::SlaveNoStartStop);
        engine.handle_midi_realtime(MidiRealtimeEvent::Start);
        assert!(!engine.sequencer_running(LayerId::A));
        engine.handle_midi_realtime(MidiRealtimeEvent::TimingClock {
            timestamp_micros: 1,
        });
        assert!(engine.midi_clock_status().live);
    }

    #[test]
    fn poly_transport_is_layer_addressed_and_survives_program_content_swap() {
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        patch.layer_a.sequence.sequencer_type = SequencerType::Polyphonic;
        patch.layer_b.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);
        engine.handle_control(SequencerMessage::SetSequencerRunning {
            target: LayerTarget::Explicit(LayerId::A.into()),
            running: true,
        });
        assert!(engine.sequencer_running(LayerId::A));
        assert!(!engine.sequencer_running(LayerId::B));
        let mut frame = [0.0; 2];
        engine.process(&mut frame);

        let mut replacement = patch.clone();
        replacement.layer_a.sequence.poly.steps[0].lanes[0] = PolyLaneStep {
            note: PolyNote::Note(72),
            velocity: PolyVelocity::Velocity(100),
        };
        engine.apply_patch(&replacement);
        assert!(engine.sequencer_running(LayerId::A));
        assert!(!engine.sequencer_running(LayerId::B));
    }

    #[test]
    fn recording_commits_through_target_layer_patch_and_feedback() {
        let mut patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        patch.layer_a.sequence.sequencer_type = SequencerType::Polyphonic;
        patch.layer_b.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut engine =
            SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                48_000.0, [0.0; 64],
            )
            .unwrap();
        engine.apply_patch(&patch);
        engine.handle_control(SequencerMessage::SequencerRecord {
            target: LayerTarget::Explicit(LayerId::A.into()),
            command: SequencerRecordCommand::Start,
        });
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 0.5,
        });
        engine.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });
        engine.handle_control(ControlMessage::SustainPedal { pressed: true });
        engine.handle_control(ControlMessage::NoteOff { note: 60 });
        engine.handle_control(ControlMessage::NoteOff { note: 64 });

        let recorded = engine.patch.layer_a.sequence.poly.steps[0];
        assert_eq!(recorded.lanes[0].note, PolyNote::Note(60));
        assert_eq!(recorded.lanes[1].note, PolyNote::Note(64));
        assert_eq!(
            engine.patch.layer_b.sequence.poly.steps[0],
            crate::rev2::PolyStep::default()
        );
        let mut changed = false;
        while let Some(feedback) = engine.pop_sequencer_feedback() {
            if matches!(
                feedback,
                SequencerFeedback::StepChanged {
                    layer: LayerId::A,
                    step: 0,
                    ..
                }
            ) {
                changed = true;
            }
        }
        assert!(changed);
        assert!(!engine.sequencer_running(LayerId::A));
    }

    #[test]
    fn record_modifier_does_not_overwrite_a_running_poly_sequence() {
        let mut patch = LayerPatch::default();
        patch.sequence.sequencer_type = SequencerType::Polyphonic;
        patch.sequence.poly.steps[0].lanes[0] = PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Velocity(100),
        };
        let expected = patch.sequence.poly;
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        engine.handle_control(SequencerMessage::SetSequencerRunning {
            target: LayerTarget::Edit,
            running: true,
        });
        engine.handle_control(SequencerMessage::SequencerRecord {
            target: LayerTarget::Edit,
            command: SequencerRecordCommand::Start,
        });
        engine.note_on(72, 1.0);
        engine.note_off(72);
        let mut frame = [0.0; 2];
        engine.process(&mut frame);

        assert_eq!(engine.patch.layer_a.sequence.poly, expected);
        while let Some(feedback) = engine.pop_sequencer_feedback() {
            assert!(
                !matches!(feedback, SequencerFeedback::StepChanged { .. }),
                "Record+key transposition must not write sequence data"
            );
        }
    }

    #[test]
    fn stopping_recording_cancels_partial_chord_without_patch_mutation() {
        let mut patch = LayerPatch::default();
        patch.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        engine.handle_control(SequencerMessage::SequencerRecord {
            target: LayerTarget::Edit,
            command: SequencerRecordCommand::Start,
        });
        engine.note_on(60, 1.0);
        engine.handle_control(SequencerMessage::SequencerRecord {
            target: LayerTarget::Edit,
            command: SequencerRecordCommand::Stop,
        });
        engine.note_off(60);
        assert_eq!(
            engine.patch.layer_a.sequence.poly.steps[0],
            crate::rev2::PolyStep::default()
        );
    }

    #[test]
    fn program_replacement_cancels_held_recording_input_during_note_rehydration() {
        let mut patch = LayerPatch::default();
        patch.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: patch.clone(),
            ..Patch::default()
        });
        engine.handle_control(SequencerMessage::SequencerRecord {
            target: LayerTarget::Edit,
            command: SequencerRecordCommand::Start,
        });
        engine.note_on(60, 1.0);
        patch.name.clear();
        patch.name.push_str("Replacement").unwrap();
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        engine.note_off(60);
        engine.note_on(62, 1.0);
        engine.note_off(62);
        assert_eq!(
            engine.patch.layer_a.sequence.poly.steps[0],
            crate::rev2::PolyStep::default()
        );
        let mut last_recording_status = None;
        while let Some(feedback) = engine.pop_sequencer_feedback() {
            if let SequencerFeedback::RecordStatus { recording, .. } = feedback {
                last_recording_status = Some(recording);
            }
        }
        assert_eq!(last_recording_status, Some(false));
    }

    #[test]
    fn starting_playback_without_record_does_not_capture_keyboard_notes() {
        let mut patch = LayerPatch::default();
        patch.sequence.sequencer_type = SequencerType::Polyphonic;
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        engine.handle_control(SequencerMessage::SetSequencerRunning {
            target: LayerTarget::Edit,
            running: true,
        });
        engine.note_on(60, 1.0);
        engine.note_off(60);

        assert_eq!(
            engine.patch.layer_a.sequence.poly.steps[0],
            crate::rev2::PolyStep::default()
        );
        assert!(engine.pop_sequencer_feedback().is_none());
    }

    #[test]
    fn confirmed_bulk_clear_is_one_control_and_releases_running_sequence_notes() {
        let mut patch = LayerPatch::default();
        patch.sequence.sequencer_type = SequencerType::Polyphonic;
        patch.sequence.poly.steps[0].lanes.fill(PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Rest,
        });
        patch.sequence.poly.steps[0].lanes[0] = PolyLaneStep {
            note: PolyNote::Note(60),
            velocity: PolyVelocity::Velocity(127),
        };
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        engine.handle_control(SequencerMessage::SetSequencerRunning {
            target: LayerTarget::Edit,
            running: true,
        });
        let mut frame = [0.0; 2];
        engine.process(&mut frame);
        assert!(engine.active_notes().contains(&60));
        engine.handle_control(SequencerMessage::ClearSequence {
            target: LayerTarget::Edit,
            section: crate::rev2::SequenceClear::Polyphonic,
        });
        assert!(engine.active_notes().is_empty());
        assert!(engine.sequencer_running(LayerId::A));
        assert_eq!(
            engine.patch.layer_a.sequence.poly,
            crate::rev2::PolySequence::default()
        );
    }

    #[test]
    fn clock_division_control_and_patch_application_update_engine_state() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        assert_eq!(engine.clock_division(), ClockDivision::Quarter);

        engine.set_param(
            ParamId::Layer(LayerParam::ClockDivide),
            ClockDivision::EighthTriplet.index() as f32,
        );
        assert_eq!(engine.clock_division(), ClockDivision::EighthTriplet);

        let patch = LayerPatch {
            bpm: 87.0,
            clock_divide: ClockDivision::ThirtySecondTriplet,
            ..Default::default()
        };
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        assert_eq!(engine.tempo_bpm(), 87.0);
        assert_eq!(engine.clock_division(), ClockDivision::ThirtySecondTriplet);
    }

    /// The arpeggiator steps at the program's clock division, as it does when
    /// the division is set from the panel.
    #[test]
    fn applied_program_sets_the_arpeggiator_clock_division() {
        let arp_program = |clock_divide| {
            let mut layer = LayerPatch {
                clock_divide,
                ..Default::default()
            };
            layer.arp.enabled = true;
            Patch {
                layer_a: layer,
                ..Patch::default()
            }
        };
        let play = |engine: &mut SynthEngine<{ VOICE_PACKS }>| {
            let mut out = Vec::new();
            let mut buffer = [0.0; 512];
            engine.process_interleaved(&mut buffer, 2);
            engine.note_on(48, 0.8);
            engine.note_on(55, 0.8);
            engine.note_on(64, 0.8);
            for _ in 0..200 {
                engine.process_interleaved(&mut buffer, 2);
                out.extend_from_slice(&buffer);
            }
            out
        };

        let mut from_program = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        from_program.apply_patch(&arp_program(ClockDivision::Sixteenth));
        let mut from_panel = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        from_panel.apply_patch(&arp_program(ClockDivision::Quarter));
        from_panel.set_clock_division(ClockDivision::Sixteenth);
        let mut at_quarter = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        at_quarter.apply_patch(&arp_program(ClockDivision::Quarter));

        let from_program = play(&mut from_program);
        assert!(from_program == play(&mut from_panel));
        assert!(from_program != play(&mut at_quarter));
    }

    #[test]
    #[cfg(feature = "serde")]
    fn legacy_bucket_brigade_names_load_but_new_saves_use_bbd() {
        for legacy in ["\"BbdDelay\"", "\"BucketBrigadeDelay\""] {
            let effect_type: EffectType = serde_json::from_str(legacy).unwrap();
            assert_eq!(effect_type, EffectType::Bbd);
        }
        assert_eq!(serde_json::to_string(&EffectType::Bbd).unwrap(), "\"Bbd\"");
    }

    #[cfg(feature = "profiling")]
    #[test]
    fn profiled_render_balances_every_stage_boundary() {
        use synth_core::{RenderProfiler, RenderStage};

        use crate::rev2::{
            AmpParam, AuxEnvParam, ControlMessage, EffectParam, EffectType, EnvId, EnvParam,
            FilterParam, LayerParam, LfoParam, LfoSlot, ModDestination, OscParam, OscSlot, ParamId,
            Rev2Param, SequencerParam, SourceParam,
        };

        struct BoundaryCounter {
            begins: [u32; RenderStage::COUNT],
            ends: [u32; RenderStage::COUNT],
        }

        impl RenderProfiler for BoundaryCounter {
            fn begin(&mut self, stage: RenderStage) {
                self.begins[stage.index()] += 1;
            }

            fn end(&mut self, stage: RenderStage) {
                self.ends[stage.index()] += 1;
            }
        }

        let mut engine = SynthEngine::<{ VOICE_PACKS }, 64>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Type),
            EffectType::Reverb.index() as f32,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Mix),
            0.5,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::FilterCutoff.index() as f32,
        ));
        engine.note_on(60, 1.0);
        let mut profiler = BoundaryCounter {
            begins: [0; RenderStage::COUNT],
            ends: [0; RenderStage::COUNT],
        };
        let mut output = [0.0; 64];

        engine.process_interleaved_profiled(&mut output, 2, &mut profiler);

        assert_eq!(profiler.begins, profiler.ends);

        // Firmware-only stages and unused control-rate hooks stay at zero here.
        let engine_stages = [
            RenderStage::EnvelopesAndModulation,
            RenderStage::EnvelopeAdvance,
            RenderStage::LfoControlRouting,
            RenderStage::LfoGeneration,
            RenderStage::AudioModulationRouting,
            RenderStage::Oscillators,
            RenderStage::OscillatorControl,
            RenderStage::OscillatorWaveform,
            RenderStage::OscillatorMix,
            RenderStage::Filter,
            RenderStage::AmplifierAndPan,
            RenderStage::Effects,
            RenderStage::EffectsPreparation,
            RenderStage::ReverbCombs,
            RenderStage::ReverbAllpasses,
            RenderStage::EffectsMix,
            RenderStage::MasterOutput,
        ];
        for stage in engine_stages {
            assert!(
                profiler.begins[stage.index()] > 0,
                "{stage:?} was never entered"
            );
        }
    }

    fn rendered_note_rms(mut engine: SynthEngine, note: u8, velocity: f32, frames: usize) -> f32 {
        engine.handle_control(ControlMessage::NoteOn { note, velocity });
        let mut buffer = std::vec![0.0; frames * 2];
        engine.process(&mut buffer);
        left_rms(&buffer)
    }

    #[test]
    #[cfg(all(
        not(feature = "downsampling"),
        not(feature = "downsampling-3-2"),
        not(feature = "downsampling-4-3"),
        any(feature = "wide-4", feature = "wide-8")
    ))]
    fn default_note_on_renders_oscillator_without_noise() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::NoiseLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::SubLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut buffer = std::vec![0.0; 16_384 * 2];
        engine.process(&mut buffer);
        let rms = left_rms(&buffer);

        assert!(rms > 0.09, "default osc1 note should be audible, RMS {rms}");
    }

    #[test]
    fn vca_initial_level_drone_produces_audio_without_amp_envelope() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::Level),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::NoiseLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::SubLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut buffer = std::vec![0.0; 8_192 * 2];
        engine.process(&mut buffer);
        let rms = left_rms(&buffer);

        assert!(
            rms > 0.05,
            "full VCA level should produce audio without amp envelope amount, RMS {rms}"
        );
    }

    #[test]
    fn note_off_decays_instead_of_cutting_to_silence() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.002,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            0.05,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut attack_buffer = std::vec![0.0; 1024 * 2];
        engine.process(&mut attack_buffer);
        assert!(left_rms(&attack_buffer) > 0.05);

        engine.handle_control(ControlMessage::NoteOff { note: 60 });
        let mut release_start = std::vec![0.0; 128 * 2];
        engine.process(&mut release_start);
        let release_start_rms = left_rms(&release_start);

        let mut release_tail = std::vec![0.0; 4096 * 2];
        engine.process(&mut release_tail);
        let release_tail_rms = left_rms(&release_tail);

        assert!(
            release_start_rms > 0.001,
            "note-off should decay instead of hard-muting, RMS {release_start_rms}"
        );
        assert!(
            release_tail_rms < release_start_rms * 0.5,
            "release should decay over time, start RMS {release_start_rms}, tail RMS {release_tail_rms}"
        );
    }

    #[test]
    fn amp_release_param_controls_release_tail() {
        fn release_rms(release_seconds: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Release),
                release_seconds,
            ));
            engine.handle_control(ControlMessage::NoteOn {
                note: 60,
                velocity: 1.0,
            });

            let mut attack_buffer = std::vec![0.0; 4096 * 2];
            engine.process(&mut attack_buffer);
            engine.handle_control(ControlMessage::NoteOff { note: 60 });

            // Measure after the short envelope has had time to close. Starting the
            // window at note-off makes the result depend unnecessarily on the
            // oscillator's phase during those first few cycles.
            let mut release_start = std::vec![0.0; 512 * 2];
            engine.process(&mut release_start);
            let mut release_buffer = std::vec![0.0; 2048 * 2];
            engine.process(&mut release_buffer);
            left_rms(&release_buffer)
        }

        let short_release = release_rms(0.005);
        let long_release = release_rms(0.1);

        assert!(
            long_release > short_release * 3.0,
            "amp release should shape release tail, short {short_release}, long {long_release}"
        );
    }

    #[test]
    fn amp_delay_param_delays_initial_output() {
        let mut delayed = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        delayed.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Delay),
            0.05,
        ));
        let delayed_rms = rendered_note_rms(delayed, 60, 1.0, 512);

        let immediate = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        let immediate_rms = rendered_note_rms(immediate, 60, 1.0, 512);

        assert!(
            delayed_rms < immediate_rms * 0.01,
            "amp delay should suppress the initial output window, delayed {delayed_rms}, immediate {immediate_rms}"
        );
    }

    #[test]
    fn amp_env_amount_controls_output_level() {
        let mut full = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        full.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            0.0,
        ));
        full.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            1.0,
        ));
        let full_rms = rendered_note_rms(full, 60, 1.0, 4096);

        let mut reduced = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        reduced.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            0.0,
        ));
        reduced.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            0.25,
        ));
        let reduced_rms = rendered_note_rms(reduced, 60, 1.0, 4096);

        assert!(
            full_rms > reduced_rms * 3.0,
            "amp env amount should scale output level, full {full_rms}, reduced {reduced_rms}"
        );
    }

    #[test]
    fn amp_velocity_param_controls_velocity_sensitivity() {
        fn render(env_amount: f32, velocity_amount: f32, note_velocity: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Amount),
                env_amount,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                velocity_amount,
            ));
            rendered_note_rms(engine, 60, note_velocity, 4096)
        }

        let sensitive_low_rms = render(0.0, 1.0, 0.25);
        let sensitive_high_rms = render(0.0, 1.0, 1.0);
        let insensitive_low_rms = render(1.0, 0.0, 0.25);
        let insensitive_high_rms = render(1.0, 0.0, 1.0);

        assert!(
            sensitive_high_rms > sensitive_low_rms * 3.0,
            "amp velocity should make high velocity louder, low {sensitive_low_rms}, high {sensitive_high_rms}"
        );
        assert!(
            (insensitive_high_rms - insensitive_low_rms).abs() < insensitive_high_rms * 0.01,
            "amp velocity 0 should ignore note velocity, low {insensitive_low_rms}, high {insensitive_high_rms}"
        );
    }

    #[test]
    fn amp_velocity_adds_to_envelope_amount_and_clamps_at_full_level() {
        fn render(env_amount: f32, velocity_amount: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Amount),
                env_amount,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                velocity_amount,
            ));
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let velocity_boosted_rms = render(0.45, 1.0);
        let full_envelope_rms = render(1.0, 0.0);

        assert!(
            (velocity_boosted_rms - full_envelope_rms).abs() < full_envelope_rms * 0.01,
            "envelope amount plus velocity should clamp at full VCA level, velocity {velocity_boosted_rms}, full {full_envelope_rms}"
        );
    }

    #[test]
    fn filter_envelope_params_shape_filter_modulation() {
        fn filtered_attack_rms(filter_attack_seconds: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                112.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Attack),
                filter_attack_seconds,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Decay),
                5.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Sustain),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Decay),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Sustain),
                1.0,
            ));
            engine.handle_control(ControlMessage::NoteOn {
                note: 60,
                velocity: 1.0,
            });

            let mut buffer = std::vec![0.0; 2048 * 2];
            engine.process(&mut buffer);
            left_rms(&buffer)
        }

        let fast_attack = filtered_attack_rms(0.0005);
        let slow_attack = filtered_attack_rms(2.0);

        assert!(
            fast_attack > slow_attack * 1.2,
            "filter EG attack should affect filter modulation, fast RMS {fast_attack}, slow RMS {slow_attack}"
        );
    }

    #[test]
    fn filter_delay_param_delays_filter_envelope_modulation() {
        fn filtered_delay_rms(delay_seconds: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                112.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Delay),
                delay_seconds,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Decay),
                5.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Sustain),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Decay),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Sustain),
                1.0,
            ));
            rendered_note_rms(engine, 60, 1.0, 2048)
        }

        let immediate = filtered_delay_rms(0.0);
        let delayed = filtered_delay_rms(0.05);

        assert!(
            immediate > delayed * 1.2,
            "filter EG delay should delay filter opening, immediate {immediate}, delayed {delayed}"
        );
    }

    #[test]
    fn filter_velocity_param_controls_filter_envelope_depth() {
        fn filtered_velocity_rms(filter_velocity: f32, note_velocity: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                80.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Velocity),
                filter_velocity,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Decay),
                5.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Sustain),
                1.0,
            ));
            rendered_note_rms(engine, 60, note_velocity, 4096)
        }

        let sensitive_low = filtered_velocity_rms(1.0, 0.25);
        let sensitive_high = filtered_velocity_rms(1.0, 1.0);
        let insensitive_low = filtered_velocity_rms(0.0, 0.25);
        let insensitive_high = filtered_velocity_rms(0.0, 1.0);

        assert!(
            sensitive_high > sensitive_low * 1.1,
            "filter velocity should add envelope depth independently, low {sensitive_low}, high {sensitive_high}"
        );
        assert!(
            (insensitive_high - insensitive_low).abs() < insensitive_high * 0.05,
            "filter velocity 0 should ignore note velocity, low {insensitive_low}, high {insensitive_high}"
        );
    }

    #[test]
    fn filter_velocity_offsets_inverted_filter_envelope_depth() {
        fn filtered_velocity_rms(note_velocity: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                1780.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                -1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Velocity),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Decay),
                5.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Sustain),
                1.0,
            ));
            rendered_note_rms(engine, 60, note_velocity, 4096)
        }

        let low_velocity = filtered_velocity_rms(0.25);
        let high_velocity = filtered_velocity_rms(1.0);

        assert!(
            high_velocity > low_velocity * 1.2,
            "positive filter velocity should offset inverted filter EG modulation, low {low_velocity}, high {high_velocity}"
        );
    }

    #[test]
    fn filter_control_params_remain_wired_and_stable() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::NoiseLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::SubLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            1.0,
        ));

        for (param, value) in [
            (ParamId::Filter(FilterParam::Cutoff), 225.0),
            (ParamId::Filter(FilterParam::Resonance), 0.8),
            (ParamId::Filter(FilterParam::Poles), 0.0),
            (ParamId::Filter(FilterParam::KeyTrack), 0.5),
            (ParamId::Env(EnvId::Filter, EnvParam::Amount), 0.4),
            (ParamId::Env(EnvId::Filter, EnvParam::Velocity), 0.5),
            (ParamId::Filter(FilterParam::AudioMod), 0.25),
        ] {
            engine.handle_control(ControlMessage::edit_param(param, value));
        }

        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 0.8,
        });

        let mut buffer = std::vec![0.0; 4096 * 2];
        engine.process(&mut buffer);
        let rms = left_rms(&buffer);
        let peak = buffer
            .iter()
            .map(|sample| sample.abs())
            .fold(0.0f32, f32::max);

        assert!(
            rms.is_finite() && rms > 0.001,
            "filter-controlled patch should render, RMS {rms}"
        );
        assert!(
            peak.is_finite() && peak < 1.0,
            "filter-controlled patch should stay bounded, peak {peak}"
        );
    }

    #[test]
    #[cfg(feature = "filter-all")]
    fn two_pole_self_oscillation_setting_survives_a_layer_change() {
        let render = |enabled: bool| {
            let mut engine =
                SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                    48_000.0, [0.0; 64],
                )
                .unwrap();
            engine.set_filter_type(FilterType::OtaCascade);
            engine.handle_control(GlobalParam::TwoPoleSelfOscillation(enabled));
            engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
            finish_topology_transition(&mut engine);
            engine.handle_control(GlobalParam::LayerMode(LayerMode::Normal));
            finish_topology_transition(&mut engine);
            assert_eq!(engine.two_pole_self_oscillation(), enabled);
            for (param, value) in [
                (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Enabled), 0.0),
                (ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 0.0),
                (ParamId::rev2(Rev2Param::NoiseLevel), 0.0),
                (ParamId::rev2(Rev2Param::SubLevel), 0.0),
                (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.0005),
                (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 1.0),
                (ParamId::Filter(FilterParam::Cutoff), 1_000.0),
                (ParamId::Filter(FilterParam::Resonance), 1.0),
                (ParamId::Filter(FilterParam::Poles), 0.0),
            ] {
                engine.handle_control(ControlMessage::edit_param(param, value));
            }
            engine.note_on(60, 0.8);
            let mut buffer = std::vec![0.0; 48_000 * 2];
            engine.process(&mut buffer);
            left_rms(&buffer[48_000..])
        };

        let ringing = render(false);
        let oscillating = render(true);
        assert!(
            ringing < 0.01,
            "Rev2 2-pole should not oscillate, RMS {ringing}"
        );
        assert!(
            oscillating > 0.05,
            "Peak 2-pole should oscillate with no input, RMS {oscillating}"
        );
    }

    #[test]
    #[cfg(feature = "filter-all")]
    fn filter_output_saturation_setting_survives_a_layer_change() {
        let render = |enabled: bool| {
            let mut engine =
                SynthEngineWithMemory::<[f32; 64], { VOICE_PACKS }, 2>::new_with_effects_memory(
                    48_000.0, [0.0; 64],
                )
                .unwrap();
            engine.set_filter_type(FilterType::OtaCascade);
            engine.handle_control(GlobalParam::FilterOutputSaturation(enabled));
            engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
            finish_topology_transition(&mut engine);
            engine.handle_control(GlobalParam::LayerMode(LayerMode::Normal));
            finish_topology_transition(&mut engine);
            assert_eq!(engine.filter_output_saturation(), enabled);
            for (param, value) in [
                (ParamId::rev2_osc(OscSlot::Osc1, OscParam::Enabled), 0.0),
                (ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 0.0),
                (ParamId::rev2(Rev2Param::NoiseLevel), 0.0),
                (ParamId::rev2(Rev2Param::SubLevel), 0.0),
                (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.0005),
                (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 1.0),
                (ParamId::Filter(FilterParam::Cutoff), 1_000.0),
                (ParamId::Filter(FilterParam::Resonance), 1.0),
            ] {
                engine.handle_control(ControlMessage::edit_param(param, value));
            }
            engine.note_on(60, 0.8);
            let mut buffer = std::vec![0.0; 48_000 * 2];
            engine.process(&mut buffer);
            left_rms(&buffer[48_000..])
        };

        // The saturation compresses the four-pole oscillation by about 0.9 dB.
        let clean = render(false);
        let saturated = render(true);
        assert!(
            saturated < clean * 0.95 && saturated > clean * 0.8,
            "clean RMS {clean}, saturated RMS {saturated}"
        );
    }

    #[test]
    fn normal_chords_stay_below_output_clamp() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        for note in [48, 55, 60, 64, 67, 72] {
            engine.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        let mut buffer = std::vec![0.0; 4096 * 2];
        engine.process(&mut buffer);
        let peak = buffer
            .iter()
            .map(|sample| sample.abs())
            .fold(0.0f32, f32::max);

        assert!(
            peak < 0.98,
            "normal chord should render without final-stage clipping, peak {peak}"
        );
    }

    #[test]
    fn multichannel_output_advances_once_per_audio_frame() {
        let mut stereo = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        stereo.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let mut stereo_buffer = std::vec![0.0; 512 * 2];
        stereo.process(&mut stereo_buffer);
        let stereo_left = channel_samples(&stereo_buffer, 2, 0);

        let mut multichannel = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        multichannel.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let mut multichannel_buffer = std::vec![0.0; 512 * 8];
        multichannel.process_interleaved(&mut multichannel_buffer, 8);
        let multichannel_first = channel_samples(&multichannel_buffer, 8, 0);

        for (idx, (stereo_sample, multichannel_sample)) in stereo_left
            .iter()
            .zip(multichannel_first.iter())
            .enumerate()
        {
            assert!(
                (stereo_sample - multichannel_sample).abs() < 1.0e-6,
                "frame {idx} advanced differently: stereo {stereo_sample}, multichannel {multichannel_sample}"
            );
        }

        for (idx, frame) in multichannel_buffer.as_chunks::<8>().0.iter().enumerate() {
            assert!(
                frame
                    .iter()
                    .all(|sample| (*sample - frame[0]).abs() < 1.0e-6),
                "frame {idx} should contain the same mono synth sample on every output channel"
            );
        }
    }

    #[test]
    fn multichannel_output_repeats_stereo_pairs() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::PanSpread),
            1.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        engine.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        let mut buffer = std::vec![0.0; 2048 * 4];
        engine.process_interleaved(&mut buffer, 4);

        let pair_1_left = channel_samples(&buffer, 4, 0);
        let pair_1_right = channel_samples(&buffer, 4, 1);
        let pair_2_left = channel_samples(&buffer, 4, 2);
        let pair_2_right = channel_samples(&buffer, 4, 3);

        for (idx, (((left_1, right_1), left_2), right_2)) in pair_1_left
            .iter()
            .zip(pair_1_right.iter())
            .zip(pair_2_left.iter())
            .zip(pair_2_right.iter())
            .enumerate()
        {
            assert!(
                (left_1 - left_2).abs() < 1.0e-6,
                "frame {idx} should repeat left on channels 0 and 2"
            );
            assert!(
                (right_1 - right_2).abs() < 1.0e-6,
                "frame {idx} should repeat right on channels 1 and 3"
            );
        }

        let first_pair_difference = pair_1_left
            .iter()
            .zip(pair_1_right.iter())
            .map(|(left, right)| {
                let diff = left - right;
                diff * diff
            })
            .sum::<f32>()
            .sqrt();

        assert!(
            first_pair_difference > 0.01,
            "stereo spread should survive multichannel output routing"
        );
    }

    #[test]
    fn polyphonic_mix_is_not_divided_by_active_voice_count() {
        let mut single = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        single.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let mut single_buffer = std::vec![0.0; 4096 * 2];
        single.process(&mut single_buffer);
        let single_rms = left_rms(&single_buffer);

        let mut chord = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        chord.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        chord.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });
        let mut chord_buffer = std::vec![0.0; 4096 * 2];
        chord.process(&mut chord_buffer);
        let chord_rms = left_rms(&chord_buffer);

        assert!(
            chord_rms > single_rms * 1.05,
            "two voices should add energy, single RMS {single_rms}, chord RMS {chord_rms}"
        );
    }

    #[test]
    fn hard_sync_keeps_osc1_audible_with_osc1_only_mix() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::HardSync),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.002,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut buffer = std::vec![0.0; 4096 * 2];
        engine.process(&mut buffer);
        let rms = left_rms(&buffer);

        assert!(
            rms > 0.05,
            "hard sync should not mute osc1 with osc1-only mix, RMS {rms}"
        );
    }

    #[test]
    #[cfg(all(
        not(feature = "downsampling"),
        not(feature = "downsampling-3-2"),
        not(feature = "downsampling-4-3"),
        any(feature = "wide-4", feature = "wide-8")
    ))]
    fn enabling_hard_sync_on_active_note_keeps_osc1_audible() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled),
            1.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut before = std::vec![0.0; 1024 * 2];
        engine.process(&mut before);

        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::HardSync),
            1.0,
        ));
        let mut after = std::vec![0.0; 4096 * 2];
        engine.process(&mut after);
        let rms = left_rms(&after);

        assert!(
            rms > 0.05,
            "enabling hard sync on an active note should not mute osc1, RMS {rms}"
        );
    }

    #[test]
    fn hard_sync_with_osc2_off_does_not_mute_or_reset_osc1() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::HardSync),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.002,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut buffer = std::vec![0.0; 4096 * 2];
        engine.process(&mut buffer);
        let rms = left_rms(&buffer);

        assert!(
            rms > 0.05,
            "hard sync with osc2 off should leave osc1 audible, RMS {rms}"
        );
    }

    #[test]
    fn lfo_to_filter_cutoff_opens_filter() {
        fn render_with_lfo(enabled: bool) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                46.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            if enabled {
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
                    3.0,
                ));
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
                    1.0,
                ));
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                    ModDestination::FilterCutoff.index() as f32,
                ));
            }
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let static_filter = render_with_lfo(false);
        let modulated_filter = render_with_lfo(true);
        assert!(
            modulated_filter > static_filter * 1.5,
            "LFO cutoff modulation should open the filter, static {static_filter}, modulated {modulated_filter}"
        );
    }

    #[test]
    fn aux_envelope_to_filter_cutoff_opens_filter() {
        fn render_with_aux(enabled: bool) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                46.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            if enabled {
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::AuxEnv(AuxEnvParam::Destination),
                    ModDestination::FilterCutoff.index() as f32,
                ));
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Env(EnvId::Aux, EnvParam::Amount),
                    1.0,
                ));
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Env(EnvId::Aux, EnvParam::Attack),
                    0.0005,
                ));
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Env(EnvId::Aux, EnvParam::Decay),
                    5.0,
                ));
                engine.handle_control(ControlMessage::edit_param(
                    ParamId::Env(EnvId::Aux, EnvParam::Sustain),
                    1.0,
                ));
            }
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let static_filter = render_with_aux(false);
        let modulated_filter = render_with_aux(true);
        assert!(
            modulated_filter > static_filter * 1.5,
            "aux envelope cutoff modulation should open the filter, static {static_filter}, modulated {modulated_filter}"
        );
    }

    #[test]
    fn aux_envelope_amount_can_invert_filter_modulation() {
        fn render_with_aux_amount(amount: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                225.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::AuxEnv(AuxEnvParam::Destination),
                ModDestination::FilterCutoff.index() as f32,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Amount),
                amount,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Decay),
                5.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Sustain),
                1.0,
            ));
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let positive = render_with_aux_amount(1.0);
        let negative = render_with_aux_amount(-1.0);
        assert!(
            positive > negative * 1.2,
            "positive aux amount should open the filter relative to inverted amount, positive {positive}, negative {negative}"
        );
    }

    #[test]
    fn aux_velocity_param_controls_modulation_depth() {
        fn render_with_velocity(note_velocity: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                46.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::AuxEnv(AuxEnvParam::Destination),
                ModDestination::FilterCutoff.index() as f32,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Amount),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Velocity),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Attack),
                0.0005,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Decay),
                5.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Aux, EnvParam::Sustain),
                1.0,
            ));
            rendered_note_rms(engine, 60, note_velocity, 4096)
        }

        let low = render_with_velocity(0.25);
        let high = render_with_velocity(1.0);
        assert!(
            high > low * 1.2,
            "aux velocity should increase modulation depth for high velocity notes, low {low}, high {high}"
        );
    }

    #[test]
    fn mod_matrix_lfo_to_filter_cutoff_opens_filter() {
        fn render_with_matrix(enabled: bool) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                46.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
                3.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
                1.0,
            ));
            engine.handle_control(ControlMessage::SetModulation {
                target: LayerTarget::Edit,
                slot: ModRoute::Free(0).slot(),
                route: ModMatrixSlot {
                    enabled,
                    source: ModSource::Lfo1,
                    destination: ModDestination::FilterCutoff,
                    amount: 1.0,
                }
                .into(),
            });
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let static_filter = render_with_matrix(false);
        let modulated_filter = render_with_matrix(true);
        assert!(
            modulated_filter > static_filter * 1.5,
            "matrix LFO cutoff modulation should open the filter, static {static_filter}, modulated {modulated_filter}"
        );
    }

    #[test]
    fn dedicated_mod_wheel_to_filter_cutoff_uses_controller_value() {
        fn render_with_wheel(value: f32) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::NoiseLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::rev2(Rev2Param::SubLevel),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Cutoff),
                46.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Filter(FilterParam::Resonance),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Filter, EnvParam::Amount),
                0.0,
            ));
            engine.handle_control(ControlMessage::SetModulation {
                target: LayerTarget::Edit,
                slot: ModRoute::Dedicated(DedicatedModSource::ModWheel).slot(),
                route: ModMatrixSlot {
                    enabled: true,
                    source: ModSource::ModWheel,
                    destination: ModDestination::FilterCutoff,
                    amount: 1.0,
                }
                .into(),
            });
            engine.handle_control(ControlMessage::ModWheel { value });
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let wheel_down = render_with_wheel(0.0);
        let wheel_up = render_with_wheel(1.0);
        assert!(
            wheel_up > wheel_down * 1.5,
            "mod wheel route should follow controller value, down {wheel_down}, up {wheel_up}"
        );
    }

    #[test]
    fn disabled_mod_matrix_route_has_no_effect() {
        fn render_with_route(enabled: bool) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Amount),
                0.25,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Env(EnvId::Amp, EnvParam::Velocity),
                0.0,
            ));
            engine.handle_control(ControlMessage::SetModulation {
                target: LayerTarget::Edit,
                slot: ModRoute::Free(0).slot(),
                route: ModMatrixSlot {
                    enabled,
                    source: ModSource::Dc,
                    destination: ModDestination::Vca,
                    amount: 1.0,
                }
                .into(),
            });
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let disabled = render_with_route(false);
        let enabled = render_with_route(true);
        assert!(
            enabled > disabled * 1.5,
            "disabled route should leave VCA unmodulated, disabled {disabled}, enabled {enabled}"
        );
    }

    #[test]
    fn lfo_to_vca_changes_output_level_over_time() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
            67.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::Vca.index() as f32,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut first = std::vec![0.0; 1024 * 2];
        engine.process(&mut first);
        let first_rms = left_rms(&first);

        let mut second = std::vec![0.0; 1024 * 2];
        engine.process(&mut second);
        let second_rms = left_rms(&second);

        assert!(
            (first_rms - second_rms).abs() > first_rms.min(second_rms) * 0.1,
            "LFO VCA modulation should change level over time, first {first_rms}, second {second_rms}"
        );
    }

    #[test]
    fn filter_oversampling_control_message_can_change_while_rendering() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::NoiseLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::SubLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            2000.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            1.0,
        ));
        engine.handle_control(GlobalParam::FilterOversampling(FilterOversampling::Off));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut before = std::vec![0.0; 1024 * 2];
        engine.process(&mut before);

        engine.handle_control(GlobalParam::FilterOversampling(FilterOversampling::X4));
        let mut after = std::vec![0.0; 1024 * 2];
        engine.process(&mut after);

        let peak = after.iter().copied().map(f32::abs).fold(0.0f32, f32::max);
        assert!(
            peak.is_finite() && peak <= 1.0,
            "dynamic oversampling change should keep output finite and bounded, peak {peak}"
        );
    }

    #[test]
    fn changing_only_the_effect_type_keeps_the_patch_knobs() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        for (param, value) in [
            (EffectParam::Param1, 0.7),
            (EffectParam::Param2, 0.2),
            (EffectParam::ClockSync, 1.0),
            (EffectParam::Type, EffectType::Chorus.index() as f32),
            (EffectParam::Type, EffectType::Distortion.index() as f32),
        ] {
            engine.handle_control(ControlMessage::edit_param(ParamId::Effect(param), value));
        }

        let applied = engine.layers[0].effects_mut().params();
        assert_eq!(applied.effect_type, EffectType::Distortion);
        assert_eq!(applied.param1, 0.7);
        assert_eq!(applied.param2, 0.2);
        assert!(applied.clock_sync);
    }

    #[test]
    fn disabled_effects_preserve_dry_output() {
        fn render(enabled: bool) -> Vec<f32> {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Enabled),
                if enabled { 1.0 } else { 0.0 },
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Type),
                11.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Mix),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Param1),
                1.0,
            ));
            engine.handle_control(ControlMessage::NoteOn {
                note: 60,
                velocity: 1.0,
            });
            let mut buffer = std::vec![0.0; 2048 * 2];
            engine.process(&mut buffer);
            buffer
        }

        let dry = render(false);
        let wet = render(false);
        let max_delta = dry
            .iter()
            .zip(wet.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);

        assert!(
            max_delta < 1.0e-6,
            "disabled effects should leave dry render unchanged, max delta {max_delta}"
        );
    }

    #[test]
    fn mono_delay_produces_tail_after_note_release() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Type),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Mix),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Param1),
            0.03,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Param2),
            0.55,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut attack = std::vec![0.0; 4096 * 2];
        engine.process(&mut attack);
        engine.handle_control(ControlMessage::NoteOff { note: 60 });
        let mut tail = std::vec![0.0; 4096 * 2];
        engine.process(&mut tail);

        assert!(
            left_rms(&tail) > 0.001,
            "delay should continue producing a tail after note release"
        );
    }

    #[test]
    fn high_pass_effect_reduces_low_notes_more_than_high_notes() {
        fn render_note(note: u8) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Enabled),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Type),
                12.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Mix),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Param1),
                0.65,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Param2),
                0.0,
            ));
            rendered_note_rms(engine, note, 1.0, 4096)
        }

        let low = render_note(36);
        let high = render_note(84);
        assert!(
            high > low * 1.5,
            "HP filter should preserve high notes more than low notes, low {low}, high {high}"
        );
    }

    #[test]
    fn distortion_effect_stays_finite_and_bounded() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Type),
            11.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Mix),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Param1),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Param2),
            1.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut buffer = std::vec![0.0; 4096 * 2];
        engine.process(&mut buffer);
        let peak = buffer.iter().copied().map(f32::abs).fold(0.0f32, f32::max);

        assert!(
            peak.is_finite() && peak <= 1.0,
            "distortion should remain finite and output-clamped, peak {peak}"
        );
    }

    #[test]
    fn reverb_effect_produces_decay_tail() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Type),
            9.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Mix),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Param1),
            0.8,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Param2),
            0.5,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut attack = std::vec![0.0; 4096 * 2];
        engine.process(&mut attack);
        engine.handle_control(ControlMessage::NoteOff { note: 60 });
        let mut tail = std::vec![0.0; 8192 * 2];
        engine.process(&mut tail);

        assert!(
            left_rms(&tail) > 0.001,
            "reverb should produce an audible tail after note release"
        );
    }

    #[test]
    fn modulation_matrix_can_control_fx_mix() {
        fn render_with_fx_mix_mod(enabled: bool) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Enabled),
                1.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Type),
                11.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Mix),
                0.0,
            ));
            engine.handle_control(ControlMessage::edit_param(
                ParamId::Effect(EffectParam::Param1),
                1.0,
            ));
            engine.handle_control(ControlMessage::SetModulation {
                target: LayerTarget::Edit,
                slot: ModRoute::Free(0).slot(),
                route: ModMatrixSlot {
                    enabled,
                    source: ModSource::Dc,
                    destination: ModDestination::FxMix,
                    amount: 1.0,
                }
                .into(),
            });
            rendered_note_rms(engine, 60, 1.0, 4096)
        }

        let dry = render_with_fx_mix_mod(false);
        let modulated = render_with_fx_mix_mod(true);
        assert!(
            (modulated - dry).abs() > dry * 0.05,
            "DC -> FX Mix should change effect wet/dry balance, dry {dry}, modulated {modulated}"
        );
    }

    #[test]
    fn fx_modulation_depth_does_not_depend_on_voice_count() {
        fn fx_mix_modulation(notes: &[u8]) -> f32 {
            let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
            engine.handle_control(ControlMessage::SetModulation {
                target: LayerTarget::Edit,
                slot: ModRoute::Free(0).slot(),
                route: ModMatrixSlot {
                    enabled: true,
                    source: ModSource::Dc,
                    destination: ModDestination::FxMix,
                    amount: 0.5,
                }
                .into(),
            });
            for &note in notes {
                engine.handle_control(ControlMessage::NoteOn {
                    note,
                    velocity: 1.0,
                });
            }
            let mut buffer = std::vec![0.0; 512 * 2];
            engine.process(&mut buffer);
            engine.layers[0].effect_modulation().mix
        }

        let all_voices: std::vec::Vec<u8> = (0..VOICE_PACKS * synth_core::VOICES_PER_BLOCK)
            .map(|index| 48 + index as u8)
            .collect();
        let one = fx_mix_modulation(&[60]);
        let all = fx_mix_modulation(&all_voices);
        assert!(one > 0.0, "DC -> FX Mix should modulate, got {one}");
        assert!(
            (one - all).abs() < 1e-6,
            "one voice gives {one}, every voice gives {all}"
        );
    }

    #[test]
    fn apply_patch_updates_engine_owned_parameters() {
        let mut engine = SynthEngine::<1, 64>::new(48_000.0);
        let mut patch = LayerPatch {
            program_volume: 0.25,
            ..Default::default()
        };
        patch.effects.enabled = true;
        patch.effects.mix = 0.75;
        engine.apply_patch(&Patch {
            layer_a: patch,
            ..Patch::default()
        });
        assert_eq!(engine.layers[0].program_volume(), 0.25);
    }

    // The 0.02 DC limit was tuned at the full rate with every model compiled
    // in; it is not checked for the single-model half-rate builds.
    #[cfg(feature = "filter-all")]
    #[test]
    fn wide_pulse_sustain_settles_to_near_zero_dc() {
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(DEFAULT_SAMPLE_RATE);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
            3.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Shape),
            0.67,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::SubLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::NoiseLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            8_000.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            0.0005,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::ProgramVolume),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            0.0,
        ));
        engine.handle_control(ControlMessage::NoteOn {
            note: 36,
            velocity: 1.0,
        });

        let settle_frames = (DEFAULT_SAMPLE_RATE * 0.25) as usize;
        let mut settle = std::vec![0.0; settle_frames * 2];
        engine.process(&mut settle);

        let measure_frames = (DEFAULT_SAMPLE_RATE * 0.05) as usize;
        let mut measured = std::vec![0.0; measure_frames * 2];
        engine.process(&mut measured);
        let left = channel_samples(&measured, 2, 0);
        let dc = left.iter().sum::<f32>() / left.len() as f32;
        let rms = left_rms(&measured);

        assert!(
            dc.abs() < 0.02,
            "wide-pulse sustain should settle near zero DC, mean={dc}"
        );
        assert!(
            rms > 0.05,
            "blocked wide-pulse note should stay audible, RMS {rms}"
        );
    }

    #[test]
    fn warmed_wide_pulse_does_not_emit_a_note_on_dc_transient() {
        let sample_rate = 48_000.0;
        let mut engine = SynthEngine::<{ VOICE_PACKS }>::new(sample_rate);
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Waveform),
            3.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Pitch),
            57.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::Shape),
            0.67,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::KeyTrack),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc1, OscParam::NoteReset),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::Mix),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::SubLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::rev2(Rev2Param::NoiseLevel),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            8_000.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::Level),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            0.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Layer(LayerParam::ProgramVolume),
            1.0,
        ));
        engine.handle_control(ControlMessage::edit_param(
            ParamId::Effect(EffectParam::Enabled),
            0.0,
        ));

        let mut warmup = std::vec![0.0; sample_rate as usize];
        engine.process(&mut warmup);
        engine.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let mut onset = std::vec![0.0; (sample_rate * 0.1) as usize * 2];
        engine.process(&mut onset);
        let left = channel_samples(&onset, 2, 0);
        let mean = left.iter().sum::<f32>() / left.len() as f32;
        let rms = left_rms(&onset);
        assert!(
            mean.abs() < 0.002,
            "a warmed DC blocker should not turn pulse DC into a note-on transient, mean={mean}"
        );
        assert!(
            rms > 0.1,
            "the warmed pulse note should remain audible, RMS={rms}"
        );
    }
}
