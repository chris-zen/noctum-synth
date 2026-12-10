//! The Rev2's effect section: one of thirteen algorithms per layer, a mix
//! control, two generic knobs whose meaning depends on the algorithm, and
//! clock sync for the delays.
//!
//! The signal processing is in [`synth_core::dsp::effects`]; this module maps
//! the panel's controls onto those blocks.

use core::ops::{Deref, DerefMut};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use synth_core::{
    dsp::{
        effects::{
            MonoFeedbackDelay, Reverb, ReverbSettings, RingModulator, Saturator,
            StereoFeedbackDelay, StereoFeedbackDelaySettings, StereoHighPass, StereoPhaser,
            StereoPhaserSettings, SweptDelay, SweptDelaySettings, crossfade,
        },
        parameter_smoother::{ParameterSmoother, smoothing_coefficient_euler_approx},
    },
    math::F32,
    profiling::{RenderContext, RenderStage},
    tempo::DEFAULT_TEMPO_BPM,
    tuning::midi_to_hz,
};

/// One-pole time constant that prevents LFO/key-sync steps from splicing effect output.
const EFFECT_MODULATION_SMOOTHING_SECONDS: f32 = 0.005;
const PHASER_HIGH_FEEDBACK: f32 = 0.82;
const PHASER_LOW_FEEDBACK: f32 = 0.35;
const PHASER_MST_FEEDBACK: f32 = 0.58;
const FLANGER_1_FEEDBACK: f32 = 0.72;
const FLANGER_2_FEEDBACK: f32 = 0.0;
const FLANGER_CENTRE_MS: f32 = 3.0;
const FLANGER_MIN_DEPTH_MS: f32 = 0.2;
/// Keeps the sweep bottom at 0.1 ms: a deeper sweep would cross zero delay and
/// sit at the one-sample minimum for part of every cycle.
const FLANGER_DEPTH_RANGE_MS: f32 = 2.7;
const STEREO_DELAY_SATURATION_DRIVE: f32 = 1.4;
const DDL_STEREO_FEEDBACK_SCALE: f32 = 0.85;
const BUCKET_BRIGADE_FEEDBACK_SCALE: f32 = 0.78;
const BUCKET_BRIGADE_DAMPING: f32 = 0.12;

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectType {
    DelayMono,
    DdlStereo,
    #[cfg_attr(feature = "serde", serde(alias = "BbdDelay"))]
    BucketBrigadeDelay,
    Chorus,
    PhaserHigh,
    PhaserLow,
    PhaserMst,
    Flanger1,
    Flanger2,
    Reverb,
    RingMod,
    Distortion,
    HighPassFilter,
}

impl EffectType {
    pub const ALL: [Self; 13] = [
        Self::DelayMono,
        Self::DdlStereo,
        Self::BucketBrigadeDelay,
        Self::Chorus,
        Self::PhaserHigh,
        Self::PhaserLow,
        Self::PhaserMst,
        Self::Flanger1,
        Self::Flanger2,
        Self::Reverb,
        Self::RingMod,
        Self::Distortion,
        Self::HighPassFilter,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::DelayMono)
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|effect| *effect == self)
            .unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DelayMono => "Delay Mono",
            Self::DdlStereo => "DDL Stereo",
            Self::BucketBrigadeDelay => "Bucket Brigade Delay",
            Self::Chorus => "Chorus",
            Self::PhaserHigh => "Phaser High",
            Self::PhaserLow => "Phaser Low",
            Self::PhaserMst => "Phaser Mst",
            Self::Flanger1 => "Flanger 1",
            Self::Flanger2 => "Flanger 2",
            Self::Reverb => "Reverb",
            Self::RingMod => "Ring Mod",
            Self::Distortion => "Distortion",
            Self::HighPassFilter => "HP Filter",
        }
    }

    pub fn is_delay(self) -> bool {
        matches!(
            self,
            Self::DelayMono | Self::DdlStereo | Self::BucketBrigadeDelay
        )
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy)]
pub struct EffectParams {
    pub enabled: bool,
    pub effect_type: EffectType,
    pub mix: f32,
    pub clock_sync: bool,
    pub param1: f32,
    pub param2: f32,
}

