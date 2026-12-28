//! The Rev2's effect section: one of thirteen algorithms per layer, a mix
//! control, two generic knobs whose meaning depends on the algorithm, and
//! clock sync for the delays.
//!
//! The signal processing is in [`noctum_core::dsp::effects`]; this module maps
//! the panel's controls onto those blocks.

use core::ops::{Deref, DerefMut};
use noctum_placement::audio_rate;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use noctum_core::{
    dsp::{
        effects::{
            MonoFeedbackDelay, ReverbAlgorithm, ReverbSettings, RingModulator, Saturator,
            SchroederSettings, SelectableReverb, StereoFeedbackDelay, StereoFeedbackDelaySettings,
            StereoHighPass, StereoPhaser, StereoPhaserSettings, SweptDelay, SweptDelaySettings,
            crossfade, equal_power_gains,
        },
        parameter_smoother::{ParameterSmoother, smoothing_coefficient_euler_approx},
    },
    math::{F32, TAU},
    profiling::{RenderContext, RenderStage},
    tempo::DEFAULT_TEMPO_BPM,
    tuning::midi_to_hz,
    voice::{RegionFrame, VoiceSum},
};

/// One-pole time constant of the mix and the two knobs, with their
/// modulation, so knob moves and LFO or key-sync steps do not click.
const PARAMETER_SMOOTHING_SECONDS: f32 = 0.005;
/// How long the wet signal takes to fade in or out when the effect is turned
/// on or off or another algorithm is chosen.
const EFFECT_SWITCH_SECONDS: f32 = 0.01;
/// The rate at which the tone curves (Distortion tone, Reverb damping, the
/// bucket-brigade repeats and the phaser sweep) were tuned as per-sample
/// coefficients. They are now given in hertz, so they hold at any rate.
const CURVES_TUNED_AT_HZ: f32 = 48_000.0;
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
/// The corner of the coefficient 0.12 at [`CURVES_TUNED_AT_HZ`].
const BUCKET_BRIGADE_DAMPING_HZ: f32 = 976.575;
/// Corner of the BBD's delay-time glide: LFOs up to about
/// this rate sweep the time and bend the repeats' pitch.
const BUCKET_BRIGADE_TIME_GLIDE_HZ: f32 = 8.0;
/// Fastest the chorus's delay may change, in milliseconds per millisecond:
/// its pitch then swings at most about half a semitone either way.
const CHORUS_MAX_DELAY_SLOPE: f32 = 0.03;
/// Decay times of the reverbs other than Schroeder at the ends of parameter 1,
/// close to the Schroeder's.
const REVERB_DECAY_RANGE_SECONDS: (f32, f32) = (0.7, 4.2);
/// Delay memory each effect may use, in seconds of samples: one second per
/// stereo channel for the delays. A host may supply more, which only the
/// reverbs other than Schroeder use (the convolution's response needs it).
const EFFECT_MEMORY_SECONDS: usize = 2;
const CHORUS_RATE_RANGE_HZ: (f32, f32) = (0.05, 7.55);
const CHORUS_DEPTH_RANGE_MS: (f32, f32) = (1.0, 13.0);
/// The phaser stages' analogue corners that give the coefficients 0.12 and
/// 0.84 at [`CURVES_TUNED_AT_HZ`], its former sweep.
const PHASER_TOP_HZ: f32 = 12_004.83;
const PHASER_BOTTOM_HZ: f32 = 1_328.598;

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectType {
    DelayMono,
    DdlStereo,
    #[cfg_attr(
        feature = "serde",
        serde(alias = "BucketBrigadeDelay", alias = "BbdDelay")
    )]
    Bbd,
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
        Self::Bbd,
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

    /// Rev2 effect select: 0 is "Off", the effects follow from 1.
    pub fn from_rev2_raw(raw: u16) -> Option<Self> {
        let index = usize::from(raw).checked_sub(1)?;
        Some(Self::ALL[index.min(Self::ALL.len() - 1)])
    }

    pub fn rev2_raw(self) -> u16 {
        self.index() as u16 + 1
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
            Self::Bbd => "BBD",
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
        matches!(self, Self::DelayMono | Self::DdlStereo | Self::Bbd)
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
    pub fn scale(self, amount: f32) -> Self {
        Self {
            mix: self.mix * amount,
            param1: self.param1 * amount,
            param2: self.param2 * amount,
        }
    }

    /// The mean over the voices that a layer's frame adds up, so that the
    /// depth does not depend on how many play.
    pub(crate) fn mean(frame: &RegionFrame<Self>) -> Self {
        if frame.voices == 0 {
            Self::default()
        } else {
            frame.sum.scale(1.0 / frame.voices as f32)
        }
    }
}

impl VoiceSum for EffectModulation {
    const ZERO: Self = Self {
        mix: 0.0,
        param1: 0.0,
        param2: 0.0,
    };