impl Default for EffectParams {
    fn default() -> Self {
        Self {
            enabled: false,
            effect_type: EffectType::DelayMono,
            mix: 0.0,
            clock_sync: false,
            param1: 0.25,
            param2: 0.25,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EffectModulation {
    /// Additive modulation applied to the wet/dry mix.
    pub mix: f32,
    /// Additive modulation applied to the selected effect's first parameter.
    pub param1: f32,
    /// Additive modulation applied to the selected effect's second parameter.
    pub param2: f32,
}

impl EffectModulation {
    pub fn add(&mut self, other: Self) {
        self.mix += other.mix;
        self.param1 += other.param1;
        self.param2 += other.param2;
    }

    pub fn scale(self, amount: f32) -> Self {
        Self {
            mix: self.mix * amount,
            param1: self.param1 * amount,
            param2: self.param2 * amount,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct EffectModulationSmoother {
    mix: ParameterSmoother,
    param1: ParameterSmoother,
    param2: ParameterSmoother,
}

impl EffectModulationSmoother {
    fn new(sample_rate: f32) -> Self {
        let coefficient =
            smoothing_coefficient_euler_approx(sample_rate, EFFECT_MODULATION_SMOOTHING_SECONDS);
        Self {
            mix: ParameterSmoother::with_coefficient(0.0, coefficient),
            param1: ParameterSmoother::with_coefficient(0.0, coefficient),
            param2: ParameterSmoother::with_coefficient(0.0, coefficient),
        }
    }

    fn next(&mut self, target: EffectModulation) -> EffectModulation {
        EffectModulation {
            mix: self.mix.next_toward(target.mix),
            param1: self.param1.next_toward(target.param1),
            param2: self.param2.next_toward(target.param2),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct RuntimeParams {
    clock_sync: bool,
    param1: f32,
    param2: f32,
}

impl Default for RuntimeParams {
    fn default() -> Self {
        let params = EffectParams::default();
        Self::from_patch(params)
    }
}

impl RuntimeParams {
    fn from_patch(params: EffectParams) -> Self {
        Self {
            clock_sync: params.clock_sync,
            param1: params.param1.clamp(0.0, 1.0),
            param2: params.param2.clamp(0.0, 1.0),
        }
    }
}

/// The selected algorithm's settings for one frame, after modulation.
#[derive(Clone, Copy)]
struct ProcessContext {
    sample_rate: f32,
    tempo_bpm: f32,
    param1: f32,
    param2: f32,
    clock_sync: bool,
    lowest_note: Option<u8>,
}

/// Allocation-free effects processor state.
///
/// Delay memory is supplied temporarily to [`EffectsState::next`], so this
/// state can live in an engine that owns and partitions the backing storage.
pub struct EffectsState {
    sample_rate: f32,
    tempo_bpm: f32,
    mix: f32,
    enabled: bool,
    selected: EffectType,
    modulation_smoother: EffectModulationSmoother,
    delay_mono: MonoDelay,
    ddl_stereo: StereoDelay,
    bucket_brigade_delay: StereoDelay,
    chorus: Chorus,
    phaser_high: Phaser,
    phaser_low: Phaser,
    phaser_mst: Phaser,
    flanger1: Flanger,
    flanger2: Flanger,
    reverb: ReverbEffect,
    ring_mod: RingMod,
    distortion: Distortion,
    high_pass: HighPass,
}

/// Owning convenience wrapper around [`EffectsState`] and its delay memory.
///
/// `Memory` uses ordinary slice access: a host can own an array or boxed slice,
/// while firmware can borrow memory initialized by its board support package.
pub struct EffectsWithMemory<Memory> {
    state: EffectsState,
    buffer: Memory,
}

/// Effects processor with inline, statically sized sample storage.
pub type Effects<const SAMPLES: usize> = EffectsWithMemory<[f32; SAMPLES]>;

impl<const SAMPLES: usize> EffectsWithMemory<[f32; SAMPLES]> {
    /// Creates an effects processor with an inline, statically sized buffer.
    pub fn new(sample_rate: f32) -> Self {
        // Construct the large inline array in place. Passing it through the
        // generic constructor creates an additional debug-build stack copy.
        Self {
            state: EffectsState::new(sample_rate),
            buffer: [0.0; SAMPLES],
        }
    }
}

impl<Memory> EffectsWithMemory<Memory>
where
    Memory: AsRef<[f32]> + AsMut<[f32]>,
{
    /// Creates an effects processor using `buffer` as its shared delay memory.
    pub fn new_with_memory(sample_rate: f32, mut buffer: Memory) -> Self {
        buffer.as_mut().fill(0.0);
        Self {
            state: EffectsState::new(sample_rate),
            buffer,
        }
    }

    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        modulation: EffectModulation,
        lowest_note: Option<u8>,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        self.state.next(
            left,
            right,
            self.buffer.as_mut(),
            modulation,
            lowest_note,
            ctx,
        )
    }
}

impl<Memory> Deref for EffectsWithMemory<Memory> {
    type Target = EffectsState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl<Memory> DerefMut for EffectsWithMemory<Memory> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl EffectsState {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(1.0),
            tempo_bpm: DEFAULT_TEMPO_BPM,
            mix: 0.0,
            enabled: false,
            selected: EffectType::DelayMono,
            modulation_smoother: EffectModulationSmoother::new(sample_rate),
            delay_mono: MonoDelay::default(),
            ddl_stereo: StereoDelay::new(DDL_STEREO_FEEDBACK_SCALE, None),
            bucket_brigade_delay: StereoDelay::new(
                BUCKET_BRIGADE_FEEDBACK_SCALE,
                Some(BUCKET_BRIGADE_DAMPING),
            ),
            chorus: Chorus::default(),
            phaser_high: Phaser::new(PHASER_HIGH_FEEDBACK),
            phaser_low: Phaser::new(PHASER_LOW_FEEDBACK),
            phaser_mst: Phaser::new(PHASER_MST_FEEDBACK),
            flanger1: Flanger::new(FLANGER_1_FEEDBACK),
            flanger2: Flanger::new(FLANGER_2_FEEDBACK),
            reverb: ReverbEffect::default(),
            ring_mod: RingMod::default(),
            distortion: Distortion::default(),
            high_pass: HighPass::default(),
        }
    }

    pub fn set_params(&mut self, params: EffectParams) {
        let changed = self.enabled != params.enabled || self.selected != params.effect_type;
        self.mix = params.mix.clamp(0.0, 1.0);
        self.enabled = params.enabled;
        self.selected = params.effect_type;
        *self.selected_params_mut() = RuntimeParams::from_patch(params);
        if changed {
            self.reset_selected_effect();
        }
    }

    pub fn params(&self) -> EffectParams {
        let params = self.selected_params();
        EffectParams {
            enabled: self.enabled,
            effect_type: self.selected,
            mix: self.mix,
            clock_sync: params.clock_sync,
            param1: params.param1,
            param2: params.param2,
        }
    }

    pub fn set_tempo_bpm(&mut self, tempo_bpm: f32) {
        self.tempo_bpm = tempo_bpm.clamp(30.0, 250.0);
    }

    pub fn tempo_bpm(&self) -> f32 {
        self.tempo_bpm
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.reset_selected_effect();
        }
    }

    pub fn set_type(&mut self, effect_type: EffectType) {
        if self.selected != effect_type {
            self.selected = effect_type;
            self.reset_selected_effect();
        }
    }

    pub fn set_mix(&mut self, mix: f32) {
        self.mix = mix.clamp(0.0, 1.0);
    }

    pub fn set_clock_sync(&mut self, clock_sync: bool) {
        self.selected_params_mut().clock_sync = clock_sync;
    }

    pub fn set_param1(&mut self, value: f32) {
        self.selected_params_mut().param1 = value.clamp(0.0, 1.0);
    }

    pub fn set_param2(&mut self, value: f32) {
        self.selected_params_mut().param2 = value.clamp(0.0, 1.0);
    }

    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        modulation: EffectModulation,
        lowest_note: Option<u8>,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        let modulation = self.modulation_smoother.next(modulation);
        if !self.enabled {
            return (left, right);
        }
        // Recursive effect state would keep a NaN or infinity forever, so a
        // single bad input sample is replaced with silence instead.
        let left = if left.is_finite() { left } else { 0.0 };
        let right = if right.is_finite() { right } else { 0.0 };

        synth_core::profiler_begin!(ctx, RenderStage::EffectsPreparation);
        let params = self.selected_params();
        let mix = (self.mix + modulation.mix).clamp(0.0, 1.0);
        let context = ProcessContext {
            sample_rate: self.sample_rate,
            tempo_bpm: self.tempo_bpm,
            param1: (params.param1 + modulation.param1).clamp(0.0, 1.0),
            param2: (params.param2 + modulation.param2).clamp(0.0, 1.0),
            clock_sync: params.clock_sync,
            lowest_note,
        };
        synth_core::profiler_end!(ctx, RenderStage::EffectsPreparation);

        let wet = match self.selected {
            EffectType::DelayMono => self.delay_mono.next(left, right, buffer, context),
            EffectType::DdlStereo => self.ddl_stereo.next(left, right, buffer, context),
            EffectType::BucketBrigadeDelay => {
                self.bucket_brigade_delay.next(left, right, buffer, context)
            }
            EffectType::Chorus => self.chorus.next(left, right, buffer, context),
            EffectType::PhaserHigh => Some(self.phaser_high.next(left, right, context)),
            EffectType::PhaserLow => Some(self.phaser_low.next(left, right, context)),
            EffectType::PhaserMst => Some(self.phaser_mst.next(left, right, context)),
            EffectType::Flanger1 => self.flanger1.next(left, right, buffer, context),
            EffectType::Flanger2 => self.flanger2.next(left, right, buffer, context),
            EffectType::Reverb => self.reverb.next(left, right, buffer, context, ctx),
            EffectType::RingMod => Some(self.ring_mod.next(left, right, context)),
            EffectType::Distortion => Some(self.distortion.next(left, right, context)),
            EffectType::HighPassFilter => Some(self.high_pass.next(left, right, context)),
        };

        let Some((wet_left, wet_right)) = wet else {
            return (left, right);
        };
        synth_core::profiler_begin!(ctx, RenderStage::EffectsMix);
        let output = (
            crossfade(left, wet_left, mix),
            crossfade(right, wet_right, mix),
        );
        synth_core::profiler_end!(ctx, RenderStage::EffectsMix);
        output
    }

    /// Reset only compact algorithm state. Delay-line validity tracking makes
    /// old samples in the shared buffer unreachable without an O(buffer)
    /// memory clear on the real-time thread.
    fn reset_selected_effect(&mut self) {
        match self.selected {
            EffectType::DelayMono => self.delay_mono.delay.clear(),
            EffectType::DdlStereo => self.ddl_stereo.delay.clear(),
            EffectType::BucketBrigadeDelay => self.bucket_brigade_delay.delay.clear(),
            EffectType::Chorus => self.chorus.delay.clear(),
            EffectType::PhaserHigh => self.phaser_high.phaser.clear(),
            EffectType::PhaserLow => self.phaser_low.phaser.clear(),
            EffectType::PhaserMst => self.phaser_mst.phaser.clear(),
            EffectType::Flanger1 => self.flanger1.delay.clear(),
            EffectType::Flanger2 => self.flanger2.delay.clear(),
            EffectType::Reverb => self.reverb.reverb.clear(),
            EffectType::RingMod => self.ring_mod.modulator.clear(),
            EffectType::Distortion => self.distortion.saturator.clear(),
            EffectType::HighPassFilter => self.high_pass.filter.clear(),
        }
    }

    fn selected_params(&self) -> RuntimeParams {
        match self.selected {
            EffectType::DelayMono => self.delay_mono.params,
            EffectType::DdlStereo => self.ddl_stereo.params,
            EffectType::BucketBrigadeDelay => self.bucket_brigade_delay.params,
            EffectType::Chorus => self.chorus.params,
            EffectType::PhaserHigh => self.phaser_high.params,
            EffectType::PhaserLow => self.phaser_low.params,
            EffectType::PhaserMst => self.phaser_mst.params,
            EffectType::Flanger1 => self.flanger1.params,
            EffectType::Flanger2 => self.flanger2.params,
            EffectType::Reverb => self.reverb.params,
            EffectType::RingMod => self.ring_mod.params,
            EffectType::Distortion => self.distortion.params,
            EffectType::HighPassFilter => self.high_pass.params,
        }
    }

    fn selected_params_mut(&mut self) -> &mut RuntimeParams {
        match self.selected {
            EffectType::DelayMono => &mut self.delay_mono.params,
            EffectType::DdlStereo => &mut self.ddl_stereo.params,
            EffectType::BucketBrigadeDelay => &mut self.bucket_brigade_delay.params,
            EffectType::Chorus => &mut self.chorus.params,
            EffectType::PhaserHigh => &mut self.phaser_high.params,
            EffectType::PhaserLow => &mut self.phaser_low.params,
            EffectType::PhaserMst => &mut self.phaser_mst.params,
            EffectType::Flanger1 => &mut self.flanger1.params,
            EffectType::Flanger2 => &mut self.flanger2.params,
            EffectType::Reverb => &mut self.reverb.params,
            EffectType::RingMod => &mut self.ring_mod.params,
            EffectType::Distortion => &mut self.distortion.params,
            EffectType::HighPassFilter => &mut self.high_pass.params,
        }
    }
}

/// Delay Mono: parameter 1 is the delay time, or a beat division when clock
/// sync is on; parameter 2 is the feedback.
#[derive(Default)]
struct MonoDelay {
    params: RuntimeParams,
    delay: MonoFeedbackDelay,
}

impl MonoDelay {
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        context: ProcessContext,
    ) -> Option<(f32, f32)> {
        let delay_samples = delay_seconds(context) * context.sample_rate;
        let feedback = context.param2 * 0.85;
        self.delay.next(
            left,
            right,
            buffer,
            delay_samples,
            feedback,
            context.sample_rate,
        )
    }
}

/// DDL Stereo, and with damping the Bucket Brigade Delay: parameter 1 is the
/// delay time, or a beat division when clock sync is on; parameter 2 is the
/// feedback. The bucket-brigade variant darkens each repeat, approximating
/// the bandwidth loss of an analogue bucket-brigade circuit.
struct StereoDelay {
    params: RuntimeParams,
    delay: StereoFeedbackDelay,
    feedback_scale: f32,
    damping: Option<f32>,
}

impl StereoDelay {
    fn new(feedback_scale: f32, damping: Option<f32>) -> Self {
        Self {
            params: RuntimeParams::default(),
            delay: StereoFeedbackDelay::default(),
            feedback_scale,
            damping,
        }
    }

    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        context: ProcessContext,
    ) -> Option<(f32, f32)> {
        let settings = StereoFeedbackDelaySettings {
            delay_samples: delay_seconds(context) * context.sample_rate,
            feedback: context.param2 * self.feedback_scale,
            saturation_drive: STEREO_DELAY_SATURATION_DRIVE,
            damping: self.damping,
        };
        self.delay
            .next(left, right, buffer, settings, context.sample_rate)
    }
}

/// Chorus: parameter 1 is the sweep rate and parameter 2 the sweep depth. The
/// right channel's sweep is a quarter cycle behind the left's.
#[derive(Default)]
struct Chorus {
    params: RuntimeParams,
    delay: SweptDelay,
}

impl Chorus {
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        context: ProcessContext,
    ) -> Option<(f32, f32)> {
        let settings = SweptDelaySettings {
            rate_hz: 0.05 + context.param1 * 7.5,
            centre_ms: 18.0,
            depth_ms: 1.0 + context.param2 * 12.0,
            right_phase_offset: 0.25,
            feedback: None,
        };
        self.delay
            .next(left, right, buffer, settings, context.sample_rate)
    }
}

/// Flanger 1 and 2: parameter 1 is the sweep rate and parameter 2 the sweep
/// depth; the two differ in their fixed feedback. The right channel's sweep
/// is half a cycle behind the left's.
struct Flanger {
    params: RuntimeParams,
    delay: SweptDelay,
    feedback: f32,
}

impl Flanger {
    fn new(feedback: f32) -> Self {
        Self {
            params: RuntimeParams::default(),
            delay: SweptDelay::default(),
            feedback,
        }
    }

    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        context: ProcessContext,
    ) -> Option<(f32, f32)> {
        let settings = SweptDelaySettings {
            rate_hz: 0.03 + context.param1 * 4.0,
            centre_ms: FLANGER_CENTRE_MS,
            depth_ms: FLANGER_MIN_DEPTH_MS + context.param2 * FLANGER_DEPTH_RANGE_MS,
            right_phase_offset: 0.5,
            feedback: Some(self.feedback),
        };
        let (wet_left, wet_right) =
            self.delay
                .next(left, right, buffer, settings, context.sample_rate)?;
        Some((left + wet_left, right + wet_right))
    }
}

/// Phaser High, Low and Mst: parameter 1 is the sweep rate and parameter 2
/// the sweep depth; the three differ in their fixed feedback.
struct Phaser {
    params: RuntimeParams,
    phaser: StereoPhaser,
    feedback: f32,
}

impl Phaser {
    fn new(feedback: f32) -> Self {
        Self {
            params: RuntimeParams::default(),
            phaser: StereoPhaser::default(),
            feedback,
        }
    }

    fn next(&mut self, left: f32, right: f32, context: ProcessContext) -> (f32, f32) {
        let settings = StereoPhaserSettings {
            rate_hz: 0.03 + context.param1 * 5.5,
            depth: context.param2,
            min_coefficient: 0.12,
            coefficient_range: 0.72,
            feedback: self.feedback,
        };
        self.phaser.next(left, right, settings, context.sample_rate)
    }
}

/// Reverb: parameter 1 is the decay and parameter 2 the damping.
#[derive(Default)]
struct ReverbEffect {
    params: RuntimeParams,
    reverb: Reverb,
}

impl ReverbEffect {
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        context: ProcessContext,
        ctx: &mut RenderContext<'_>,
    ) -> Option<(f32, f32)> {
        let settings = ReverbSettings {
            feedback: 0.70 + context.param1 * 0.24,
            damping: 0.08 + context.param2 * 0.34,
        };
        self.reverb
            .next(left, right, buffer, settings, context.sample_rate, ctx)
    }
}

/// Ring Mod: parameter 1 is the carrier frequency. Below its midpoint
/// parameter 2 leaves the carrier free-running (20 Hz to 2 kHz); above it the
/// carrier tracks the layer's lowest note at 0.25 to 4.25 times its pitch.
#[derive(Default)]
struct RingMod {
    params: RuntimeParams,
    modulator: RingModulator,
    tracked_note: Option<u8>,
    tracked_frequency_hz: f32,
}