    fn add(&mut self, other: Self) {
        self.mix += other.mix;
        self.param1 += other.param1;
        self.param2 += other.param2;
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

/// The panel values the selected algorithm runs on, after smoothing and
/// modulation, captured on a control tick.
#[derive(Clone, Copy)]
struct ProcessContext {
    sample_rate: f32,
    tempo_bpm: f32,
    param1: f32,
    param2: f32,
    clock_sync: bool,
    lowest_note: Option<u8>,
}

/// The inputs of [`EffectsState::prepare`] besides the smoothers' state.
#[derive(Clone, Copy, PartialEq, Eq)]
struct PreparedFrom {
    param1_bits: u32,
    param2_bits: u32,
    tempo_bits: u32,
    clock_sync: bool,
    lowest_note: Option<u8>,
}

/// Allocation-free effects processor state.
///
/// Delay memory is supplied temporarily to [`EffectsState::next`], so this
/// state can live in an engine that owns and partitions the backing storage.
///
/// The two knobs are turned into each algorithm's settings once per control
/// tick. Mix is smoothed per sample. Turning the effect on or off, or choosing
/// another algorithm, fades the wet signal out and back in, so neither clicks.
pub struct EffectsState {
    sample_rate: f32,
    tempo_bpm: f32,
    mix: f32,
    enabled: bool,
    /// The algorithm chosen on the panel.
    selected: EffectType,
    /// Which reverb the Reverb type runs. A device setting, not part of the
    /// patch.
    reverb_algorithm: ReverbAlgorithm,
    /// The reverb being heard; it differs from `reverb_algorithm` while the
    /// old one fades out.
    active_reverb: ReverbAlgorithm,
    /// Samples of delay memory the effects other than the reverbs added to the
    /// Schroeder may use: [`EFFECT_MEMORY_SECONDS`].
    memory_window: usize,
    /// The algorithm being heard; it differs from `selected` while the old one
    /// fades out.
    active: EffectType,
    /// Gain of the wet signal, ramped on enable and algorithm changes.
    wet_level: f32,
    wet_level_step: f32,
    mix_smoother: ParameterSmoother,
    param1_smoother: ParameterSmoother,
    param2_smoother: ParameterSmoother,
    /// Control divisor the param smoothers' coefficient was computed for.
    smoothing_divisor: u32,
    /// What the active algorithm's settings were last prepared from; `None`
    /// forces the next tick to prepare them.
    prepared_from: Option<PreparedFrom>,
    /// The knobs and clock sync, as the patch holds them: one set, whichever
    /// algorithm is selected.
    params: RuntimeParams,
    /// The state of the algorithm being heard. Only one exists at a time;
    /// choosing another builds it afresh while the wet signal is silent.
    algorithm: Algorithm,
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

    #[audio_rate]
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
        let sample_rate = sample_rate.max(1.0);
        let per_sample =
            smoothing_coefficient_euler_approx(sample_rate, PARAMETER_SMOOTHING_SECONDS);
        Self {
            sample_rate,
            tempo_bpm: DEFAULT_TEMPO_BPM,
            mix: 0.0,
            enabled: false,
            selected: EffectType::DelayMono,
            reverb_algorithm: ReverbAlgorithm::default(),
            active_reverb: ReverbAlgorithm::default(),
            memory_window: sample_rate as usize * EFFECT_MEMORY_SECONDS,
            active: EffectType::DelayMono,
            wet_level: 0.0,
            wet_level_step: 1.0 / (sample_rate * EFFECT_SWITCH_SECONDS).max(1.0),
            mix_smoother: ParameterSmoother::with_coefficient(0.0, per_sample),
            param1_smoother: ParameterSmoother::with_coefficient(0.0, per_sample),
            param2_smoother: ParameterSmoother::with_coefficient(0.0, per_sample),
            smoothing_divisor: 1,
            prepared_from: None,
            params: RuntimeParams::default(),
            algorithm: Algorithm::new(EffectType::DelayMono, ReverbAlgorithm::default()),
        }
    }

    pub fn set_params(&mut self, params: EffectParams) {
        self.mix = params.mix.clamp(0.0, 1.0);
        self.enabled = params.enabled;
        self.selected = params.effect_type;
        self.params = RuntimeParams::from_patch(params);
    }

    pub fn params(&self) -> EffectParams {
        let params = self.params;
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
        self.enabled = enabled;
    }

    pub fn set_type(&mut self, effect_type: EffectType) {
        self.selected = effect_type;
    }

    /// Chooses the reverb the Reverb type runs. A running reverb fades out and
    /// the new one starts with an empty tail. One this build leaves out (see
    /// the `reverb-*` features) selects the Schroeder.
    pub fn set_reverb_algorithm(&mut self, algorithm: ReverbAlgorithm) {
        self.reverb_algorithm = algorithm.or_available();
        // Another effect keeps playing: the choice waits for the next Reverb.
        if !matches!(self.algorithm, Algorithm::Reverb(_)) {
            self.active_reverb = self.reverb_algorithm;
        }
    }

    pub fn reverb_algorithm(&self) -> ReverbAlgorithm {
        self.reverb_algorithm
    }

    pub fn set_mix(&mut self, mix: f32) {
        self.mix = mix.clamp(0.0, 1.0);
    }

    pub fn set_clock_sync(&mut self, clock_sync: bool) {
        self.params.clock_sync = clock_sync;
    }

    pub fn set_param1(&mut self, value: f32) {
        self.params.param1 = value.clamp(0.0, 1.0);
    }

    pub fn set_param2(&mut self, value: f32) {
        self.params.param2 = value.clamp(0.0, 1.0);
    }

    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        modulation: EffectModulation,
        lowest_note: Option<u8>,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        if self.wet_level == 0.0 {
            if !self.enabled {
                return (left, right);
            }
            // Silent: the change of algorithm, or the reset on enable, is
            // inaudible here.
            self.update_param_smoothing(ctx.control_divisor());
            self.activate(modulation);
            self.prepare(modulation, lowest_note);
        } else if ctx.control_tick() && self.is_current() {
            // While another algorithm is selected, the one fading out keeps
            // its settings: the knobs now belong to its successor.
            self.update_param_smoothing(ctx.control_divisor());
            self.prepare(modulation, lowest_note);
        }
        let target_level = if self.enabled && self.is_current() {
            1.0
        } else {
            0.0
        };
        self.wet_level = if target_level > self.wet_level {
            (self.wet_level + self.wet_level_step).min(target_level)
        } else {
            (self.wet_level - self.wet_level_step).max(target_level)
        };
        // Recursive effect state would keep a NaN or infinity forever, so a
        // single bad input sample is replaced with silence instead.
        let left = if left.is_finite() { left } else { 0.0 };
        let right = if right.is_finite() { right } else { 0.0 };

        noctum_core::profiler_begin!(ctx, RenderStage::EffectsPreparation);
        let mix = self
            .mix_smoother
            .next_toward((self.mix + modulation.mix).clamp(0.0, 1.0));
        noctum_core::profiler_end!(ctx, RenderStage::EffectsPreparation);

        let window = self.memory_window.min(buffer.len());
        let wet = self
            .algorithm
            .next(left, right, buffer, window, self.sample_rate, ctx);

        let Some((wet_left, wet_right)) = wet else {
            return (left, right);
        };
        noctum_core::profiler_begin!(ctx, RenderStage::EffectsMix);
        let amount = mix * self.wet_level;
        // Most wet signals differ enough from the dry one that a linear
        // crossfade is noticeably quieter where both are heard. Distortion
        // and the high-pass stay in step with it, and equal power would swell
        // them there instead.
        let output = if matches!(
            self.active,
            EffectType::Distortion | EffectType::HighPassFilter
        ) {
            (
                crossfade(left, wet_left, amount),
                crossfade(right, wet_right, amount),
            )
        } else {
            let (dry, wet) = equal_power_gains(amount);
            (left * dry + wet_left * wet, right * dry + wet_right * wet)
        };
        noctum_core::profiler_end!(ctx, RenderStage::EffectsMix);
        output
    }

    /// Whether the algorithm being heard is the one chosen.
    #[inline(always)]
    fn is_current(&self) -> bool {
        self.active == self.selected && self.active_reverb == self.reverb_algorithm
    }

    /// Makes the selected algorithm the one heard, from a clean state, with
    /// every smoother at its target. Only called while the wet signal is
    /// silent.
    #[inline(never)]
    fn activate(&mut self, modulation: EffectModulation) {
        self.active = self.selected;
        self.prepared_from = None;
        self.active_reverb = self.reverb_algorithm;
        self.algorithm = Algorithm::new(self.active, self.reverb_algorithm);
        let params = self.params;
        self.mix_smoother
            .snap((self.mix + modulation.mix).clamp(0.0, 1.0));
        self.param1_smoother
            .snap((params.param1 + modulation.param1).clamp(0.0, 1.0));
        self.param2_smoother
            .snap((params.param2 + modulation.param2).clamp(0.0, 1.0));
    }

    /// Recomputes the param smoothers' coefficient for the control rate; they
    /// advance once per tick.
    fn update_param_smoothing(&mut self, divisor: u32) {
        if self.smoothing_divisor != divisor {
            self.smoothing_divisor = divisor;
            let coefficient = smoothing_coefficient_euler_approx(
                self.sample_rate / divisor.max(1) as f32,
                PARAMETER_SMOOTHING_SECONDS,
            );
            self.param1_smoother.set_coefficient(coefficient);
            self.param2_smoother.set_coefficient(coefficient);
        }
    }

    /// Turns the smoothed knobs into the active algorithm's settings. When
    /// the knobs have settled and nothing else it reads has changed, the
    /// settings are already right and it returns at once.
    #[inline(never)]
    fn prepare(&mut self, modulation: EffectModulation, lowest_note: Option<u8>) {
        let params = self.params;
        let param1 = (params.param1 + modulation.param1).clamp(0.0, 1.0);
        let param2 = (params.param2 + modulation.param2).clamp(0.0, 1.0);
        let inputs = PreparedFrom {
            param1_bits: param1.to_bits(),
            param2_bits: param2.to_bits(),
            tempo_bits: self.tempo_bpm.to_bits(),
            clock_sync: params.clock_sync,
            lowest_note,
        };
        if self.prepared_from == Some(inputs)
            && self.param1_smoother.value().to_bits() == inputs.param1_bits
            && self.param2_smoother.value().to_bits() == inputs.param2_bits
        {
            return;
        }
        self.prepared_from = Some(inputs);
        let context = ProcessContext {
            sample_rate: self.sample_rate,
            tempo_bpm: self.tempo_bpm,
            param1: self.param1_smoother.next_toward(param1),
            param2: self.param2_smoother.next_toward(param2),
            clock_sync: params.clock_sync,
            lowest_note,
        };
        self.algorithm.prepare(context);
    }
}

/// One algorithm's state. Building it afresh on activation is its reset:
/// delay-line validity tracking makes old samples in the shared memory
/// unreachable without clearing that memory on the real-time thread.
///
/// Sized by the Reverb. There is no heap to box it in, and one Reverb's worth
/// is still far less than holding every algorithm at once.
#[allow(clippy::large_enum_variant)]
enum Algorithm {
    DelayMono(MonoDelay),
    StereoDelay(StereoDelay),
    Chorus(Chorus),
    Phaser(Phaser),
    Flanger(Flanger),
    Reverb(ReverbEffect),
    RingMod(RingMod),
    Distortion(Distortion),
    HighPass(HighPass),
}

impl Algorithm {
    fn new(effect_type: EffectType, reverb_algorithm: ReverbAlgorithm) -> Self {
        match effect_type {
            EffectType::DelayMono => Self::DelayMono(MonoDelay::default()),
            EffectType::DdlStereo => {
                Self::StereoDelay(StereoDelay::new(DDL_STEREO_FEEDBACK_SCALE, None, None))
            }
            EffectType::Bbd => Self::StereoDelay(StereoDelay::new(
                BUCKET_BRIGADE_FEEDBACK_SCALE,
                Some(BUCKET_BRIGADE_DAMPING_HZ),
                Some(BUCKET_BRIGADE_TIME_GLIDE_HZ),
            )),
            EffectType::Chorus => Self::Chorus(Chorus::default()),
            EffectType::PhaserHigh => Self::Phaser(Phaser::new(PHASER_HIGH_FEEDBACK)),
            EffectType::PhaserLow => Self::Phaser(Phaser::new(PHASER_LOW_FEEDBACK)),
            EffectType::PhaserMst => Self::Phaser(Phaser::new(PHASER_MST_FEEDBACK)),
            EffectType::Flanger1 => Self::Flanger(Flanger::new(FLANGER_1_FEEDBACK)),
            EffectType::Flanger2 => Self::Flanger(Flanger::new(FLANGER_2_FEEDBACK)),
            EffectType::Reverb => Self::Reverb(ReverbEffect::new(reverb_algorithm)),
            EffectType::RingMod => Self::RingMod(RingMod::default()),
            EffectType::Distortion => Self::Distortion(Distortion::default()),
            EffectType::HighPassFilter => Self::HighPass(HighPass::default()),
        }
    }