impl RingMod {
    fn next(&mut self, left: f32, right: f32, context: ProcessContext) -> (f32, f32) {
        let frequency = if context.param2 >= 0.5 {
            if self.tracked_note != context.lowest_note || self.tracked_frequency_hz == 0.0 {
                self.tracked_note = context.lowest_note;
                self.tracked_frequency_hz = context.lowest_note.map(midi_to_hz).unwrap_or(110.0);
            }
            // High notes times the ratio can pass Nyquist, where the carrier
            // would fold back to an unrelated frequency.
            (self.tracked_frequency_hz * (0.25 + context.param1 * 4.0))
                .min(context.sample_rate * 0.45)
        } else {
            20.0 + context.param1 * 1980.0
        };
        self.modulator
            .next(left, right, frequency, context.sample_rate)
    }
}

/// Distortion: parameter 1 is the drive and parameter 2 the tone.
#[derive(Default)]
struct Distortion {
    params: RuntimeParams,
    saturator: Saturator,
}

impl Distortion {
    fn next(&mut self, left: f32, right: f32, context: ProcessContext) -> (f32, f32) {
        let drive = 1.0 + context.param1 * 40.0;
        let tone = 0.03 + context.param2 * 0.55;
        self.saturator.next(left, right, drive, tone)
    }
}