    fn prepare(&mut self, context: ProcessContext) {
        match self {
            Self::DelayMono(effect) => effect.prepare(context),
            Self::StereoDelay(effect) => effect.prepare(context),
            Self::Chorus(effect) => effect.prepare(context),
            Self::Phaser(effect) => effect.prepare(context),
            Self::Flanger(effect) => effect.prepare(context),
            Self::Reverb(effect) => effect.prepare(context),
            Self::RingMod(effect) => effect.prepare(context),
            Self::Distortion(effect) => effect.prepare(context),
            Self::HighPass(effect) => effect.prepare(context),
        }
    }

    /// Each variant's `next` is out of line: inlined, the largest of them made
    /// every call save every floating-point register.
    #[inline(always)]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        window: usize,
        sample_rate: f32,
        ctx: &mut RenderContext<'_>,
    ) -> Option<(f32, f32)> {
        match self {
            Self::DelayMono(effect) => effect.next(left, right, &mut buffer[..window], sample_rate),
            Self::StereoDelay(effect) => {
                effect.next(left, right, &mut buffer[..window], sample_rate)
            }
            Self::Chorus(effect) => effect.next(left, right, &mut buffer[..window], sample_rate),
            Self::Phaser(effect) => Some(effect.next(left, right, sample_rate)),
            Self::Flanger(effect) => effect.next(left, right, &mut buffer[..window], sample_rate),
            Self::Reverb(effect) => effect.next(left, right, buffer, window, sample_rate, ctx),
            Self::RingMod(effect) => Some(effect.next(left, right, sample_rate)),
            Self::Distortion(effect) => Some(effect.next(left, right, sample_rate)),
            Self::HighPass(effect) => Some(effect.next(left, right, sample_rate)),
        }
    }
}

/// Delay Mono: parameter 1 is the delay time, or a beat division when clock
/// sync is on; parameter 2 is the feedback.
#[derive(Default)]
struct MonoDelay {
    delay: MonoFeedbackDelay,
    delay_samples: f32,
    feedback: f32,
}

impl MonoDelay {
    fn prepare(&mut self, context: ProcessContext) {
        self.delay_samples = delay_seconds(context) * context.sample_rate;
        self.feedback = context.param2 * 0.85;
    }

    #[inline(never)]
    #[audio_rate]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        self.delay.next(
            left,
            right,
            buffer,
            self.delay_samples,
            self.feedback,
            sample_rate,
        )
    }
}

/// DDL Stereo, and with damping and glide the BBD:
/// parameter 1 is the delay time, or a beat division when clock sync is on;
/// parameter 2 is the feedback. The bucket-brigade variant darkens each
/// repeat, approximating the bandwidth loss of an analogue bucket-brigade
/// circuit, and glides to a new delay time, bending the repeats' pitch as
/// its clock changes. DDL Stereo crossfades to a new time instead.
struct StereoDelay {
    delay: StereoFeedbackDelay,
    feedback_scale: f32,
    damping_hz: Option<f32>,
    time_glide_hz: Option<f32>,
    settings: StereoFeedbackDelaySettings,
}

impl StereoDelay {
    fn new(feedback_scale: f32, damping_hz: Option<f32>, time_glide_hz: Option<f32>) -> Self {
        Self {
            delay: StereoFeedbackDelay::default(),
            feedback_scale,
            damping_hz,
            time_glide_hz,
            settings: StereoFeedbackDelaySettings::default(),
        }
    }

    fn prepare(&mut self, context: ProcessContext) {
        self.settings = StereoFeedbackDelaySettings {
            delay_samples: delay_seconds(context) * context.sample_rate,
            feedback: context.param2 * self.feedback_scale,
            saturation_drive: STEREO_DELAY_SATURATION_DRIVE,
            damping_hz: self.damping_hz,
            time_glide_hz: self.time_glide_hz,
        };
    }

    #[inline(never)]
    #[audio_rate]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        self.delay
            .next(left, right, buffer, self.settings, sample_rate)
    }
}

/// Chorus: parameter 1 is the sweep rate and parameter 2 the sweep depth. The
/// right channel's sweep is a quarter cycle behind the left's. At fast rates
/// the whole depth range shrinks, so the pitch swing stays a chorus's rather
/// than a vibrato's.
#[derive(Default)]
struct Chorus {
    delay: SweptDelay,
    settings: SweptDelaySettings,
}

impl Chorus {
    fn prepare(&mut self, context: ProcessContext) {
        let (slowest, fastest) = CHORUS_RATE_RANGE_HZ;
        let (shallowest, deepest) = CHORUS_DEPTH_RANGE_MS;
        let rate_hz = slowest + context.param1 * (fastest - slowest);
        // A sine sweep of depth d at rate f changes the delay at up to 2πfd.
        let depth_limit_ms = 1000.0 * CHORUS_MAX_DELAY_SLOPE / (TAU * rate_hz);
        let depth_scale = (depth_limit_ms / deepest).min(1.0);
        self.settings = SweptDelaySettings {
            rate_hz,
            centre_ms: 18.0,
            depth_ms: (shallowest + context.param2 * (deepest - shallowest)) * depth_scale,
            right_phase_offset: 0.25,
            feedback: None,
        };
    }

    #[inline(never)]
    #[audio_rate]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        self.delay
            .next(left, right, buffer, self.settings, sample_rate)
    }
}

/// Flanger 1 and 2: parameter 1 is the sweep rate and parameter 2 the sweep
/// depth; the two differ in their fixed feedback. The right channel's sweep
/// is half a cycle behind the left's. The wet signal is the swept delay
/// alone, so the comb is deepest at mix 0.5.
struct Flanger {
    delay: SweptDelay,
    feedback: f32,
    settings: SweptDelaySettings,
}

impl Flanger {
    fn new(feedback: f32) -> Self {
        Self {
            delay: SweptDelay::default(),
            feedback,
            settings: SweptDelaySettings::default(),
        }
    }

    fn prepare(&mut self, context: ProcessContext) {
        self.settings = SweptDelaySettings {
            rate_hz: 0.03 + context.param1 * 4.0,
            centre_ms: FLANGER_CENTRE_MS,
            depth_ms: FLANGER_MIN_DEPTH_MS + context.param2 * FLANGER_DEPTH_RANGE_MS,
            right_phase_offset: 0.5,
            feedback: Some(self.feedback),
        };
    }

    #[inline(never)]
    #[audio_rate]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        sample_rate: f32,
    ) -> Option<(f32, f32)> {
        self.delay
            .next(left, right, buffer, self.settings, sample_rate)
    }
}

/// Phaser High, Low and Mst: parameter 1 is the sweep rate and parameter 2
/// the sweep depth; the three differ in their fixed feedback. The notches are
/// deepest at mix 0.5.
struct Phaser {
    phaser: StereoPhaser,
    feedback: f32,
    settings: StereoPhaserSettings,
}

impl Phaser {
    fn new(feedback: f32) -> Self {
        Self {
            phaser: StereoPhaser::default(),
            feedback,
            settings: StereoPhaserSettings::default(),
        }
    }

    fn prepare(&mut self, context: ProcessContext) {
        self.settings = StereoPhaserSettings {
            rate_hz: 0.03 + context.param1 * 5.5,
            depth: context.param2,
            top_hz: PHASER_TOP_HZ,
            bottom_hz: PHASER_BOTTOM_HZ,
            feedback: self.feedback,
        };
    }

    #[inline(never)]
    #[audio_rate]
    fn next(&mut self, left: f32, right: f32, sample_rate: f32) -> (f32, f32) {
        self.phaser.next(left, right, self.settings, sample_rate)
    }
}

/// Reverb: parameter 1 is the decay, and parameter 2 the corner of the
/// low-pass in the tail (higher is brighter).
struct ReverbEffect {
    reverb: SelectableReverb,
    /// The Schroeder takes its feedback, the other reverbs a decay time.
    schroeder: SchroederSettings,
    settings: ReverbSettings,
    /// Wet gain from [`reverb_level`].
    level: f32,
}

impl ReverbEffect {
    fn new(algorithm: ReverbAlgorithm) -> Self {
        let reverb = SelectableReverb::new(algorithm);
        Self {
            level: reverb_level(reverb.algorithm()),
            reverb,
            schroeder: SchroederSettings::default(),
            settings: ReverbSettings::default(),
        }
    }

    fn prepare(&mut self, context: ProcessContext) {
        let damping_hz = one_pole_corner_hz(0.08 + context.param2 * 0.34);
        self.schroeder = SchroederSettings {
            feedback: 0.70 + context.param1 * 0.24,
            damping_hz,
        };
        let (shortest, longest) = REVERB_DECAY_RANGE_SECONDS;
        let range = F32(longest / shortest).ln().as_f32();
        self.settings = ReverbSettings {
            decay_seconds: shortest * F32(context.param1 * range).exp().as_f32(),
            damping_hz,
        };
    }

    #[inline(never)]
    #[audio_rate]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        window: usize,
        sample_rate: f32,
        ctx: &mut RenderContext<'_>,
    ) -> Option<(f32, f32)> {
        // Only the Schroeder exists without the `reverb-*` features.
        #[allow(unreachable_patterns)]
        let wet = match &mut self.reverb {
            SelectableReverb::Schroeder(reverb) => reverb.next(
                left,
                right,
                &mut buffer[..window],
                self.schroeder,
                sample_rate,
                ctx,
            ),
            reverb => reverb.next(left, right, buffer, self.settings, sample_rate, ctx),
        };
        wet.map(|(left, right)| (left * self.level, right * self.level))
    }
}

/// Wet gain that brings each reverb to about the level of the dry signal on
/// sustained chords; on their own they are 2 to 8 dB quieter.
fn reverb_level(algorithm: ReverbAlgorithm) -> f32 {
    match algorithm {
        ReverbAlgorithm::Schroeder => 1.5,
        ReverbAlgorithm::Fdn4 => 1.48,
        ReverbAlgorithm::Fdn8 => 1.41,
        ReverbAlgorithm::Fdn16 => 1.22,
        ReverbAlgorithm::Plate => 2.43,
        ReverbAlgorithm::Hall => 2.19,
        ReverbAlgorithm::Spring => 1.43,
        ReverbAlgorithm::Convolution => 1.74,
    }
}

/// Ring Mod: parameter 1 is the carrier frequency. Below its midpoint
/// parameter 2 leaves the carrier free-running (20 Hz to 2 kHz); above it the
/// carrier tracks the layer's lowest note at 0.25 to 4.25 times its pitch.
#[derive(Default)]
struct RingMod {
    modulator: RingModulator,
    frequency_hz: f32,
}

impl RingMod {
    fn prepare(&mut self, context: ProcessContext) {
        self.frequency_hz = if context.param2 >= 0.5 {
            let note_hz = context.lowest_note.map(midi_to_hz).unwrap_or(110.0);
            // High notes times the ratio can pass Nyquist, where the carrier
            // would fold back to an unrelated frequency.
            (note_hz * (0.25 + context.param1 * 4.0)).min(context.sample_rate * 0.45)
        } else {
            20.0 + context.param1 * 1980.0
        };
    }

    #[inline(never)]
    #[audio_rate]
    fn next(&mut self, left: f32, right: f32, sample_rate: f32) -> (f32, f32) {
        self.modulator
            .next(left, right, self.frequency_hz, sample_rate)
    }
}

/// Distortion: parameter 1 is the drive and parameter 2 the tone.
#[derive(Default)]
struct Distortion {
    saturator: Saturator,
    drive: f32,
    tone_hz: f32,
}

impl Distortion {
    fn prepare(&mut self, context: ProcessContext) {
        self.drive = 1.0 + context.param1 * 40.0;
        self.tone_hz = one_pole_corner_hz(0.03 + context.param2 * 0.55);
    }

    #[inline(never)]
    #[audio_rate]
    fn next(&mut self, left: f32, right: f32, sample_rate: f32) -> (f32, f32) {
        self.saturator
            .next(left, right, self.drive, self.tone_hz, sample_rate)
    }
}