/// HP Filter: parameter 1 sets the cutoff on a logarithmic 20 Hz to 12 kHz
/// curve, and parameter 2 an output gain of 1 to 1.75.
#[derive(Default)]
struct HighPass {
    params: RuntimeParams,
    filter: StereoHighPass,
    cutoff_param_bits: u32,
    cutoff_hz: f32,
}

impl HighPass {
    fn next(&mut self, left: f32, right: f32, context: ProcessContext) -> (f32, f32) {
        // The curve needs a power function, so it is evaluated only when the
        // knob moves.
        if self.cutoff_hz == 0.0 || self.cutoff_param_bits != context.param1.to_bits() {
            self.cutoff_param_bits = context.param1.to_bits();
            self.cutoff_hz = high_pass_cutoff(context.param1);
        }
        let output_gain = 1.0 + context.param2 * 0.75;
        self.filter.next(
            left,
            right,
            self.cutoff_hz,
            output_gain,
            context.sample_rate,
        )
    }
}

#[cfg(target_arch = "arm")]
#[inline(always)]
fn high_pass_cutoff(param: f32) -> f32 {
    const LOG2_600: f32 = 9.228_819;
    20.0 * F32(LOG2_600 * param).exp2().as_f32()
}

#[cfg(not(target_arch = "arm"))]
#[inline(always)]
fn high_pass_cutoff(param: f32) -> f32 {
    20.0 * F32(600.0).powf(F32(param)).as_f32()
}

/// The delay time in seconds: 1 ms to 1 s, or with clock sync one of eleven
/// beat divisions at the layer tempo.
fn delay_seconds(context: ProcessContext) -> f32 {
    if context.clock_sync {
        let index = F32(context.param1 * 10.0).round().as_f32() as usize;
        let beats = [
            4.0,
            3.0,
            2.0,
            1.5,
            1.0,
            4.0 / 3.0,
            0.75,
            0.5,
            1.0 / 3.0,
            0.375,
            0.25,
        ][index.min(10)];
        let mut seconds = beats * 60.0 / context.tempo_bpm.max(1.0);
        // Delay memory holds about one second. Halving keeps the division's
        // character (straight, dotted or triplet) and stays on the beat grid.
        while seconds > 1.0 {
            seconds *= 0.5;
        }
        seconds
    } else {
        0.001 + context.param1 * 0.999
    }
}

#[cfg(test)]
mod tests {
    use synth_core::{DEFAULT_SAMPLE_RATE, DEFAULT_TEMPO_BPM};

    use crate::rev2::effects::{
        EffectModulation, EffectParams, EffectType, Effects, EffectsState, EffectsWithMemory,
    };

    use super::EffectModulationSmoother;

    extern crate std;

    type TestEffects = Effects<48_000>;

    #[test]
    fn caller_provided_storage_matches_inline_storage() {
        let mut borrowed_memory = [0.0; 128];
        let mut state_memory = [0.0; 128];
        let mut inline = Effects::<128>::new(DEFAULT_SAMPLE_RATE);
        let mut borrowed =
            EffectsWithMemory::new_with_memory(DEFAULT_SAMPLE_RATE, borrowed_memory.as_mut_slice());
        let mut state = EffectsState::new(DEFAULT_SAMPLE_RATE);

        for effect in [
            &mut inline as &mut dyn EffectSetup,
            &mut borrowed as &mut dyn EffectSetup,
            &mut state as &mut dyn EffectSetup,
        ] {
            effect.configure_delay();
        }

        let mut ctx = synth_core::create_render_context!();
        for frame in 0..256 {
            let input = if frame == 0 { (0.5, -0.25) } else { (0.0, 0.0) };
            let expected = inline.next(
                input.0,
                input.1,
                EffectModulation::default(),
                None,
                &mut ctx,
            );
            assert_eq!(
                expected,
                borrowed.next(
                    input.0,
                    input.1,
                    EffectModulation::default(),
                    None,
                    &mut ctx
                ),
            );
            assert_eq!(
                expected,
                state.next(
                    input.0,
                    input.1,
                    &mut state_memory,
                    EffectModulation::default(),
                    None,
                    &mut ctx,
                ),
            );
        }
    }

    trait EffectSetup {
        fn configure_delay(&mut self);
    }

    impl<Memory> EffectSetup for EffectsWithMemory<Memory>
    where
        Memory: AsRef<[f32]> + AsMut<[f32]>,
    {
        fn configure_delay(&mut self) {
            self.set_enabled(true);
            self.set_type(EffectType::DelayMono);
            self.set_mix(0.7);
            self.set_param1(0.2);
            self.set_param2(0.3);
        }
    }

    impl EffectSetup for EffectsState {
        fn configure_delay(&mut self) {
            self.set_enabled(true);
            self.set_type(EffectType::DelayMono);
            self.set_mix(0.7);
            self.set_param1(0.2);
            self.set_param2(0.3);
        }
    }

    #[test]
    fn set_params_updates_the_selected_effect_as_one_value() {
        let mut effects = Effects::<64>::new(DEFAULT_SAMPLE_RATE);
        let params = EffectParams {
            enabled: true,
            effect_type: EffectType::BucketBrigadeDelay,
            mix: 0.6,
            clock_sync: true,
            param1: 0.25,
            param2: 0.75,
        };

        effects.set_params(params);

        let applied = effects.params();
        assert_eq!(applied.enabled, params.enabled);
        assert_eq!(applied.effect_type, params.effect_type);
        assert_eq!(applied.mix, params.mix);
        assert_eq!(applied.clock_sync, params.clock_sync);
        assert_eq!(applied.param1, params.param1);
        assert_eq!(applied.param2, params.param2);
    }

    #[test]
    fn tempo_is_initialized_and_clamped() {
        let mut effects = Effects::<8>::new(DEFAULT_SAMPLE_RATE);
        assert_eq!(effects.tempo_bpm(), DEFAULT_TEMPO_BPM);

        effects.set_tempo_bpm(20.0);
        assert_eq!(effects.tempo_bpm(), 30.0);
        effects.set_tempo_bpm(300.0);
        assert_eq!(effects.tempo_bpm(), 250.0);
    }

    fn render_silence_peak(effect: &mut TestEffects, frames: usize) -> f32 {
        let mut peak = 0.0f32;
        let mut ctx = synth_core::create_render_context!();
        for _ in 0..frames {
            let (left, right) = effect.next(0.0, 0.0, EffectModulation::default(), None, &mut ctx);
            peak = peak.max(left.abs()).max(right.abs());
        }
        peak
    }

    fn stereo_energy_and_difference(effect: &mut TestEffects, frames: usize) -> (f32, f32) {
        let mut energy = 0.0;
        let mut difference = 0.0;
        let mut ctx = synth_core::create_render_context!();
        for _ in 0..frames {
            let (left, right) = effect.next(0.0, 0.0, EffectModulation::default(), None, &mut ctx);
            energy += left * left + right * right;
            let delta = left - right;
            difference += delta * delta;
        }
        (energy.sqrt(), difference.sqrt())
    }

    #[test]
    fn delay_time_changes_do_not_jump_to_the_new_read_head_immediately() {
        let mut effect = TestEffects::new(DEFAULT_SAMPLE_RATE);
        effect.set_enabled(true);
        effect.set_type(EffectType::DelayMono);
        effect.set_mix(1.0);
        effect.set_param1(0.1);
        effect.set_param2(0.0);

        let mut previous = 0.0;
        let mut ctx = synth_core::create_render_context!();
        for index in 0..DEFAULT_SAMPLE_RATE as usize {
            let input = -0.8 + 1.6 * (index as f32 / (DEFAULT_SAMPLE_RATE - 1.0));
            previous = effect
                .next(input, input, EffectModulation::default(), None, &mut ctx)
                .0;
        }

        effect.set_param1(0.95);
        let next = effect
            .next(0.8, 0.8, EffectModulation::default(), None, &mut ctx)
            .0;

        assert!(
            (next - previous).abs() < 0.2,
            "delay time changes should be smoothed, previous {previous}, next {next}"
        );
    }

    #[test]
    fn delay_time_can_be_moved_repeatedly_without_large_spikes() {
        let mut effect = TestEffects::new(DEFAULT_SAMPLE_RATE);
        effect.set_enabled(true);
        effect.set_type(EffectType::DdlStereo);
        effect.set_mix(1.0);
        effect.set_param1(0.1);
        effect.set_param2(0.65);

        let mut peak = 0.0f32;
        let mut ctx = synth_core::create_render_context!();
        for index in 0..24_000 {
            if index % 256 == 0 {
                let value = if (index / 256) % 2 == 0 { 0.08 } else { 0.92 };
                effect.set_param1(value);
            }
            let input = if index < 4096 { 0.35 } else { 0.0 };
            let (left, right) =
                effect.next(input, -input, EffectModulation::default(), None, &mut ctx);
            peak = peak.max(left.abs()).max(right.abs());
        }

        assert!(
            peak.is_finite() && peak < 1.0,
            "moving delay time repeatedly should stay bounded, peak {peak}"
        );
    }

    #[test]
    fn changing_effect_type_clears_delay_memory() {
        let mut effect = TestEffects::new(DEFAULT_SAMPLE_RATE);
        effect.set_enabled(true);
        effect.set_type(EffectType::DelayMono);
        effect.set_mix(1.0);
        effect.set_param1(0.02);
        effect.set_param2(0.75);

        let mut ctx = synth_core::create_render_context!();
        for index in 0..4096 {
            let input = if index < 256 { 0.7 } else { 0.0 };
            effect.next(input, input, EffectModulation::default(), None, &mut ctx);
        }

        let tail_peak = render_silence_peak(&mut effect, 4096);
        assert!(
            tail_peak > 0.001,
            "test setup should leave an audible delay tail, peak {tail_peak}"
        );

        effect.set_type(EffectType::Distortion);
        effect.set_type(EffectType::DelayMono);

        let stale_peak = render_silence_peak(&mut effect, 4096);
        assert!(
            stale_peak < 1.0e-6,
            "switching away and back should clear stale delay memory, peak {stale_peak}"
        );
    }

    #[test]
    fn reverb_tail_is_diffuse_stereo_and_decays() {
        let mut effect = TestEffects::new(DEFAULT_SAMPLE_RATE);
        effect.set_enabled(true);
        effect.set_type(EffectType::Reverb);
        effect.set_mix(1.0);
        effect.set_param1(0.75);
        effect.set_param2(0.6);

        let mut ctx = synth_core::create_render_context!();
        for index in 0..2048 {
            let input = if index < 128 { 0.8 } else { 0.0 };
            effect.next(input, input, EffectModulation::default(), None, &mut ctx);
        }

        let (early_energy, stereo_difference) = stereo_energy_and_difference(&mut effect, 8192);
        let (late_energy, _) = stereo_energy_and_difference(&mut effect, 24_000);

        assert!(
            early_energy > 0.01,
            "reverb should produce an audible tail, energy {early_energy}"
        );
        assert!(
            stereo_difference > early_energy * 0.01,
            "reverb tail should be stereo-diffused, energy {early_energy}, difference {stereo_difference}"
        );
        assert!(
            late_energy < early_energy * 2.5,
            "reverb tail should decay rather than build up, early {early_energy}, late {late_energy}"
        );
    }

    #[test]
    fn switching_effects_restores_runtime_params_without_changing_patch_shape() {
        let mut effects = Effects::<64>::new(DEFAULT_SAMPLE_RATE);
        effects.set_type(EffectType::DelayMono);
        effects.set_mix(0.2);
        effects.set_clock_sync(true);
        effects.set_param1(0.3);
        effects.set_param2(0.4);

        effects.set_type(EffectType::Distortion);
        effects.set_param1(0.9);
        effects.set_param2(0.7);
        effects.set_type(EffectType::DelayMono);

        let params = effects.params();
        assert_eq!(params.effect_type, EffectType::DelayMono);
        assert_eq!(params.mix, 0.2);
        assert!(params.clock_sync);
        assert_eq!(params.param1, 0.3);
        assert_eq!(params.param2, 0.4);
    }