/// HP Filter: parameter 1 sets the cutoff on a logarithmic 20 Hz to 12 kHz
/// curve, and parameter 2 an output gain of 1 to 1.75.
#[derive(Default)]
struct HighPass {
    filter: StereoHighPass,
    cutoff_hz: f32,
    output_gain: f32,
}

impl HighPass {
    fn prepare(&mut self, context: ProcessContext) {
        self.cutoff_hz = high_pass_cutoff(context.param1);
        self.output_gain = 1.0 + context.param2 * 0.75;
    }

    #[inline(never)]
    #[audio_rate]
    fn next(&mut self, left: f32, right: f32, sample_rate: f32) -> (f32, f32) {
        self.filter
            .next(left, right, self.cutoff_hz, self.output_gain, sample_rate)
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

/// The corner, in hertz, of the one-pole low-pass that has `coefficient` at
/// [`CURVES_TUNED_AT_HZ`]. The tone curves were tuned as coefficients at that
/// rate; converting them to hertz keeps them at any other rate.
fn one_pole_corner_hz(coefficient: f32) -> f32 {
    -F32(1.0 - coefficient).ln().as_f32() * CURVES_TUNED_AT_HZ / TAU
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
    use noctum_core::{DEFAULT_SAMPLE_RATE, DEFAULT_TEMPO_BPM, math::TAU};

    use crate::instrument::effects::{
        EffectModulation, EffectParams, EffectType, Effects, EffectsState, EffectsWithMemory,
    };

    use super::{CHORUS_DEPTH_RANGE_MS, CHORUS_MAX_DELAY_SLOPE, Chorus, ProcessContext};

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

        let mut ctx = noctum_core::create_render_context!();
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
            effect_type: EffectType::Bbd,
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
    fn chorus_pitch_swing_stays_within_half_a_semitone() {
        let mut chorus = Chorus::default();
        for rate_step in 0..=20 {
            for depth_step in 0..=20 {
                chorus.prepare(ProcessContext {
                    sample_rate: DEFAULT_SAMPLE_RATE,
                    tempo_bpm: DEFAULT_TEMPO_BPM,
                    param1: rate_step as f32 / 20.0,
                    param2: depth_step as f32 / 20.0,
                    clock_sync: false,
                    lowest_note: None,
                });
                let settings = chorus.settings;
                let slope = TAU * settings.rate_hz * settings.depth_ms * 0.001;
                assert!(
                    slope <= CHORUS_MAX_DELAY_SLOPE * 1.0001,
                    "rate {} Hz, depth {} ms: slope {slope}",
                    settings.rate_hz,
                    settings.depth_ms
                );
            }
        }
        chorus.prepare(ProcessContext {
            sample_rate: DEFAULT_SAMPLE_RATE,
            tempo_bpm: DEFAULT_TEMPO_BPM,
            param1: 0.0,
            param2: 1.0,
            clock_sync: false,
            lowest_note: None,
        });
        assert_eq!(chorus.settings.depth_ms, CHORUS_DEPTH_RANGE_MS.1);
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
        let mut ctx = noctum_core::create_render_context!();
        for _ in 0..frames {
            let (left, right) = effect.next(0.0, 0.0, EffectModulation::default(), None, &mut ctx);
            peak = peak.max(left.abs()).max(right.abs());
        }
        peak
    }

    fn stereo_energy_and_difference(effect: &mut TestEffects, frames: usize) -> (f32, f32) {
        let mut energy = 0.0;
        let mut difference = 0.0;
        let mut ctx = noctum_core::create_render_context!();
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
        let mut ctx = noctum_core::create_render_context!();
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
        let mut ctx = noctum_core::create_render_context!();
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

        let mut ctx = noctum_core::create_render_context!();
        for index in 0..4096 {
            let input = if index < 256 { 0.7 } else { 0.0 };
            effect.next(input, input, EffectModulation::default(), None, &mut ctx);
        }

        let tail_peak = render_silence_peak(&mut effect, 4096);
        assert!(
            tail_peak > 0.001,
            "test setup should leave an audible delay tail, peak {tail_peak}"
        );

        // Each change fades the old algorithm out before the new one starts.
        effect.set_type(EffectType::Distortion);
        render_silence_peak(&mut effect, 1024);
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

        let mut ctx = noctum_core::create_render_context!();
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
    fn switching_effects_keeps_the_knobs_as_the_patch_does() {
        // The patch holds one set of knobs for whichever algorithm is chosen.
        let mut effects = Effects::<64>::new(DEFAULT_SAMPLE_RATE);
        effects.set_type(EffectType::DelayMono);
        effects.set_mix(0.2);
        effects.set_clock_sync(true);
        effects.set_param1(0.3);
        effects.set_param2(0.4);

        effects.set_type(EffectType::Distortion);
        let params = effects.params();
        assert_eq!(params.effect_type, EffectType::Distortion);
        assert_eq!(params.mix, 0.2);
        assert!(params.clock_sync);
        assert_eq!(params.param1, 0.3);
        assert_eq!(params.param2, 0.4);

        effects.set_param1(0.9);
        effects.set_type(EffectType::DelayMono);
        assert_eq!(effects.params().param1, 0.9);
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
        let mut ctx = noctum_core::create_render_context!();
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

        let mut ctx = noctum_core::create_render_context!();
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
        EffectType::Bbd,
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
        let mut ctx = noctum_core::create_render_context!();
        effects.next(left, right, modulation, lowest_note, &mut ctx)
    }

    #[test]
    fn effect_modulation_steps_are_smoothed() {
        // The high-pass removes a constant input, so the dry signal and the
        // wet signal differ by the whole input.
        let mut effects = configured(EffectType::HighPassFilter);
        effects.set_mix(0.0);
        effects.set_param1(1.0);
        let mut previous = (0.0, 0.0);
        for _ in 0..4_800 {
            previous = next_effect(&mut effects, 0.5, 0.5, EffectModulation::default(), None);
        }
        assert!((previous.0 - 0.5).abs() < 1e-3);
        let step = EffectModulation {
            mix: 1.0,
            ..EffectModulation::default()
        };

        let first = next_effect(&mut effects, 0.5, 0.5, step, None);
        assert!((previous.0 - first.0).abs() < 0.005);
        let mut after_five_ms = first;
        for _ in 1..240 {
            after_five_ms = next_effect(&mut effects, 0.5, 0.5, step, None);
        }
        // One time constant: about 63 % of the way from dry to wet.
        assert!((0.17..0.20).contains(&after_five_ms.0), "{after_five_ms:?}");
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
            // Both run the same history: an impulse, a switch to Distortion
            // and back. Only the logical one finds stale samples in memory
            // when it returns.
            let mut logical = configured(effect_type);
            let mut physical = configured(effect_type);
            for effects in [&mut logical, &mut physical] {
                for index in 0..512 {
                    let input = if index == 0 { 0.8 } else { 0.0 };
                    next_effect(
                        effects,
                        input,
                        -input,
                        EffectModulation::default(),
                        Some(60),
                    );
                }
                effects.set_type(EffectType::Distortion);
                for _ in 0..1024 {
                    next_effect(effects, 0.0, 0.0, EffectModulation::default(), Some(60));
                }
            }
            logical.buffer.as_mut().fill(0.375);
            physical.buffer.as_mut().fill(0.0);
            logical.set_type(effect_type);
            physical.set_type(effect_type);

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
    use noctum_core::{DEFAULT_SAMPLE_RATE, dsp::effects::ReverbAlgorithm};

    use crate::instrument::effects::{
        EffectModulation, EffectParams, EffectType, Effects, EffectsWithMemory,
    };

    extern crate std;

    const SAMPLE_RATE: f32 = DEFAULT_SAMPLE_RATE;
    const STATEFUL_TYPES: [EffectType; 11] = [
        EffectType::DelayMono,
        EffectType::DdlStereo,
        EffectType::Bbd,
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
    fn phaser_feedback_does_not_boost_low_frequencies_beyond_8_db() {
        let mut effects = configured(EffectType::PhaserHigh, 1.0, 0.0, 0.0);
        let input = 0.1;
        let (left, _) = run(&mut effects, input, SAMPLE_RATE as usize);
        assert!(
            left.abs() < 2.5 * input,
            "DC gain is {} (expected under 2.5)",
            left / input
        );
    }

    #[test]
    fn flanger_full_mix_does_not_boost_beyond_8_db() {
        let mut effects = configured(EffectType::Flanger1, 1.0, 0.0, 0.5);
        let input = 0.1;
        let (left, _) = run(&mut effects, input, SAMPLE_RATE as usize);
        assert!(
            left.abs() < 2.5 * input,
            "DC gain is {} (expected under 2.5)",
            left / input
        );
    }

    #[test]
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
    fn changing_the_effect_type_does_not_step_the_output() {
        // A 20 Hz carrier, so the ring modulator itself moves slowly.
        let mut effects = configured(EffectType::RingMod, 1.0, 0.0, 0.0);
        let mut previous = run(&mut effects, 0.5, 4_800);
        effects.set_type(EffectType::Distortion);
        let mut largest_step = 0.0f32;
        for _ in 0..4_800 {
            let output = run(&mut effects, 0.5, 1);
            largest_step = largest_step.max((output.0 - previous.0).abs());
            previous = output;
        }
        // A hard switch would step from about 0 to tanh(0.5), about 0.46.
        assert!(largest_step < 0.01, "largest step {largest_step}");
    }

    #[test]
    fn choosing_another_reverb_fades_over_to_it() {
        let mut effects = configured(EffectType::Reverb, 1.0, 0.5, 0.5);
        for algorithm in ReverbAlgorithm::ALL
            .into_iter()
            .skip(1)
            .chain([ReverbAlgorithm::Schroeder])
        {
            let mut previous = run(&mut effects, 0.2, 24_000);
            effects.set_reverb_algorithm(algorithm);
            let mut largest_step = 0.0f32;
            // Long enough for the fade out, not for the new tank to echo.
            for _ in 0..480 {
                let output = run(&mut effects, 0.2, 1);
                largest_step = largest_step.max((output.0 - previous.0).abs());
                previous = output;
            }
            assert!(
                largest_step < 0.05,
                "{}: largest step {largest_step}",
                algorithm.name()
            );
            run(&mut effects, 0.0, 480);
            let mut energy = 0.0;
            run(&mut effects, 0.5, 4_800);
            for _ in 0..4_800 {
                energy += run(&mut effects, 0.0, 1).0.abs();
            }
            assert!(energy > 0.1, "{} has no tail", algorithm.name());
        }
    }

    #[test]
    fn extra_memory_does_not_lengthen_the_delays() {
        let rate = 8_000.0;
        let render = |memory: usize| {
            let mut effects = EffectsWithMemory::new_with_memory(rate, std::vec![0.0f32; memory]);
            effects.set_tempo_bpm(30.0);
            // Four beats at 30 bpm is eight seconds, far past the two held.
            effects.set_params(EffectParams {
                enabled: true,
                effect_type: EffectType::DdlStereo,
                mix: 1.0,
                clock_sync: true,
                param1: 0.0,
                param2: 0.5,
            });
            let mut ctx = noctum_core::create_render_context!();
            (0..24_000)
                .map(|n| {
                    let input = if n < 100 { 0.5 } else { 0.0 };
                    effects.next(input, input, EffectModulation::default(), None, &mut ctx)
                })
                .collect::<std::vec::Vec<_>>()
        };
        assert_eq!(render(16_000), render(96_000));
    }

    #[test]
    fn knob_change_does_not_step_the_output() {
        let mut effects = configured(EffectType::Distortion, 1.0, 0.0, 1.0);
        let before = run(&mut effects, 0.05, 4_800);
        effects.set_param1(1.0);
        let after = run(&mut effects, 0.05, 1);
        assert!(
            (after.0 - before.0).abs() < 0.05,
            "output stepped from {} to {} in one sample",
            before.0,
            after.0
        );
    }

    #[test]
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
        let bottom_ms = crate::instrument::effects::FLANGER_CENTRE_MS
            - (crate::instrument::effects::FLANGER_MIN_DEPTH_MS
                + crate::instrument::effects::FLANGER_DEPTH_RANGE_MS);
        let one_sample_ms = 1000.0 / SAMPLE_RATE;
        assert!(
            bottom_ms > one_sample_ms,
            "the sweep bottom is {bottom_ms} ms"
        );
    }

    #[test]
    fn distortion_tone_time_constant_does_not_depend_on_sample_rate() {
        let at_48k = distortion_rise_seconds(48_000.0);
        let at_24k = distortion_rise_seconds(24_000.0);
        assert!(
            (at_24k / at_48k - 1.0).abs() < 0.1,
            "63% rise takes {at_48k} s at 48 kHz but {at_24k} s at 24 kHz"
        );
    }

    #[test]
    fn phaser_response_does_not_depend_on_sample_rate() {
        let at_48k = phaser_tone_level(48_000.0);
        let at_24k = phaser_tone_level(24_000.0);
        assert!(
            (at_24k / at_48k - 1.0).abs() < 0.06,
            "1 kHz level at mix 0.5 is {at_48k} at 48 kHz but {at_24k} at 24 kHz"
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
        let mut ctx = noctum_core::create_render_context!();
        let mut last = (0.0, 0.0);
        for _ in 0..samples {
            last = effects.next(input, input, EffectModulation::default(), None, &mut ctx);
        }
        last
    }

    #[test]
    fn every_reverb_is_about_as_loud_as_the_dry_signal() {
        for algorithm in ReverbAlgorithm::ALL {
            let mut effects = configured(EffectType::Reverb, 1.0, 0.5, 0.6);
            effects.set_reverb_algorithm(algorithm);
            let level = chord_level_db(&mut effects);
            assert!(level.abs() < 2.5, "{algorithm:?}: {level} dB");
        }
    }

    #[test]
    fn flangers_and_phasers_keep_about_the_level_of_the_dry_signal() {
        for effect_type in [
            EffectType::Flanger1,
            EffectType::Flanger2,
            EffectType::PhaserHigh,
            EffectType::PhaserLow,
            EffectType::PhaserMst,
        ] {
            let mut effects = configured(effect_type, 1.0, 0.5, 0.5);
            let level = chord_level_db(&mut effects);
            assert!(level.abs() < 3.0, "{effect_type:?}: {level} dB");
        }
    }

    #[test]
    fn modulation_effects_keep_about_the_level_halfway() {
        for effect_type in [
            EffectType::Chorus,
            EffectType::Flanger1,
            EffectType::Flanger2,
            EffectType::PhaserHigh,
            EffectType::PhaserLow,
            EffectType::PhaserMst,
            EffectType::RingMod,
        ] {
            let mut effects = configured(effect_type, 0.5, 0.5, 0.5);
            let level = chord_level_db(&mut effects);
            assert!(level.abs() < 3.0, "{effect_type:?}: {level} dB");
        }
    }

    /// Output level in decibels, relative to the input, of a saw triad that
    /// moves to a new root every quarter second.
    fn chord_level_db(effects: &mut Effects<48_000>) -> f32 {
        let mut ctx = noctum_core::create_render_context!();
        let mut phases = [0.0_f32; 3];
        let (mut output_power, mut input_power) = (0.0_f32, 0.0_f32);
        for sample in 0..192_000_usize {
            let root = 36 + (sample / 12_000 * 7) % 36;
            let mut input = 0.0;
            for (phase, interval) in phases.iter_mut().zip([0, 4, 7]) {
                let hz = 440.0 * 2.0_f32.powf(((root + interval) as f32 - 69.0) / 12.0);
                *phase = (*phase + hz / SAMPLE_RATE).fract();
                input += 0.07 * (2.0 * *phase - 1.0);
            }
            let (left, right) =
                effects.next(input, input, EffectModulation::default(), None, &mut ctx);
            if sample >= 48_000 {
                output_power += (left * left + right * right) * 0.5;
                input_power += input * input;
            }
        }
        10.0 * (output_power / input_power).log10()
    }

    #[test]
    fn delay_mix_is_equal_power() {
        for effect_type in [
            EffectType::DelayMono,
            EffectType::DdlStereo,
            EffectType::Bbd,
        ] {
            let mut effects = configured(effect_type, 0.5, 0.4, 0.25);
            // Past the fade-in, and before the first echo: only the dry signal.
            let (left, right) = run(&mut effects, 0.5, 2_400);
            let expected = 0.5 * core::f32::consts::FRAC_1_SQRT_2;
            assert!(
                (left - expected).abs() < 0.002 && (right - expected).abs() < 0.002,
                "{effect_type:?}: {left} {right}, expected {expected}"
            );
        }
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
        let mut ctx = noctum_core::create_render_context!();
        // Let the wet signal fade in on silence first.
        for _ in 0..(sample_rate * 0.05) as usize {
            effects.next(0.0, 0.0, EffectModulation::default(), None, &mut ctx);
        }
        let target = 0.63 * noctum_core::math::F32(0.1).tanh().as_f32();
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

    /// RMS of a 1 kHz sine through a still phaser (depth 0) at mix 0.5, where
    /// the dry and all-pass signals interfere.
    fn phaser_tone_level(sample_rate: f32) -> f32 {
        let mut effects = Effects::<48_000>::new(sample_rate);
        effects.set_params(EffectParams {
            enabled: true,
            effect_type: EffectType::PhaserLow,
            mix: 0.5,
            clock_sync: false,
            param1: 0.0,
            param2: 0.0,
        });
        let mut ctx = noctum_core::create_render_context!();
        let samples = sample_rate as usize;
        let mut sum = 0.0;
        for index in 0..samples {
            let input = noctum_core::math::F32(
                noctum_core::math::TAU * 1_000.0 * index as f32 / sample_rate,
            )
            .sin()
            .as_f32();
            let (left, _) = effects.next(input, input, EffectModulation::default(), None, &mut ctx);
            if index >= samples / 2 {
                sum += left * left;
            }
        }
        (sum / (samples / 2) as f32).sqrt()
    }

    fn non_finite_samples(effects: &mut Effects<48_000>, samples: usize) -> usize {
        let mut ctx = noctum_core::create_render_context!();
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