    #[test]
    fn small_delay_memory_clamps_delay_time_and_remains_bounded() {
        let mut effects = Effects::<8>::new(DEFAULT_SAMPLE_RATE);
        effects.set_enabled(true);
        effects.set_type(EffectType::DdlStereo);
        effects.set_mix(1.0);
        effects.set_param1(1.0);
        effects.set_param2(0.8);

        let mut peak = 0.0f32;
        let mut ctx = synth_core::create_render_context!();
        for frame in 0..128 {
            let input = if frame == 0 { 0.5 } else { 0.0 };
            let (left, right) =
                effects.next(input, -input, EffectModulation::default(), None, &mut ctx);
            peak = peak.max(left.abs()).max(right.abs());
        }

        assert!(peak.is_finite() && peak <= 1.0);
        assert!(peak > 0.01, "clamped delay should still process audio");
    }

    #[test]
    fn undersized_buffered_effects_bypass_without_panicking() {
        let mut effects = Effects::<3>::new(DEFAULT_SAMPLE_RATE);
        effects.set_enabled(true);
        effects.set_mix(1.0);

        let mut ctx = synth_core::create_render_context!();
        for effect_type in [
            EffectType::DelayMono,
            EffectType::Chorus,
            EffectType::Reverb,
        ] {
            effects.set_type(effect_type);
            assert_eq!(
                effects.next(0.25, -0.5, EffectModulation::default(), None, &mut ctx),
                (0.25, -0.5)
            );
        }
    }

    const TEST_BUFFER_SAMPLES: usize = 4096;

    const DELAY_EFFECTS: [EffectType; 7] = [
        EffectType::DelayMono,
        EffectType::DdlStereo,
        EffectType::BucketBrigadeDelay,
        EffectType::Chorus,
        EffectType::Flanger1,
        EffectType::Flanger2,
        EffectType::Reverb,
    ];

    fn configured(effect_type: EffectType) -> Effects<TEST_BUFFER_SAMPLES> {
        let mut effects = Effects::new(48_000.0);
        effects.set_params(EffectParams {
            enabled: true,
            effect_type,
            mix: 1.0,
            clock_sync: false,
            param1: 0.55,
            param2: 0.65,
        });
        effects
    }

    fn next_effect(
        effects: &mut Effects<TEST_BUFFER_SAMPLES>,
        left: f32,
        right: f32,
        modulation: EffectModulation,
        lowest_note: Option<u8>,
    ) -> (f32, f32) {
        let mut ctx = synth_core::create_render_context!();
        effects.next(left, right, modulation, lowest_note, &mut ctx)
    }

    #[test]
    fn effect_modulation_steps_are_smoothed() {
        let mut smoother = EffectModulationSmoother::new(48_000.0);
        let target = EffectModulation {
            mix: 1.0,
            param1: -1.0,
            param2: 0.5,
        };

        let first = smoother.next(target);
        assert!(first.mix > 0.0 && first.mix < 0.005);
        assert!(first.param1 < 0.0 && first.param1 > -0.005);
        assert!(first.param2 > 0.0 && first.param2 < 0.005);

        let mut after_five_ms = first;
        for _ in 1..240 {
            after_five_ms = smoother.next(target);
        }
        assert!((0.62..0.64).contains(&after_five_ms.mix));
        assert!((-0.64..-0.62).contains(&after_five_ms.param1));
        assert!((0.31..0.32).contains(&after_five_ms.param2));
    }

    #[test]
    fn effect_changes_do_not_clear_shared_delay_memory() {
        let mut effects = configured(EffectType::DelayMono);
        effects.buffer.as_mut().fill(0.375);

        effects.set_type(EffectType::Reverb);

        assert!(
            effects
                .buffer
                .as_ref()
                .iter()
                .all(|sample| *sample == 0.375)
        );
    }

    #[test]
    fn logical_delay_reset_matches_zero_filled_memory() {
        for effect_type in DELAY_EFFECTS {
            let mut logical = configured(effect_type);
            for index in 0..512 {
                let input = if index == 0 { 0.8 } else { 0.0 };
                next_effect(
                    &mut logical,
                    input,
                    -input,
                    EffectModulation::default(),
                    Some(60),
                );
            }
            logical.set_type(EffectType::Distortion);
            logical.buffer.as_mut().fill(0.375);
            logical.set_type(effect_type);

            let mut physical = configured(effect_type);
            physical.buffer.as_mut().fill(0.0);

            for index in 0..4096 {
                let input = if index == 0 { 0.8 } else { 0.0 };
                let expected = next_effect(
                    &mut physical,
                    input,
                    -input,
                    EffectModulation::default(),
                    Some(60),
                );
                let actual = next_effect(
                    &mut logical,
                    input,
                    -input,
                    EffectModulation::default(),
                    Some(60),
                );
                assert_eq!(
                    [actual.0.to_bits(), actual.1.to_bits()],
                    [expected.0.to_bits(), expected.1.to_bits()],
                    "logical reset diverged for {effect_type:?} at sample {index}"
                );
            }
        }
    }
}

/// Probes from the effects review (`EFFECTS_REVIEW.md`). An ignored probe
/// documents a defect that is still open; fixing it removes the ignore, and
/// the probe stays as a regression test.
#[cfg(test)]
mod review_probes {
    use synth_core::DEFAULT_SAMPLE_RATE;

    use crate::rev2::effects::{EffectModulation, EffectParams, EffectType, Effects};

    extern crate std;

    const SAMPLE_RATE: f32 = DEFAULT_SAMPLE_RATE;
    const STATEFUL_TYPES: [EffectType; 11] = [
        EffectType::DelayMono,
        EffectType::DdlStereo,
        EffectType::BucketBrigadeDelay,
        EffectType::Chorus,
        EffectType::PhaserHigh,
        EffectType::PhaserLow,
        EffectType::PhaserMst,
        EffectType::Flanger1,
        EffectType::Reverb,
        EffectType::Distortion,
        EffectType::HighPassFilter,
    ];

    #[test]
    fn one_nan_input_does_not_latch_in_effect_state() {
        let mut latched = [""; STATEFUL_TYPES.len()];
        for (slot, effect_type) in latched.iter_mut().zip(STATEFUL_TYPES) {
            let mut effects = configured(effect_type, 1.0, 0.5, 0.8);
            run(&mut effects, f32::NAN, 1);
            run(&mut effects, 0.0, SAMPLE_RATE as usize * 2);
            if non_finite_samples(&mut effects, SAMPLE_RATE as usize * 2) > 0 {
                *slot = effect_type.name();
            }
        }
        assert!(
            latched.iter().all(|name| name.is_empty()),
            "NaN output two to four seconds after one NaN input: {latched:?}"
        );
    }

    #[test]
    #[ignore = "review finding: Phaser High has 15 dB of DC/low-frequency gain at full mix"]
    fn phaser_feedback_does_not_boost_low_frequencies_beyond_6_db() {
        let mut effects = configured(EffectType::PhaserHigh, 1.0, 0.0, 0.0);
        let input = 0.1;
        let (left, _) = run(&mut effects, input, SAMPLE_RATE as usize);
        assert!(
            left.abs() < 2.0 * input,
            "DC gain is {} (expected under 2.0)",
            left / input
        );
    }

    #[test]
    #[ignore = "review finding: Flanger 1 sums dry into its wet path, giving 13 dB of DC gain at full mix"]
    fn flanger_full_mix_does_not_boost_beyond_6_db() {
        let mut effects = configured(EffectType::Flanger1, 1.0, 0.0, 0.5);
        let input = 0.1;
        let (left, _) = run(&mut effects, input, SAMPLE_RATE as usize);
        assert!(
            left.abs() < 2.0 * input,
            "DC gain is {} (expected under 2.0)",
            left / input
        );
    }

    #[test]
    #[ignore = "review finding: enabling the effect switches from dry to wet in one sample"]
    fn enabling_an_effect_does_not_step_the_output() {
        let mut effects = configured(EffectType::RingMod, 1.0, 0.5, 0.0);
        effects.set_enabled(false);
        let before = run(&mut effects, 0.5, 64);
        effects.set_enabled(true);
        let after = run(&mut effects, 0.5, 1);
        assert!(
            (after.0 - before.0).abs() < 0.05,
            "output stepped from {} to {} in one sample",
            before.0,
            after.0
        );
    }

    #[test]
    #[ignore = "review finding: the mix knob is not smoothed, so a mix change steps the output"]
    fn mix_change_does_not_step_the_output() {
        let mut effects = configured(EffectType::RingMod, 0.0, 0.5, 0.0);
        let before = run(&mut effects, 0.5, 64);
        effects.set_mix(1.0);
        let after = run(&mut effects, 0.5, 1);
        assert!(
            (after.0 - before.0).abs() < 0.05,
            "output stepped from {} to {} in one sample",
            before.0,
            after.0
        );
    }

    #[test]
    fn flanger_sweep_never_reaches_the_minimum_delay() {
        let bottom_ms = crate::rev2::effects::FLANGER_CENTRE_MS
            - (crate::rev2::effects::FLANGER_MIN_DEPTH_MS
                + crate::rev2::effects::FLANGER_DEPTH_RANGE_MS);
        let one_sample_ms = 1000.0 / SAMPLE_RATE;
        assert!(
            bottom_ms > one_sample_ms,
            "the sweep bottom is {bottom_ms} ms"
        );
    }

    #[test]
    #[ignore = "review finding: tone, damping and phaser coefficients are per-sample constants, so the sound changes with the DSP rate (Daisy runs effects at 24 kHz)"]
    fn distortion_tone_time_constant_does_not_depend_on_sample_rate() {
        let at_48k = distortion_rise_seconds(48_000.0);
        let at_24k = distortion_rise_seconds(24_000.0);
        assert!(
            (at_24k / at_48k - 1.0).abs() < 0.1,
            "63% rise takes {at_48k} s at 48 kHz but {at_24k} s at 24 kHz"
        );
    }

    fn configured(effect_type: EffectType, mix: f32, param1: f32, param2: f32) -> Effects<48_000> {
        let mut effects = Effects::<48_000>::new(SAMPLE_RATE);
        effects.set_params(EffectParams {
            enabled: true,
            effect_type,
            mix,
            clock_sync: false,
            param1,
            param2,
        });
        effects
    }

    fn run(effects: &mut Effects<48_000>, input: f32, samples: usize) -> (f32, f32) {
        let mut ctx = synth_core::create_render_context!();
        let mut last = (0.0, 0.0);
        for _ in 0..samples {
            last = effects.next(input, input, EffectModulation::default(), None, &mut ctx);
        }
        last
    }

    fn distortion_rise_seconds(sample_rate: f32) -> f32 {
        let mut effects = Effects::<48_000>::new(sample_rate);
        effects.set_params(EffectParams {
            enabled: true,
            effect_type: EffectType::Distortion,
            mix: 1.0,
            clock_sync: false,
            param1: 0.0,
            param2: 0.0,
        });
        let mut ctx = synth_core::create_render_context!();
        let target = 0.63 * synth_core::math::F32(0.1).tanh().as_f32();
        let mut samples = 0;
        while effects
            .next(0.1, 0.1, EffectModulation::default(), None, &mut ctx)
            .0
            < target
        {
            samples += 1;
        }
        samples as f32 / sample_rate
    }

    fn non_finite_samples(effects: &mut Effects<48_000>, samples: usize) -> usize {
        let mut ctx = synth_core::create_render_context!();
        let mut count = 0;
        for _ in 0..samples {
            let (left, right) = effects.next(0.0, 0.0, EffectModulation::default(), None, &mut ctx);
            if !(left.is_finite() && right.is_finite()) {
                count += 1;
            }
        }
        count
    }
}
