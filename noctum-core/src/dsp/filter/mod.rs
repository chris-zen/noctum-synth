//! Heapless runtime-selectable low-pass filter models.

#[cfg(feature = "filter-cascaded-svf")]
mod cascaded_tpt_svf;
mod coefficient_cache;
mod coefficient_math;
mod control;
#[cfg(feature = "filter-ota-cascade")]
mod ota_cascade;
#[cfg(feature = "filter-ota-lite")]
mod ota_lite;
#[cfg(any(test, feature = "fast-math"))]
mod prewarp_table;
#[cfg(any(
    feature = "filter-cascaded-svf",
    feature = "filter-ota-cascade",
    feature = "filter-ota-lite",
    feature = "filter-transistor-ladder",
    feature = "filter-state-variable",
))]
mod resampler;
mod resonance_math;
#[cfg(feature = "filter-state-variable")]
mod state_variable;
#[cfg(any(
    feature = "filter-transistor-ladder",
    feature = "filter-state-variable"
))]
mod tpt_stage;
#[cfg(feature = "filter-transistor-ladder")]
mod transistor_ladder;

use crate::math::vector::unrolled;
use crate::math::{WideF32, vector::Vectorised};

#[cfg(feature = "filter-cascaded-svf")]
use cascaded_tpt_svf::CascadedTptSvf;
#[cfg(feature = "filter-ota-cascade")]
use ota_cascade::OtaCascade;
#[cfg(feature = "filter-ota-lite")]
pub(in crate::dsp) use ota_lite::OtaLite;
#[cfg(feature = "filter-state-variable")]
use state_variable::StateVariable;
#[cfg(feature = "filter-transistor-ladder")]
use transistor_ladder::TransistorLadder;

pub use control::{
    FilterBankModulation, FilterBankTerms, FilterModulation, FilterSettings, FilterTerms,
};

/// Lowest cutoff used when applying filter coefficients after modulation.
pub(crate) const MIN_CUTOFF_HZ: f32 = 20.0;
/// Lowest base cutoff stored on the voice (Prophet program raw 0 ≈ 2 Hz).
/// Key-track / envelope modulation is applied to this base, then the result is
/// clamped to [`MIN_CUTOFF_HZ`] for coefficient calculation.
pub(crate) const MIN_BASE_CUTOFF_HZ: f32 = 1.0;
/// Highest cutoff accepted by every filter model.
pub const MAX_CUTOFF_HZ: f32 = 18_000.0;
/// Highest base cutoff stored on the voice (Prophet program raw 164 ≈ 26.6 kHz).
/// It is above [`MAX_CUTOFF_HZ`] so that negative modulation starts from the true
/// base; the modulated result is what gets clamped to [`MAX_CUTOFF_HZ`].
pub(crate) const MAX_BASE_CUTOFF_HZ: f32 = 27_000.0;
/// Full filter-envelope modulation depth in semitones: 1.25 per tick of the
/// Prophet Env Amount (±127), estimated from recordings of the hardware. The
/// envelope's velocity contribution uses the same depth.
const ENV_DEPTH_SEMITONES: f32 = 1.25 * 127.0;
/// Full audio-rate filter modulation depth in semitones (one octave).
const AUDIO_MOD_DEPTH_SEMITONES: f32 = 12.0;
/// MIDI note that produces zero semitones of filter keyboard tracking.
/// Prophet Key Amount 64 is 1:1; with cutoff raw 0, middle C (MIDI 60) tracks two octaves down.
const KEY_TRACK_REFERENCE_NOTE: f32 = 0.0;
/// Prophet Key Amount max (raw 127) relative to unity at raw 64.
const MAX_KEY_TRACK: f32 = 127.0 / 64.0;

/// Resonance where the Cascaded TPT SVF reference starts to self-oscillate.
/// The analog models each have their own onset, near the top of the knob.
pub const SELF_OSC_RESONANCE_START: f32 = 0.71;
/// Runtime-selectable filter model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FilterType {
    /// Exact unity-gain path for raw oscillator audition.
    PassThrough,
    /// Cascaded trapezoidal SVF reference (introduced in Phase 4).
    CascadedTptSvf,
    /// Saturating OTA cascade with level-dependent drive. Settings saved
    /// with the removed Distributed Newton or Scalar Feedback models load as
    /// this one.
    #[cfg_attr(
        feature = "serde",
        serde(alias = "distributed_newton_tpt", alias = "scalar_feedback_tpt")
    )]
    OtaCascade,
    /// The OTA cascade cut down to one division a sample, for small
    /// processors. Settings saved with the removed Gain-Limited model load as
    /// this one.
    #[cfg_attr(feature = "serde", serde(alias = "gain_limited_tpt"))]
    OtaLite,
    /// Saturating transistor ladder in the Moog style. Settings saved with
    /// the removed Huovilainen ladder load as this one.
    #[cfg_attr(feature = "serde", serde(alias = "huovilainen_ladder"))]
    TransistorLadder,
    /// Saturating state-variable filter in the Oberheim SEM style.
    StateVariable,
}

/// The default is the model compiled into this build, so single-filter feature
/// sets (the Micro firmware) never default to a model that is not enabled.
#[allow(clippy::derivable_impls)]
impl Default for FilterType {
    fn default() -> Self {
        #[cfg(feature = "filter-all")]
        {
            Self::OtaCascade
        }
        #[cfg(all(not(feature = "filter-all"), feature = "filter-cascaded-svf"))]
        {
            Self::CascadedTptSvf
        }
        #[cfg(all(not(feature = "filter-all"), feature = "filter-ota-cascade"))]
        {
            Self::OtaCascade
        }
        #[cfg(all(
            not(feature = "filter-all"),
            feature = "filter-ota-lite",
            not(any(
                feature = "filter-cascaded-svf",
                feature = "filter-ota-cascade",
                feature = "filter-transistor-ladder",
                feature = "filter-state-variable",
            )),
        ))]
        {
            Self::OtaLite
        }
        #[cfg(all(not(feature = "filter-all"), feature = "filter-transistor-ladder"))]
        {
            Self::TransistorLadder
        }
        #[cfg(all(not(feature = "filter-all"), feature = "filter-state-variable"))]
        {
            Self::StateVariable
        }
        #[cfg(all(
            not(feature = "filter-all"),
            feature = "filter-pass-through",
            not(feature = "filter-cascaded-svf"),
            not(feature = "filter-ota-cascade"),
            not(feature = "filter-ota-lite"),
            not(feature = "filter-transistor-ladder"),
            not(feature = "filter-state-variable"),
        ))]
        {
            Self::PassThrough
        }
    }
}

impl FilterType {
    pub const ALL: [Self; 6] = [
        Self::PassThrough,
        Self::OtaCascade,
        Self::OtaLite,
        Self::TransistorLadder,
        Self::StateVariable,
        Self::CascadedTptSvf,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::PassThrough => "Pass Through (Raw)",
            Self::CascadedTptSvf => "Cascaded TPT SVF",
            Self::OtaCascade => "Analog OTA Cascade",
            Self::OtaLite => "Analog OTA Lite",
            Self::TransistorLadder => "Transistor Ladder",
            Self::StateVariable => "State Variable",
        }
    }

    /// Whether this build compiled the model in: the `filter-*` features choose
    /// which models exist, and selecting one that is not there panics.
    pub const fn is_compiled(self) -> bool {
        match self {
            Self::PassThrough => cfg!(feature = "filter-pass-through"),
            Self::CascadedTptSvf => cfg!(feature = "filter-cascaded-svf"),
            Self::OtaCascade => cfg!(feature = "filter-ota-cascade"),
            // See `BankAlgorithmState`.
            Self::OtaLite => cfg!(any(
                feature = "filter-all",
                all(
                    feature = "filter-ota-lite",
                    not(any(
                        feature = "filter-cascaded-svf",
                        feature = "filter-ota-cascade",
                        feature = "filter-transistor-ladder",
                        feature = "filter-state-variable",
                    )),
                ),
            )),
            Self::TransistorLadder => cfg!(feature = "filter-transistor-ladder"),
            Self::StateVariable => cfg!(feature = "filter-state-variable"),
        }
    }

    /// Whether this model has its own implementation in the current phase.
    pub const fn is_implemented(self) -> bool {
        if matches!(self, Self::PassThrough) {
            return cfg!(feature = "filter-pass-through");
        }
        matches!(
            self,
            Self::CascadedTptSvf
                | Self::OtaCascade
                | Self::OtaLite
                | Self::TransistorLadder
                | Self::StateVariable
        )
    }
}

/// Runtime quality setting for nonlinear filter oversampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FilterOversampling {
    Off,
    #[default]
    Auto,
    X2,
    X4,
}

impl FilterOversampling {
    pub const ALL: [Self; 4] = [Self::Off, Self::Auto, Self::X2, Self::X4];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Auto => "Auto",
            Self::X2 => "2x",
            Self::X4 => "4x",
        }
    }

    /// Processing rate over the base rate: always 1 in builds without
    /// `filter-oversampling`.
    pub fn factor(self, sample_rate: f32) -> usize {
        if !cfg!(feature = "filter-oversampling") {
            return 1;
        }
        match self {
            Self::Off => 1,
            Self::Auto if sample_rate >= 176_400.0 => 1,
            Self::Auto if sample_rate >= 88_200.0 => 2,
            Self::Auto => 4,
            Self::X2 => 2,
            Self::X4 => 4,
        }
    }
}

/// Common controls and modulation prepared for one model frame.
#[derive(Clone, Copy)]
pub(crate) struct FilterFrame {
    pub input: WideF32,
    pub cutoff_hz: f32,
    pub cutoff_mod_semitones: WideF32,
    pub cutoff_mod_uniform_semitones: Option<f32>,
    pub resonance_control: WideF32,
    pub shaped_resonance: WideF32,
    pub poles: u8,
    pub oversampling: FilterOversampling,
    pub sample_rate: f32,
    pub static_cutoff: bool,
    /// Identifies a set of controls that stays fixed across samples, when one exists.
    pub coefficient_revision: Option<u32>,
    /// Whether two-pole resonance may self-oscillate (the Peak's 2-pole), or
    /// stops just short of it (the Rev2's).
    pub two_pole_self_oscillation: bool,
    /// Whether the output passes through the Peak's post-filter saturation.
    pub output_saturation: bool,
}

/// [`FilterFrame`] for a vector of `N` registers.
///
/// The per-element terms are vectors; the few decisions that depend on the lanes of
/// one register stay per register.
#[derive(Clone, Copy)]
pub(crate) struct FilterBankFrame<const N: usize> {
    pub input: Vectorised<WideF32, N>,
    pub cutoff_hz: f32,
    pub cutoff_mod_semitones: Vectorised<WideF32, N>,
    pub cutoff_mod_uniform_semitones: [Option<f32>; N],
    pub resonance_control: Vectorised<WideF32, N>,
    pub shaped_resonance: Vectorised<WideF32, N>,
    pub poles: u8,
    pub oversampling: FilterOversampling,
    pub sample_rate: f32,
    pub static_cutoff: [bool; N],
    pub coefficient_revision: [Option<u32>; N],
    pub two_pole_self_oscillation: bool,
    pub output_saturation: bool,
}

impl<const N: usize> FilterBankFrame<N> {
    /// The frame of one register.
    #[inline(always)]
    pub(crate) fn register(&self, register: usize) -> FilterFrame {
        FilterFrame {
            input: self.input.registers()[register],
            cutoff_hz: self.cutoff_hz,
            cutoff_mod_semitones: self.cutoff_mod_semitones.registers()[register],
            cutoff_mod_uniform_semitones: self.cutoff_mod_uniform_semitones[register],
            resonance_control: self.resonance_control.registers()[register],
            shaped_resonance: self.shaped_resonance.registers()[register],
            poles: self.poles,
            oversampling: self.oversampling,
            sample_rate: self.sample_rate,
            static_cutoff: self.static_cutoff[register],
            coefficient_revision: self.coefficient_revision[register],
            two_pole_self_oscillation: self.two_pole_self_oscillation,
            output_saturation: self.output_saturation,
        }
    }

    /// The frame of a single register as a vector of one.
    #[inline(always)]
    pub(crate) fn from_register(frame: FilterFrame) -> FilterBankFrame<1> {
        FilterBankFrame {
            input: Vectorised::from_registers([frame.input]),
            cutoff_hz: frame.cutoff_hz,
            cutoff_mod_semitones: Vectorised::from_registers([frame.cutoff_mod_semitones]),
            cutoff_mod_uniform_semitones: [frame.cutoff_mod_uniform_semitones],
            resonance_control: Vectorised::from_registers([frame.resonance_control]),
            shaped_resonance: Vectorised::from_registers([frame.shaped_resonance]),
            poles: frame.poles,
            oversampling: frame.oversampling,
            sample_rate: frame.sample_rate,
            static_cutoff: [frame.static_cutoff],
            coefficient_revision: [frame.coefficient_revision],
            two_pole_self_oscillation: frame.two_pole_self_oscillation,
            output_saturation: frame.output_saturation,
        }
    }
}

/// A filter model that runs a vector of `N` registers.
pub(crate) trait BankModel<const N: usize> {
    fn reset(&mut self);
    /// Clears the state of one element (`lane` counts across the registers).
    fn reset_lane(&mut self, lane: usize);
    fn invalidate_coefficients(&mut self);
    fn clear_oversampling_state(&mut self);
    fn set_self_osc_pitch_tuning_cents(&mut self, cents: f32);
    fn self_osc_pitch_tuning_cents(&self) -> f32;
    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> Vectorised<WideF32, N>;
}

#[cfg(not(any(
    feature = "filter-all",
    feature = "filter-cascaded-svf",
    feature = "filter-ota-cascade",
    feature = "filter-ota-lite",
    feature = "filter-transistor-ladder",
    feature = "filter-state-variable",
    feature = "filter-pass-through",
)))]
compile_error!(
    "enable exactly one filter feature: filter-cascaded-svf, filter-ota-cascade, \
     filter-ota-lite, filter-transistor-ladder, filter-state-variable, or \
     filter-pass-through (or use filter-all)"
);

#[cfg(all(
    not(feature = "filter-all"),
    feature = "filter-pass-through",
    not(feature = "filter-cascaded-svf"),
    not(feature = "filter-ota-cascade"),
    not(feature = "filter-ota-lite"),
    not(feature = "filter-transistor-ladder"),
    not(feature = "filter-state-variable"),
))]
#[derive(Default)]
struct PassThroughAlgorithm;

#[cfg(all(
    not(feature = "filter-all"),
    feature = "filter-pass-through",
    not(feature = "filter-cascaded-svf"),
    not(feature = "filter-ota-cascade"),
    not(feature = "filter-ota-lite"),
    not(feature = "filter-transistor-ladder"),
    not(feature = "filter-state-variable"),
))]
impl<const N: usize> BankModel<N> for PassThroughAlgorithm {
    fn reset(&mut self) {}

    fn reset_lane(&mut self, _lane: usize) {}

    fn invalidate_coefficients(&mut self) {}

    fn clear_oversampling_state(&mut self) {}

    fn set_self_osc_pitch_tuning_cents(&mut self, _cents: f32) {}

    fn self_osc_pitch_tuning_cents(&self) -> f32 {
        0.0
    }

    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> Vectorised<WideF32, N> {
        frame.input
    }
}

#[cfg(feature = "filter-all")]
enum BankAlgorithmState<const N: usize> {
    CascadedTptSvf(CascadedTptSvf<N>),
    OtaCascade(OtaCascade<N>),
    OtaLite(OtaLite<N>),
    TransistorLadder(TransistorLadder<N>),
    StateVariable(StateVariable<N>),
}

#[cfg(feature = "filter-all")]
macro_rules! with_bank_model {
    ($state:expr, $model:ident => $body:expr) => {
        match $state {
            BankAlgorithmState::CascadedTptSvf($model) => $body,
            BankAlgorithmState::OtaCascade($model) => $body,
            BankAlgorithmState::OtaLite($model) => $body,
            BankAlgorithmState::TransistorLadder($model) => $body,
            BankAlgorithmState::StateVariable($model) => $body,
        }
    };
}

#[cfg(feature = "filter-all")]
impl<const N: usize> BankAlgorithmState<N> {
    fn new(filter_type: FilterType) -> Self {
        match filter_type {
            FilterType::PassThrough => Self::StateVariable(StateVariable::default()),
            FilterType::CascadedTptSvf => Self::CascadedTptSvf(CascadedTptSvf::default()),
            FilterType::OtaCascade => Self::OtaCascade(OtaCascade::default()),
            FilterType::OtaLite => Self::OtaLite(OtaLite::default()),
            FilterType::TransistorLadder => Self::TransistorLadder(TransistorLadder::default()),
            FilterType::StateVariable => Self::StateVariable(StateVariable::default()),
        }
    }

    fn reset(&mut self) {
        with_bank_model!(self, model => BankModel::<N>::reset(model))
    }

    fn reset_lane(&mut self, lane: usize) {
        with_bank_model!(self, model => BankModel::<N>::reset_lane(model, lane))
    }

    fn set_self_osc_pitch_tuning_cents(&mut self, cents: f32) {
        with_bank_model!(self, model => BankModel::<N>::set_self_osc_pitch_tuning_cents(model, cents))
    }

    fn self_osc_pitch_tuning_cents(&self) -> f32 {
        with_bank_model!(self, model => BankModel::<N>::self_osc_pitch_tuning_cents(model))
    }

    fn invalidate_coefficients(&mut self) {
        with_bank_model!(self, model => BankModel::<N>::invalidate_coefficients(model))
    }

    fn clear_oversampling_state(&mut self) {
        with_bank_model!(self, model => BankModel::<N>::clear_oversampling_state(model))
    }

    #[inline(always)]
    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> Vectorised<WideF32, N> {
        with_bank_model!(self, model => BankModel::<N>::process_bank(model, frame))
    }
}

#[cfg(all(not(feature = "filter-all"), feature = "filter-cascaded-svf"))]
struct BankAlgorithmState<const N: usize>(CascadedTptSvf<N>);
#[cfg(all(not(feature = "filter-all"), feature = "filter-ota-cascade"))]
struct BankAlgorithmState<const N: usize>(OtaCascade<N>);
// OTA Lite is also what `FilterResonator` is built of, so an instrument with that
// resonator turns the feature on beside the voice filter model of another one in
// the same program. It is the voice filter only when it is the only model.
#[cfg(all(
    not(feature = "filter-all"),
    feature = "filter-ota-lite",
    not(any(
        feature = "filter-cascaded-svf",
        feature = "filter-ota-cascade",
        feature = "filter-transistor-ladder",
        feature = "filter-state-variable",
    )),
))]
struct BankAlgorithmState<const N: usize>(OtaLite<N>);
#[cfg(all(not(feature = "filter-all"), feature = "filter-transistor-ladder"))]
struct BankAlgorithmState<const N: usize>(TransistorLadder<N>);
#[cfg(all(not(feature = "filter-all"), feature = "filter-state-variable"))]
struct BankAlgorithmState<const N: usize>(StateVariable<N>);
#[cfg(all(
    not(feature = "filter-all"),
    feature = "filter-pass-through",
    not(feature = "filter-cascaded-svf"),
    not(feature = "filter-ota-cascade"),
    not(feature = "filter-ota-lite"),
    not(feature = "filter-transistor-ladder"),
    not(feature = "filter-state-variable"),
))]
struct BankAlgorithmState<const N: usize>(PassThroughAlgorithm);

#[cfg(not(feature = "filter-all"))]
impl<const N: usize> BankAlgorithmState<N> {
    fn new(filter_type: FilterType) -> Self {
        match filter_type {
            #[cfg(feature = "filter-cascaded-svf")]
            FilterType::CascadedTptSvf => Self(Default::default()),
            #[cfg(feature = "filter-ota-cascade")]
            FilterType::OtaCascade => Self(Default::default()),
            #[cfg(all(
                feature = "filter-ota-lite",
                not(any(
                    feature = "filter-cascaded-svf",
                    feature = "filter-ota-cascade",
                    feature = "filter-transistor-ladder",
                    feature = "filter-state-variable",
                )),
            ))]
            FilterType::OtaLite => Self(Default::default()),
            #[cfg(feature = "filter-transistor-ladder")]
            FilterType::TransistorLadder => Self(Default::default()),
            #[cfg(feature = "filter-state-variable")]
            FilterType::StateVariable => Self(Default::default()),
            #[cfg(feature = "filter-pass-through")]
            FilterType::PassThrough => Self(Default::default()),
            _ => panic!("filter model not enabled in this build"),
        }
    }

    fn reset(&mut self) {
        BankModel::<N>::reset(&mut self.0);
    }

    fn reset_lane(&mut self, lane: usize) {
        BankModel::<N>::reset_lane(&mut self.0, lane);
    }

    fn set_self_osc_pitch_tuning_cents(&mut self, cents: f32) {
        BankModel::<N>::set_self_osc_pitch_tuning_cents(&mut self.0, cents);
    }

    fn self_osc_pitch_tuning_cents(&self) -> f32 {
        BankModel::<N>::self_osc_pitch_tuning_cents(&self.0)
    }

    fn invalidate_coefficients(&mut self) {
        BankModel::<N>::invalidate_coefficients(&mut self.0);
    }

    fn clear_oversampling_state(&mut self) {
        BankModel::<N>::clear_oversampling_state(&mut self.0);
    }

    #[inline(always)]
    fn process_bank(&mut self, frame: &FilterBankFrame<N>) -> Vectorised<WideF32, N> {
        BankModel::<N>::process_bank(&mut self.0, frame)
    }
}

/// Four-lane heapless wrapper around the selected filter algorithm.
pub struct Filter {
    filter_type: FilterType,
    settings: FilterSettings,
    poles: u8,
    env_amount: WideF32,
    env_velocity_amount: f32,
    oversampling: FilterOversampling,
    two_pole_self_oscillation: bool,
    output_saturation: bool,
    algorithm: BankAlgorithmState<1>,
}

impl Default for Filter {
    fn default() -> Self {
        Self::new(FilterType::default())
    }
}

impl Filter {
    pub fn new(filter_type: FilterType) -> Self {
        let filter_type = available_filter_type(filter_type);
        Self {
            filter_type,
            settings: FilterSettings::new(),
            poles: 4,
            env_amount: WideF32::ZERO,
            env_velocity_amount: 0.0,
            oversampling: FilterOversampling::Auto,
            two_pole_self_oscillation: false,
            output_saturation: false,
            algorithm: BankAlgorithmState::new(filter_type),
        }
    }

    pub const fn filter_type(&self) -> FilterType {
        self.filter_type
    }

    /// Selects a fresh model state while retaining all common controls.
    pub fn set_filter_type(&mut self, filter_type: FilterType) {
        let filter_type = available_filter_type(filter_type);
        if self.filter_type == filter_type {
            return;
        }
        self.filter_type = filter_type;
        self.algorithm = BankAlgorithmState::new(filter_type);
    }

    pub fn set_cutoff(&mut self, cutoff: f32) {
        self.settings.set_cutoff(cutoff);
        self.algorithm.invalidate_coefficients();
    }

    pub const fn cutoff(&self) -> f32 {
        self.settings.cutoff()
    }

    pub fn set_resonance(&mut self, resonance: f32) {
        self.settings.set_resonance(resonance);
    }

    pub const fn resonance(&self) -> f32 {
        self.settings.resonance()
    }

    pub fn set_poles(&mut self, poles: u8) {
        let poles = if poles <= 2 { 2 } else { 4 };
        if self.poles != poles {
            self.poles = poles;
            self.algorithm.invalidate_coefficients();
        }
    }

    pub fn set_key_track(&mut self, key_track: f32) {
        self.settings.set_key_track(key_track);
    }

    pub fn set_env_amount(&mut self, env_amount: f32) {
        self.env_amount = WideF32::splat(env_amount.clamp(-1.0, 1.0));
    }

    pub fn set_env_amount_lanes(&mut self, env_amount: WideF32) {
        self.env_amount = env_amount.clamp(WideF32::splat(-1.0), WideF32::splat(1.0));
    }

    /// Sets the Prophet filter-envelope velocity contribution.
    ///
    /// Velocity Amount adds an independent, positive envelope-shaped cutoff
    /// contribution; it does not multiply Env Amount. This follows the cutoff
    /// control sum described in the
    /// [Prophet Rev2 User's Guide](https://www.sequential.com/wp-content/uploads/2021/02/Prophet-Rev2-Users-Guide-1.2.4.pdf#page=31)
    /// and the measured
    /// [Rev2 cutoff formula](https://forum.sequential.com/index.php?topic=4444.0).
    pub fn set_env_velocity_amount(&mut self, env_velocity_amount: f32) {
        self.env_velocity_amount = env_velocity_amount.clamp(0.0, 1.0);
    }

    pub fn set_audio_mod(&mut self, audio_mod: f32) {
        self.settings.set_audio_mod(audio_mod);
    }

    pub fn set_oversampling(&mut self, oversampling: FilterOversampling) {
        if self.oversampling != oversampling {
            self.oversampling = oversampling;
            self.algorithm.clear_oversampling_state();
        }
    }

    pub const fn oversampling(&self) -> FilterOversampling {
        self.oversampling
    }

    /// Lets the two-pole mode self-oscillate at the top of the resonance
    /// knob, as the Peak's does; off, it stops just short, as the Rev2's
    /// does. Only the OTA cascade models the difference.
    pub fn set_two_pole_self_oscillation(&mut self, enabled: bool) {
        if self.two_pole_self_oscillation != enabled {
            self.two_pole_self_oscillation = enabled;
            self.algorithm.invalidate_coefficients();
        }
    }

    pub const fn two_pole_self_oscillation(&self) -> bool {
        self.two_pole_self_oscillation
    }

    /// Adds the saturation that follows the Peak's filter: it gives
    /// self-oscillation its harmonics and distorts loud patches. Only the OTA
    /// cascade models it.
    pub fn set_output_saturation(&mut self, enabled: bool) {
        self.output_saturation = enabled;
    }

    pub const fn output_saturation(&self) -> bool {
        self.output_saturation
    }

    pub fn set_self_osc_pitch_tuning_cents(&mut self, cents: f32) {
        self.algorithm.set_self_osc_pitch_tuning_cents(cents);
    }

    pub fn self_osc_pitch_tuning_cents(&self) -> f32 {
        self.algorithm.self_osc_pitch_tuning_cents()
    }

    pub fn reset(&mut self) {
        self.algorithm.reset();
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.algorithm.reset_lane(lane);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(
        &mut self,
        input: WideF32,
        note: WideF32,
        filter_env: WideF32,
        velocity: WideF32,
        osc1_audio: WideF32,
        cutoff_mod_semitones: WideF32,
        resonance_mod: WideF32,
        audio_mod: WideF32,
        sample_rate: f32,
    ) -> WideF32 {
        self.process_inner(
            input,
            note,
            filter_env,
            velocity,
            osc1_audio,
            cutoff_mod_semitones,
            None,
            resonance_mod,
            audio_mod,
            sample_rate,
            self.env_amount,
            self.env_velocity_amount,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn process_inner(
        &mut self,
        input: WideF32,
        note: WideF32,
        filter_env: WideF32,
        velocity: WideF32,
        osc1_audio: WideF32,
        cutoff_mod_semitones: WideF32,
        cutoff_mod_uniform_semitones: Option<f32>,
        resonance_mod: WideF32,
        audio_mod: WideF32,
        sample_rate: f32,
        env_amount: WideF32,
        env_velocity_amount: f32,
    ) -> WideF32 {
        let terms = self.settings.resolve(&FilterModulation {
            note,
            filter_env,
            velocity,
            env_amount,
            env_velocity_amount,
            cutoff_mod_semitones,
            cutoff_mod_uniform_semitones,
            resonance_mod,
            audio_mod,
        });
        self.process_terms(input, osc1_audio, &terms, sample_rate)
    }

    pub(crate) fn process_terms(
        &mut self,
        input: WideF32,
        osc1_audio: WideF32,
        terms: &FilterTerms,
        sample_rate: f32,
    ) -> WideF32 {
        #[cfg(feature = "filter-pass-through")]
        if self.filter_type == FilterType::PassThrough {
            return input;
        }

        if terms.settings.cutoff() != self.settings.cutoff() {
            self.algorithm.invalidate_coefficients();
        }
        self.settings = terms.settings;

        let frame = FilterFrame {
            input,
            cutoff_hz: self.settings.cutoff(),
            cutoff_mod_semitones: terms.cutoff_mod_semitones(osc1_audio),
            cutoff_mod_uniform_semitones: terms.route_uniform_semitones,
            resonance_control: terms.resonance_control,
            shaped_resonance: terms.shaped_resonance,
            poles: self.poles,
            oversampling: self.oversampling,
            sample_rate,
            static_cutoff: terms.static_cutoff,
            coefficient_revision: terms.revision,
            two_pole_self_oscillation: self.two_pole_self_oscillation,
            output_saturation: self.output_saturation,
        };
        self.algorithm
            .process_bank(&FilterBankFrame::<1>::from_register(frame))
            .registers()[0]
    }
}

/// The filter of a vector of `N` registers.
///
/// What the registers share (model, settings, poles, oversampling) is stored and
/// updated once; each register keeps only its own model state, so an element sounds
/// the same whichever register it sits in. Settings changes are broadcast.
pub struct FilterBank<const N: usize> {
    filter_type: FilterType,
    settings: FilterSettings,
    poles: u8,
    oversampling: FilterOversampling,
    two_pole_self_oscillation: bool,
    output_saturation: bool,
    algorithm: BankAlgorithmState<N>,
}

impl<const N: usize> Default for FilterBank<N> {
    fn default() -> Self {
        let filter_type = available_filter_type(FilterType::default());
        Self {
            filter_type,
            settings: FilterSettings::new(),
            poles: 4,
            oversampling: FilterOversampling::Auto,
            two_pole_self_oscillation: false,
            output_saturation: false,
            algorithm: BankAlgorithmState::new(filter_type),
        }
    }
}

impl<const N: usize> FilterBank<N> {
    /// Selects the filter model.
    pub fn set_filter_type(&mut self, filter_type: FilterType) {
        let filter_type = available_filter_type(filter_type);
        if self.filter_type == filter_type {
            return;
        }
        self.filter_type = filter_type;
        self.algorithm = BankAlgorithmState::new(filter_type);
    }

    /// Sets the number of poles (2 or 4).
    pub fn set_poles(&mut self, poles: u8) {
        let poles = if poles <= 2 { 2 } else { 4 };
        if self.poles != poles {
            self.poles = poles;
            self.algorithm.invalidate_coefficients();
        }
    }

    /// Sets the oversampling factor.
    pub fn set_oversampling(&mut self, oversampling: FilterOversampling) {
        if self.oversampling != oversampling {
            self.oversampling = oversampling;
            self.algorithm.clear_oversampling_state();
        }
    }

    /// Lets the two-pole mode self-oscillate at the top of the resonance
    /// knob, as the Peak's does; off, it stops just short, as the Rev2's
    /// does. Only the OTA cascade models the difference.
    pub fn set_two_pole_self_oscillation(&mut self, enabled: bool) {
        if self.two_pole_self_oscillation != enabled {
            self.two_pole_self_oscillation = enabled;
            self.algorithm.invalidate_coefficients();
        }
    }

    /// Adds the saturation that follows the Peak's filter. Only the OTA
    /// cascade models it.
    pub fn set_output_saturation(&mut self, enabled: bool) {
        self.output_saturation = enabled;
    }

    /// Clears the state of one element (`lane` counts across the registers).
    #[cfg(test)]
    pub(crate) fn reset_lane(&mut self, lane: usize) {
        self.algorithm.reset_lane(lane);
    }

    /// Filters one register of voices with already resolved control terms.
    pub fn process_terms(
        &mut self,
        input: Vectorised<WideF32, N>,
        osc1_audio: Vectorised<WideF32, N>,
        terms: &FilterBankTerms<N>,
        sample_rate: f32,
    ) -> Vectorised<WideF32, N> {
        #[cfg(feature = "filter-pass-through")]
        if self.filter_type == FilterType::PassThrough {
            return input;
        }

        if terms.settings.cutoff() != self.settings.cutoff() {
            self.algorithm.invalidate_coefficients();
        }
        self.settings = terms.settings;

        let frame = FilterBankFrame {
            input,
            cutoff_hz: self.settings.cutoff(),
            cutoff_mod_semitones: Vectorised::from_registers(unrolled(|register| {
                terms.cutoff_mod_semitones(register, osc1_audio.registers()[register])
            })),
            cutoff_mod_uniform_semitones: terms.route_uniform_semitones,
            resonance_control: terms.resonance_control,
            shaped_resonance: terms.shaped_resonance,
            poles: self.poles,
            oversampling: self.oversampling,
            sample_rate,
            static_cutoff: terms.static_cutoff,
            coefficient_revision: terms.revision,
            two_pole_self_oscillation: self.two_pole_self_oscillation,
            output_saturation: self.output_saturation,
        };
        self.algorithm.process_bank(&frame)
    }
}

#[inline]
fn available_filter_type(filter_type: FilterType) -> FilterType {
    if matches!(filter_type, FilterType::PassThrough) && !cfg!(feature = "filter-pass-through") {
        FilterType::default()
    } else {
        filter_type
    }
}

/// Compatibility alias for existing callers.
pub type LadderFilter = Filter;

fn shape_resonance_control(value: WideF32) -> WideF32 {
    let mut values = value.to_array();
    for value in &mut values {
        *value = shape_resonance_scalar(*value);
    }
    WideF32::new(values)
}

fn shape_resonance_scalar(value: f32) -> f32 {
    resonance_math::shape(value.clamp(0.0, 1.0))
}

fn all_lanes_near_zero(value: WideF32) -> bool {
    value.abs().simd_lt(WideF32::splat(f32::EPSILON)).all()
}

#[cfg(all(test, feature = "filter-pass-through"))]
mod pass_through_tests {
    use super::{Filter, FilterOversampling, FilterType};
    use crate::math::WideF32;

    #[test]
    fn pass_through_is_bit_exact_under_ignored_controls_and_modulation() {
        let mut filter = Filter::new(FilterType::PassThrough);
        filter.set_cutoff(317.0);
        filter.set_resonance(1.0);
        filter.set_poles(2);
        filter.set_key_track(1.0);
        filter.set_env_amount(-1.0);
        filter.set_env_velocity_amount(1.0);
        filter.set_audio_mod(1.0);
        filter.set_oversampling(FilterOversampling::X4);
        filter.reset();
        filter.reset_lane(0);

        let mut random = 0x6d2b_79f5_u32;
        for frame in 0..1_024 {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            let input = WideF32::new(core::array::from_fn(|lane| {
                if frame == 0 && lane == 0 {
                    -0.0
                } else if frame == 0 && lane == 1 {
                    f32::MAX
                } else {
                    let bits = random.wrapping_add((lane as u32).wrapping_mul(0x9e37_79b9));
                    (bits as i32 as f32) * (0.75 / i32::MAX as f32)
                }
            }));
            let output = filter.process(
                input,
                WideF32::new(core::array::from_fn(|lane| 12.0 + lane as f32 * 31.0)),
                WideF32::new(core::array::from_fn(|lane| {
                    lane as f32 / WideF32::LANES as f32
                })),
                WideF32::splat(0.73),
                WideF32::splat(-0.91),
                WideF32::splat(47.0),
                WideF32::splat(-0.31),
                WideF32::splat(0.88),
                48_000.0,
            );
            assert_eq!(
                output.to_array().map(f32::to_bits),
                input.to_array().map(f32::to_bits)
            );
        }
    }

    #[test]
    fn pass_through_impulse_has_zero_latency_and_no_tail() {
        let mut filter = Filter::new(FilterType::PassThrough);
        for frame in 0..64 {
            let input = WideF32::splat(if frame == 0 { 1.0 } else { 0.0 });
            let output = filter.process(
                input,
                WideF32::splat(60.0),
                WideF32::ZERO,
                WideF32::splat(1.0),
                WideF32::ZERO,
                WideF32::ZERO,
                WideF32::ZERO,
                WideF32::ZERO,
                48_000.0,
            );
            assert_eq!(output.to_array(), input.to_array());
        }
    }
}

#[cfg(all(test, not(feature = "filter-all")))]
mod embedded_tests {
    use super::{FilterType, LadderFilter};
    use crate::math::WideF32;

    #[test]
    fn the_compiled_filter_processes_silence() {
        let mut filter = LadderFilter::default();
        let out = filter.process(
            WideF32::ZERO,
            WideF32::splat(60.0),
            WideF32::ZERO,
            WideF32::splat(1.0),
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            44_100.0,
        );
        assert!(out.to_array().iter().all(|sample| sample.is_finite()));
    }

    #[cfg(not(feature = "filter-pass-through"))]
    #[test]
    fn unavailable_pass_through_falls_back_to_the_normal_default() {
        let filter = LadderFilter::new(FilterType::PassThrough);
        assert_eq!(filter.filter_type(), FilterType::default());
    }
}

#[cfg(all(test, feature = "filter-all"))]
mod tests {
    use super::{
        ENV_DEPTH_SEMITONES, Filter, FilterModulation, FilterOversampling, FilterSettings,
        FilterType, LadderFilter, MIN_BASE_CUTOFF_HZ, SELF_OSC_RESONANCE_START,
    };
    use crate::math::WideF32;
    use crate::tuning::midi_to_hz;

    extern crate std;
    use super::{CascadedTptSvf, OtaCascade, OtaLite, StateVariable, TransistorLadder, resampler};
    use std::vec::Vec;

    fn process(
        filter: &mut LadderFilter,
        input: WideF32,
        note: WideF32,
        sample_rate: f32,
    ) -> WideF32 {
        process_modulated(
            filter,
            input,
            note,
            WideF32::ZERO,
            WideF32::splat(1.0),
            WideF32::ZERO,
            sample_rate,
        )
    }

    #[test]
    #[cfg(feature = "serde")]
    fn settings_naming_a_removed_model_load_as_its_replacement() {
        for (saved, expected) in [
            ("distributed_newton_tpt", FilterType::OtaCascade),
            ("scalar_feedback_tpt", FilterType::OtaCascade),
            ("gain_limited_tpt", FilterType::OtaLite),
            ("huovilainen_ladder", FilterType::TransistorLadder),
            ("ota_cascade", FilterType::OtaCascade),
            ("state_variable", FilterType::StateVariable),
        ] {
            let loaded: FilterType = serde_json::from_str(&std::format!("\"{saved}\"")).unwrap();
            assert_eq!(loaded, expected, "{saved}");
        }
    }

    #[test]
    fn switching_filter_type_resets_state_and_retains_common_controls() {
        let mut switched = Filter::new(FilterType::CascadedTptSvf);
        switched.set_cutoff(930.0);
        switched.set_resonance(0.64);
        switched.set_poles(2);
        switched.set_key_track(0.55);
        switched.set_env_amount(-0.4);
        switched.set_env_velocity_amount(0.7);
        switched.set_audio_mod(0.45);
        switched.set_oversampling(FilterOversampling::Off);

        for _ in 0..64 {
            let _ = switched.process(
                WideF32::splat(0.2),
                WideF32::splat(64.0),
                WideF32::splat(0.3),
                WideF32::splat(0.8),
                WideF32::splat(-0.25),
                WideF32::splat(3.0),
                WideF32::splat(0.02),
                WideF32::splat(0.1),
                48_000.0,
            );
        }
        switched.set_filter_type(FilterType::TransistorLadder);

        let mut fresh = Filter::new(FilterType::TransistorLadder);
        fresh.set_cutoff(930.0);
        fresh.set_resonance(0.64);
        fresh.set_poles(2);
        fresh.set_key_track(0.55);
        fresh.set_env_amount(-0.4);
        fresh.set_env_velocity_amount(0.7);
        fresh.set_audio_mod(0.45);
        fresh.set_oversampling(FilterOversampling::Off);

        let args = (
            WideF32::splat(0.2),
            WideF32::splat(64.0),
            WideF32::splat(0.3),
            WideF32::splat(0.8),
            WideF32::splat(-0.25),
            WideF32::splat(3.0),
            WideF32::splat(0.02),
            WideF32::splat(0.1),
        );
        let switched_output = switched.process(
            args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7, 48_000.0,
        );
        let fresh_output = fresh.process(
            args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7, 48_000.0,
        );

        assert_eq!(switched.filter_type(), FilterType::TransistorLadder);
        assert_eq!(switched_output, fresh_output);
    }

    fn process_modulated(
        filter: &mut LadderFilter,
        input: WideF32,
        note: WideF32,
        filter_env: WideF32,
        velocity: WideF32,
        osc1_audio: WideF32,
        sample_rate: f32,
    ) -> WideF32 {
        filter.process(
            input,
            note,
            filter_env,
            velocity,
            osc1_audio,
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            sample_rate,
        )
    }

    #[test]
    fn static_filter_cache_tracks_control_and_sample_rate_changes_exactly() {
        let mut reused = LadderFilter::default();
        reused.set_cutoff(600.0);
        reused.set_resonance(0.2);
        for _ in 0..32 {
            process(
                &mut reused,
                WideF32::splat(0.1),
                WideF32::splat(60.0),
                44_100.0,
            );
        }

        reused.reset();
        reused.set_cutoff(2_400.0);
        reused.set_resonance(0.6);

        let mut fresh = LadderFilter::default();
        fresh.set_cutoff(2_400.0);
        fresh.set_resonance(0.6);

        for index in 0..128 {
            let input = WideF32::splat(if index % 2 == 0 { 0.2 } else { -0.15 });
            let reused_output = process(&mut reused, input, WideF32::splat(60.0), 48_000.0);
            let fresh_output = process(&mut fresh, input, WideF32::splat(60.0), 48_000.0);
            assert_eq!(reused_output, fresh_output);
        }
    }

    /// Measure steady-state RMS response at a given frequency using a small
    /// test signal to stay in the linear region.
    fn measure_response(
        filter: &mut LadderFilter,
        freq: f32,
        cutoff: f32,
        resonance: f32,
        poles: u8,
        sample_rate: f32,
        amplitude: f32,
    ) -> f32 {
        let dt = 1.0 / sample_rate;
        let omega = 2.0 * std::f32::consts::PI * freq;
        let settle = (sample_rate * 0.1) as usize;
        let measure = (sample_rate * 0.03) as usize;

        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(poles);

        let mut phase = 0.0f32;
        for _ in 0..settle {
            let input = WideF32::splat(phase.sin() * amplitude);
            let _ = process(filter, input, WideF32::splat(60.0), sample_rate);
            phase += omega * dt;
        }

        let mut sum_sq = 0.0f32;
        for _ in 0..measure {
            let input = WideF32::splat(phase.sin() * amplitude);
            let out = process(filter, input, WideF32::splat(60.0), sample_rate);
            sum_sq += out.to_array()[0].powi(2);
            phase += omega * dt;
        }
        (sum_sq / measure as f32).sqrt()
    }

    fn measure_projected_gain(
        filter: &mut LadderFilter,
        freq: f32,
        cutoff: f32,
        resonance: f32,
        poles: u8,
        sample_rate: f32,
        amplitude: f32,
    ) -> f32 {
        let dt = 1.0 / sample_rate;
        let omega = 2.0 * std::f32::consts::PI * freq;
        let settle = (sample_rate * 0.1) as usize;
        let measure = (sample_rate * 0.05) as usize;

        filter.reset();
        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(poles);

        let mut phase = 0.0f32;
        for _ in 0..settle {
            let input = WideF32::splat(phase.sin() * amplitude);
            let _ = process(filter, input, WideF32::splat(60.0), sample_rate);
            phase += omega * dt;
        }

        let mut sin_sum = 0.0f32;
        let mut cos_sum = 0.0f32;
        for _ in 0..measure {
            let sin = phase.sin();
            let cos = phase.cos();
            let input = WideF32::splat(sin * amplitude);
            let out = process(filter, input, WideF32::splat(60.0), sample_rate).to_array()[0];
            sin_sum += out * sin;
            cos_sum += out * cos;
            phase += omega * dt;
        }

        let output_amp = 2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / measure as f32;
        output_amp / amplitude
    }

    fn measure_projected_gain_for_configured_note(
        filter: &mut LadderFilter,
        freq: f32,
        note: f32,
        sample_rate: f32,
        amplitude: f32,
    ) -> f32 {
        let dt = 1.0 / sample_rate;
        let omega = 2.0 * std::f32::consts::PI * freq;
        let settle = (sample_rate * 0.1) as usize;
        let measure = (sample_rate * 0.05) as usize;

        filter.reset();

        let mut phase = 0.0f32;
        for _ in 0..settle {
            let input = WideF32::splat(phase.sin() * amplitude);
            let _ = process(filter, input, WideF32::splat(note), sample_rate);
            phase += omega * dt;
        }

        let mut sin_sum = 0.0f32;
        let mut cos_sum = 0.0f32;
        for _ in 0..measure {
            let sin = phase.sin();
            let cos = phase.cos();
            let input = WideF32::splat(sin * amplitude);
            let out = process(filter, input, WideF32::splat(note), sample_rate).to_array()[0];
            sin_sum += out * sin;
            cos_sum += out * cos;
            phase += omega * dt;
        }

        let output_amp = 2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / measure as f32;
        output_amp / amplitude
    }

    fn measure_modulated_response(
        filter: &mut LadderFilter,
        freq: f32,
        note: f32,
        filter_env: f32,
        osc1_audio: f32,
        sample_rate: f32,
        amplitude: f32,
    ) -> f32 {
        let dt = 1.0 / sample_rate;
        let omega = 2.0 * std::f32::consts::PI * freq;
        let settle = (sample_rate * 0.1) as usize;
        let measure = (sample_rate * 0.03) as usize;
        let note = WideF32::splat(note);
        let filter_env = WideF32::splat(filter_env);
        let osc1_audio = WideF32::splat(osc1_audio);

        let mut phase = 0.0f32;
        for _ in 0..settle {
            let input = WideF32::splat(phase.sin() * amplitude);
            let _ = process_modulated(
                filter,
                input,
                note,
                filter_env,
                WideF32::splat(1.0),
                osc1_audio,
                sample_rate,
            );
            phase += omega * dt;
        }

        let mut sum_sq = 0.0f32;
        for _ in 0..measure {
            let input = WideF32::splat(phase.sin() * amplitude);
            let out = process_modulated(
                filter,
                input,
                note,
                filter_env,
                WideF32::splat(1.0),
                osc1_audio,
                sample_rate,
            );
            sum_sq += out.to_array()[0].powi(2);
            phase += omega * dt;
        }
        (sum_sq / measure as f32).sqrt()
    }

    #[cfg(feature = "wide-4")]
    fn measure_velocity_lane_response(
        filter: &mut LadderFilter,
        freq: f32,
        velocities: [f32; WideF32::LANES],
        sample_rate: f32,
        amplitude: f32,
    ) -> [f32; WideF32::LANES] {
        let dt = 1.0 / sample_rate;
        let omega = 2.0 * std::f32::consts::PI * freq;
        let settle = (sample_rate * 0.1) as usize;
        let measure = (sample_rate * 0.03) as usize;
        let note = WideF32::splat(60.0);
        let filter_env = WideF32::splat(1.0);
        let velocity = WideF32::new(velocities);
        let osc1_audio = WideF32::ZERO;

        let mut phase = 0.0f32;
        for _ in 0..settle {
            let input = WideF32::splat(phase.sin() * amplitude);
            let _ = process_modulated(
                filter,
                input,
                note,
                filter_env,
                velocity,
                osc1_audio,
                sample_rate,
            );
            phase += omega * dt;
        }

        let mut sum_sq = [0.0; WideF32::LANES];
        for _ in 0..measure {
            let input = WideF32::splat(phase.sin() * amplitude);
            let out = process_modulated(
                filter,
                input,
                note,
                filter_env,
                velocity,
                osc1_audio,
                sample_rate,
            )
            .to_array();
            for lane in 0..WideF32::LANES {
                sum_sq[lane] += out[lane].powi(2);
            }
            phase += omega * dt;
        }

        sum_sq.map(|sum| (sum / measure as f32).sqrt())
    }

    #[derive(Debug, Clone, Copy)]
    struct ResponseSummary {
        peak_abs: f32,
        energy: f32,
        zero_crossings: usize,
    }

    fn summarize_response(samples: &[f32]) -> ResponseSummary {
        let mut peak_abs = 0.0f32;
        let mut energy = 0.0f32;
        let mut zero_crossings = 0usize;
        let mut prev = 0.0f32;
        // Crossings of a tail 60 dB below the peak are not ringing: the
        // oversampling decimator's transition band rings near -80 dB.
        let floor = samples
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()))
            * 1.0e-3;

        for &sample in samples {
            peak_abs = peak_abs.max(sample.abs());
            energy += sample * sample;
            if prev < -floor && sample >= 0.0 {
                zero_crossings += 1;
            }
            prev = sample;
        }

        ResponseSummary {
            peak_abs,
            energy,
            zero_crossings,
        }
    }

    fn render_impulse_response(
        filter: &mut LadderFilter,
        cutoff: f32,
        resonance: f32,
        poles: u8,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        filter.reset();
        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(poles);

        (0..frames)
            .map(|i| {
                let input = if i == 0 { 1.0 } else { 0.0 };
                process(
                    filter,
                    WideF32::splat(input),
                    WideF32::splat(60.0),
                    sample_rate,
                )
                .to_array()[0]
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_sine_sweep(
        filter: &mut LadderFilter,
        cutoff: f32,
        resonance: f32,
        poles: u8,
        start_freq: f32,
        end_freq: f32,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        filter.reset();
        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(poles);

        let mut phase = 0.0f32;
        (0..frames)
            .map(|i| {
                let t = i as f32 / frames.max(1) as f32;
                let freq = start_freq + (end_freq - start_freq) * t;
                phase += 2.0 * std::f32::consts::PI * freq / sample_rate;
                let input = phase.sin() * 0.1;
                process(
                    filter,
                    WideF32::splat(input),
                    WideF32::splat(60.0),
                    sample_rate,
                )
                .to_array()[0]
            })
            .collect()
    }

    fn render_cutoff_sweep(
        filter: &mut LadderFilter,
        input_freq: f32,
        start_cutoff: f32,
        end_cutoff: f32,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        filter.reset();
        filter.set_resonance(0.2);
        filter.set_poles(4);

        let mut phase = 0.0f32;
        (0..frames)
            .map(|i| {
                let t = i as f32 / frames.max(1) as f32;
                filter.set_cutoff(start_cutoff + (end_cutoff - start_cutoff) * t);
                phase += 2.0 * std::f32::consts::PI * input_freq / sample_rate;
                let input = phase.sin() * 0.1;
                process(
                    filter,
                    WideF32::splat(input),
                    WideF32::splat(60.0),
                    sample_rate,
                )
                .to_array()[0]
            })
            .collect()
    }

    fn render_resonance_sweep(
        filter: &mut LadderFilter,
        input_freq: f32,
        cutoff: f32,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        filter.reset();
        filter.set_cutoff(cutoff);
        filter.set_poles(4);

        let mut phase = 0.0f32;
        (0..frames)
            .map(|i| {
                let t = i as f32 / frames.max(1) as f32;
                filter.set_resonance(t);
                phase += 2.0 * std::f32::consts::PI * input_freq / sample_rate;
                let input = phase.sin() * 0.05;
                process(
                    filter,
                    WideF32::splat(input),
                    WideF32::splat(60.0),
                    sample_rate,
                )
                .to_array()[0]
            })
            .collect()
    }

    fn render_self_oscillation(
        filter: &mut LadderFilter,
        cutoff: f32,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        render_self_oscillation_with_note(filter, cutoff, 60.0, 0.0, sample_rate, frames)
    }

    fn render_self_oscillation_with_note(
        filter: &mut LadderFilter,
        cutoff: f32,
        note: f32,
        key_track: f32,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        render_self_oscillation_with_note_and_tuning(
            filter,
            cutoff,
            note,
            key_track,
            default_tuning_cents(),
            sample_rate,
            frames,
        )
    }

    fn render_self_oscillation_with_note_and_tuning(
        filter: &mut LadderFilter,
        cutoff: f32,
        note: f32,
        key_track: f32,
        tuning_cents: f32,
        sample_rate: f32,
        frames: usize,
    ) -> Vec<f32> {
        filter.reset();
        filter.set_cutoff(cutoff);
        filter.set_resonance(1.0);
        filter.set_poles(4);
        filter.set_key_track(key_track);
        filter.set_self_osc_pitch_tuning_cents(tuning_cents);

        (0..frames)
            .map(|_| {
                process(filter, WideF32::ZERO, WideF32::splat(note), sample_rate).to_array()[0]
            })
            .collect()
    }

    fn measure_projected_component(samples: &[f32], freq: f32, sample_rate: f32) -> f32 {
        let omega = 2.0 * std::f32::consts::PI * freq / sample_rate;
        let mut phase = 0.0f32;
        let mut sin_sum = 0.0f32;
        let mut cos_sum = 0.0f32;

        for &sample in samples {
            let sin = phase.sin();
            let cos = phase.cos();
            sin_sum += sample * sin;
            cos_sum += sample * cos;
            phase += omega;
        }

        2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / samples.len().max(1) as f32
    }

    fn fold_frequency(freq: f32, sample_rate: f32) -> f32 {
        let nyquist = sample_rate * 0.5;
        let period = sample_rate;
        let folded = freq.rem_euclid(period);
        if folded > nyquist {
            period - folded
        } else {
            folded
        }
    }

    fn estimate_frequency_from_positive_crossings(samples: &[f32], sample_rate: f32) -> f32 {
        let mut crossings = 0usize;
        let mut first_crossing = None;
        let mut last_crossing = None;
        let mut prev = samples.first().copied().unwrap_or(0.0);

        for (index, &sample) in samples.iter().enumerate().skip(1) {
            if prev < 0.0 && sample >= 0.0 {
                crossings += 1;
                first_crossing.get_or_insert(index);
                last_crossing = Some(index);
            }
            prev = sample;
        }

        let Some(first) = first_crossing else {
            return 0.0;
        };
        let Some(last) = last_crossing else {
            return 0.0;
        };
        if crossings < 2 || last <= first {
            return 0.0;
        }

        (crossings - 1) as f32 * sample_rate / (last - first) as f32
    }

    /// The default model's own self-oscillation trim.
    fn default_tuning_cents() -> f32 {
        LadderFilter::default().self_osc_pitch_tuning_cents()
    }

    fn estimate_self_oscillation_pitch_hz(
        cutoff: f32,
        note: f32,
        key_track: f32,
        tuning_cents: f32,
        sample_rate: f32,
    ) -> f32 {
        estimate_excited_self_oscillation_pitch_hz(
            cutoff,
            note,
            key_track,
            tuning_cents,
            sample_rate,
        )
    }

    fn estimate_excited_self_oscillation_pitch_hz(
        cutoff: f32,
        note: f32,
        key_track: f32,
        tuning_cents: f32,
        sample_rate: f32,
    ) -> f32 {
        estimate_model_self_oscillation_pitch_hz(
            FilterType::default(),
            cutoff,
            note,
            key_track,
            tuning_cents,
            sample_rate,
        )
    }

    fn estimate_model_self_oscillation_pitch_hz(
        filter_type: FilterType,
        cutoff: f32,
        note: f32,
        key_track: f32,
        tuning_cents: f32,
        sample_rate: f32,
    ) -> f32 {
        let mut filter = LadderFilter::new(filter_type);
        filter.reset();
        filter.set_cutoff(cutoff);
        filter.set_resonance(1.0);
        filter.set_poles(4);
        filter.set_key_track(key_track);
        filter.set_self_osc_pitch_tuning_cents(tuning_cents);

        for _ in 0..128 {
            let _ = process(
                &mut filter,
                WideF32::splat(0.1),
                WideF32::splat(note),
                sample_rate,
            );
        }

        let mut samples = Vec::with_capacity(24_000);
        for _ in 0..24_000 {
            samples.push(
                process(
                    &mut filter,
                    WideF32::ZERO,
                    WideF32::splat(note),
                    sample_rate,
                )
                .to_array()[0],
            );
        }

        estimate_frequency_from_positive_crossings(&samples[8_000..], sample_rate)
    }

    fn measure_self_oscillation_tail_energy(resonance: f32, cutoff: f32, sample_rate: f32) -> f32 {
        let mut filter = LadderFilter::default();
        filter.set_cutoff(cutoff);
        filter.set_resonance(resonance);
        filter.set_poles(4);

        for _ in 0..128 {
            let _ = process(
                &mut filter,
                WideF32::splat(0.1),
                WideF32::splat(60.0),
                sample_rate,
            );
        }

        let mut energy = 0.0;
        for i in 0..18_000 {
            let out = process(
                &mut filter,
                WideF32::ZERO,
                WideF32::splat(60.0),
                sample_rate,
            )
            .to_array()[0];
            assert!(out.is_finite(), "NaN/Inf at i={i}");
            if i >= 14_000 {
                energy += out * out;
            }
        }

        energy
    }

    #[test]
    fn test_dc_gain_is_unity() {
        let mut f = LadderFilter::default();
        for _ in 0..5000 {
            let out = process(&mut f, WideF32::splat(1.0), WideF32::splat(60.0), 44100.0);
            let val = out.to_array()[0];
            assert!(val.is_finite() && val.abs() < 5.0, "DC out of range: {val}");
        }
        let out = process(&mut f, WideF32::splat(1.0), WideF32::splat(60.0), 44100.0);
        let val = out.to_array()[0];
        assert!((val - 1.0).abs() < 0.3, "DC gain should be ~1.0, got {val}");
    }

    #[test]
    fn test_cutoff_control_opens_filter() {
        let sr = 44100.0;
        let mut closed = LadderFilter::default();
        let mut open = LadderFilter::default();
        let closed_amp = measure_response(&mut closed, 2000.0, 500.0, 0.0, 4, sr, 0.1);
        let open_amp = measure_response(&mut open, 2000.0, 5000.0, 0.0, 4, sr, 0.1);

        assert!(
            open_amp > closed_amp * 10.0,
            "higher cutoff should pass more high-frequency energy: closed={closed_amp:.4} open={open_amp:.4}"
        );
    }

    #[test]
    fn test_four_pole_attenuates_more_than_two_pole() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let mut f4 = LadderFilter::default();
        let mut f2 = LadderFilter::default();
        let amp4 = measure_response(&mut f4, 4000.0, cutoff, 0.0, 4, sr, 0.1);
        let amp2 = measure_response(&mut f2, 4000.0, cutoff, 0.0, 2, sr, 0.1);
        assert!(
            amp4 < amp2,
            "4-pole ({amp4:.4}) should attenuate more than 2-pole ({amp2:.4})"
        );
    }

    #[test]
    fn test_two_pole_rolls_off() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let mut f = LadderFilter::default();
        let amp1k = measure_response(&mut f, 1000.0, cutoff, 0.0, 2, sr, 0.1);
        let amp4k = measure_response(&mut f, 4000.0, cutoff, 0.0, 2, sr, 0.1);
        assert!(
            amp4k < amp1k,
            "2-pole should attenuate above cutoff: 1k={amp1k:.4} 4k={amp4k:.4}"
        );
    }

    #[test]
    fn test_two_pole_resonates_without_self_oscillation() {
        let sr = 44100.0;
        let mut flat_filter = LadderFilter::default();
        let mut resonant_filter = LadderFilter::default();
        let flat = render_impulse_response(&mut flat_filter, 1000.0, 0.0, 2, sr, 4096);
        let resonant = render_impulse_response(&mut resonant_filter, 1000.0, 1.0, 2, sr, 4096);
        let flat_summary = summarize_response(&flat);
        let resonant_summary = summarize_response(&resonant);
        // A unit impulse rings to about 0.14 at the default model's Q of 25; a
        // self-oscillating loop would reach full level.
        assert!(
            resonant_summary.zero_crossings > flat_summary.zero_crossings
                && resonant_summary.peak_abs < 0.25,
            "2-pole resonance should add ringing without self-oscillation: flat={flat_summary:?} res={resonant_summary:?}"
        );

        let mut f = LadderFilter::default();
        f.set_cutoff(440.0);
        f.set_resonance(1.0);
        f.set_poles(2);
        for _ in 0..10 {
            let _ = process(&mut f, WideF32::splat(0.5), WideF32::splat(60.0), sr);
        }

        let mut first_energy = 0.0f32;
        let mut last_energy = 0.0f32;
        for i in 0..12000 {
            let out = process(&mut f, WideF32::ZERO, WideF32::splat(60.0), sr);
            let val = out.to_array()[0];
            assert!(val.is_finite(), "NaN/Inf at i={i}");
            if i < 1024 {
                first_energy += val * val;
            } else if i >= 10976 {
                last_energy += val * val;
            }
        }
        assert!(
            last_energy < first_energy * 0.1,
            "2-pole mode should decay rather than self-oscillate: first={first_energy:.6} last={last_energy:.6}"
        );
    }

    #[test]
    fn test_resonance_creates_peak() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let mut f_flat = LadderFilter::default();
        let mut f_res = LadderFilter::default();
        let amp_flat = measure_response(&mut f_flat, 1000.0, cutoff, 0.0, 4, sr, 0.1);
        let amp_res = measure_response(&mut f_res, 1000.0, cutoff, 1.0, 4, sr, 0.1);
        assert!(
            amp_res > amp_flat * 4.0,
            "resonance should boost near cutoff: flat={amp_flat:.4} res={amp_res:.4}"
        );
    }

    #[test]
    fn test_four_pole_resonance_compensates_low_frequency_loss() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let mut flat = LadderFilter::default();
        let mut resonant = LadderFilter::default();
        let flat_amp = measure_response(&mut flat, 100.0, cutoff, 0.0, 4, sr, 0.02);
        let resonant_amp = measure_response(&mut resonant, 100.0, cutoff, 0.8, 4, sr, 0.02);
        let ratio = resonant_amp / flat_amp;

        assert!(
            (0.95..=1.25).contains(&ratio),
            "4-pole bass compensation should keep low-frequency response near unity: flat={flat_amp:.4} resonant={resonant_amp:.4} ratio={ratio:.3}"
        );
    }

    #[test]
    fn test_four_pole_resonance_compensation_survives_musical_level() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let amplitude = 0.35;
        let mut flat = LadderFilter::default();
        let mut resonant = LadderFilter::default();
        let flat_amp = measure_response(&mut flat, 100.0, cutoff, 0.0, 4, sr, amplitude);
        let resonant_amp = measure_response(&mut resonant, 100.0, cutoff, 0.8, 4, sr, amplitude);
        let ratio = resonant_amp / flat_amp;

        assert!(
            (0.9..=1.25).contains(&ratio),
            "4-pole bass compensation should stay near unity at musical signal levels: flat={flat_amp:.4} resonant={resonant_amp:.4} ratio={ratio:.3}"
        );
        assert!(
            resonant_amp.is_finite() && resonant_amp < amplitude * 4.0,
            "4-pole bass compensation should stay bounded at musical signal levels: resonant={resonant_amp:.4}"
        );
    }

    #[test]
    fn test_max_resonance_open_filter_passband_stays_near_unity() {
        let sr = 44100.0;
        let cutoff = 18000.0;
        let freq = 1000.0;
        let mut flat = LadderFilter::default();
        let mut resonant = LadderFilter::default();
        for amplitude in [0.02, 0.35] {
            let flat_gain = measure_projected_gain(&mut flat, freq, cutoff, 0.0, 4, sr, amplitude);
            let resonant_gain =
                measure_projected_gain(&mut resonant, freq, cutoff, 1.0, 4, sr, amplitude);
            let ratio = resonant_gain / flat_gain;
            let db = 20.0 * ratio.log10();

            // The default model oscillates at full level here, and its bass
            // compensation follows the resonance VCA's gain through each cycle.
            // The Peak's passband read up to +2 dB against its own reference.
            assert!(
                (-1.5..=1.5).contains(&db),
                "max-resonance open filter passband should stay near unity at amplitude {amplitude}: flat={flat_gain:.4} resonant={resonant_gain:.4} ratio={ratio:.3} db={db:.2}"
            );
        }
    }

    #[test]
    fn test_resonance_peak_survives_self_oscillation_threshold() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let freq = cutoff;
        let amplitude = 0.05;
        for (below_resonance, above_resonance) in [(0.89, 0.91), (0.955, 0.975)] {
            let mut below = LadderFilter::default();
            let mut above = LadderFilter::default();
            let below_gain =
                measure_projected_gain(&mut below, freq, cutoff, below_resonance, 4, sr, amplitude);
            let above_gain =
                measure_projected_gain(&mut above, freq, cutoff, above_resonance, 4, sr, amplitude);
            let ratio = above_gain / below_gain;

            assert!(
                ratio > 0.75,
                "resonance peak should not collapse across resonance {below_resonance:.3}->{above_resonance:.3}: below={below_gain:.4} above={above_gain:.4} ratio={ratio:.3}"
            );
        }
    }

    #[test]
    fn test_self_oscillation_threshold_response_transition_is_smooth() {
        let sr = 44100.0;
        let cutoff = 6214.0;
        let note = 48.0;
        let probe_freq = 11_380.0;
        let amplitude = 0.02;
        let mut at_threshold = LadderFilter::default();
        let mut just_above = LadderFilter::default();

        for filter in [&mut at_threshold, &mut just_above] {
            filter.set_cutoff(cutoff);
            filter.set_poles(4);
            filter.set_key_track(1.0);
        }
        at_threshold.set_resonance(SELF_OSC_RESONANCE_START);
        just_above.set_resonance(SELF_OSC_RESONANCE_START + 0.01);

        let threshold_gain = measure_projected_gain_for_configured_note(
            &mut at_threshold,
            probe_freq,
            note,
            sr,
            amplitude,
        );
        let above_gain = measure_projected_gain_for_configured_note(
            &mut just_above,
            probe_freq,
            note,
            sr,
            amplitude,
        );
        let db_delta = 20.0 * (above_gain / threshold_gain.max(1.0e-9)).log10();

        assert!(
            db_delta.abs() < 0.75,
            "self-oscillation threshold should not abruptly move the resonant response: threshold={threshold_gain:.6} above={above_gain:.6} delta={db_delta:.2}dB"
        );
    }

    #[test]
    fn test_max_resonance_keeps_cutoff_peak() {
        let sr = 44100.0;
        let cutoff = 1000.0;
        let max_resonance_freq =
            estimate_self_oscillation_pitch_hz(cutoff, 60.0, 0.0, default_tuning_cents(), sr);
        let amplitude = 0.02;
        let mut pre_self_osc = LadderFilter::default();
        let mut max_resonance = LadderFilter::default();
        let pre_gain = measure_projected_gain(
            &mut pre_self_osc,
            cutoff,
            cutoff,
            SELF_OSC_RESONANCE_START - 0.02,
            4,
            sr,
            amplitude,
        );
        let max_gain = measure_projected_gain(
            &mut max_resonance,
            max_resonance_freq,
            cutoff,
            1.0,
            4,
            sr,
            amplitude,
        );
        let ratio = max_gain / pre_gain;

        assert!(
            ratio > 0.55 && max_gain > 5.5,
            "max resonance should keep a strong calibrated cutoff peak: pre={pre_gain:.4} max={max_gain:.4} ratio={ratio:.3}"
        );
    }

    #[test]
    fn test_filter_measurement_helpers_generate_finite_summaries() {
        let sr = 44100.0;
        let mut impulse_filter = LadderFilter::default();
        let impulse = render_impulse_response(&mut impulse_filter, 1000.0, 0.4, 4, sr, 2048);
        let impulse_summary = summarize_response(&impulse);
        assert!(impulse_summary.peak_abs > 0.0 && impulse_summary.peak_abs < 2.0);
        assert!(impulse_summary.energy.is_finite() && impulse_summary.energy > 0.0);

        let mut sine_filter = LadderFilter::default();
        let sine_sweep =
            render_sine_sweep(&mut sine_filter, 1200.0, 0.35, 4, 100.0, 4000.0, sr, 2048);
        let sine_summary = summarize_response(&sine_sweep);
        assert!(sine_summary.energy.is_finite() && sine_summary.energy > 0.0);

        let mut cutoff_filter = LadderFilter::default();
        let cutoff_sweep = render_cutoff_sweep(&mut cutoff_filter, 2500.0, 300.0, 6000.0, sr, 2048);
        let cutoff_summary = summarize_response(&cutoff_sweep);
        assert!(cutoff_summary.energy.is_finite() && cutoff_summary.energy > 0.0);

        let mut resonance_filter = LadderFilter::default();
        let resonance_sweep =
            render_resonance_sweep(&mut resonance_filter, 1000.0, 1000.0, sr, 2048);
        let resonance_summary = summarize_response(&resonance_sweep);
        assert!(resonance_summary.energy.is_finite() && resonance_summary.peak_abs < 5.0);

        let mut self_osc_filter = LadderFilter::default();
        let self_osc = render_self_oscillation(&mut self_osc_filter, 440.0, sr, 60_000);
        let self_osc_summary = summarize_response(&self_osc[58_000..]);
        assert!(self_osc_summary.peak_abs.is_finite() && self_osc_summary.peak_abs < 5.0);
        assert!(
            self_osc_summary.zero_crossings > 5,
            "self-oscillation helper should capture an oscillating tail: {self_osc_summary:?}"
        );
    }

    #[test]
    fn set_cutoff_preserves_prophet_program_zero_base() {
        let mut filter = LadderFilter::default();
        filter.set_cutoff(2.043_95);
        assert!(
            (filter.cutoff() - 2.043_95).abs() < 0.001,
            "base cutoff must keep Prophet raw 0 (~2 Hz) so key-track/env modulate from the true base"
        );
        filter.set_cutoff(0.5);
        assert_eq!(filter.cutoff(), MIN_BASE_CUTOFF_HZ);
    }

    // Cutoffs and key tracking as the Prophet Rev2 stores them, written as the
    // values that `noctum-core`'s callers get from the Prophet unit conversions:
    // `cutoff_raw_to_hz(raw)` is `440 * 2^((raw - 93) / 12)` and
    // `key_track_from_raw(raw)` is `raw / 64`. `noctum-hesper` has a test that
    // keeps these literals equal to the conversions.
    const CUTOFF_RAW_0_HZ: f32 = 2.043_949_8;
    const CUTOFF_RAW_24_HZ: f32 = 8.175_799;
    const CUTOFF_RAW_93_HZ: f32 = 440.0;
    const KEY_TRACK_NONE: f32 = 0.0;
    const KEY_TRACK_UNITY: f32 = 1.0;

    #[test]
    fn stored_cutoff_and_key_amount_resolve_to_the_measured_frequencies() {
        // (cutoff in Hz, key tracking, MIDI note, effective cutoff in Hz)
        let cases = [
            (CUTOFF_RAW_93_HZ, KEY_TRACK_NONE, 36_u8, 440.0),
            (CUTOFF_RAW_93_HZ, KEY_TRACK_NONE, 84, 440.0),
            (CUTOFF_RAW_0_HZ, KEY_TRACK_UNITY, 60, midi_to_hz(36)),
            (CUTOFF_RAW_24_HZ, KEY_TRACK_UNITY, 60, midi_to_hz(60)),
            (CUTOFF_RAW_24_HZ, KEY_TRACK_UNITY, 72, midi_to_hz(72)),
        ];

        for (cutoff, key_track, note, expected_hz) in cases {
            let mut settings = FilterSettings::new();
            settings.set_cutoff(cutoff);
            settings.set_key_track(key_track);
            let terms = settings.resolve(&FilterModulation {
                note: WideF32::splat(f32::from(note)),
                filter_env: WideF32::ZERO,
                velocity: WideF32::ZERO,
                env_amount: WideF32::ZERO,
                env_velocity_amount: 0.0,
                cutoff_mod_semitones: WideF32::ZERO,
                cutoff_mod_uniform_semitones: None,
                resonance_mod: WideF32::ZERO,
                audio_mod: WideF32::ZERO,
            });
            let actual_hz = terms.cutoff_hz().to_array()[0];

            assert!(
                (actual_hz / expected_hz - 1.0).abs() < 1.0e-3,
                "cutoff {cutoff} Hz, key tracking {key_track}, note {note}: \
                 expected {expected_hz} Hz, got {actual_hz} Hz"
            );
        }
    }

    #[test]
    fn test_key_tracking_opens_cutoff_for_higher_notes() {
        let sr = 44100.0;
        let mut low_note = LadderFilter::default();
        low_note.set_cutoff(40.0);
        low_note.set_key_track(1.0);

        let mut high_note = LadderFilter::default();
        high_note.set_cutoff(40.0);
        high_note.set_key_track(1.0);

        let low_amp = measure_modulated_response(&mut low_note, 2500.0, 48.0, 0.0, 0.0, sr, 0.1);
        let high_amp = measure_modulated_response(&mut high_note, 2500.0, 72.0, 0.0, 0.0, sr, 0.1);

        assert!(
            high_amp > low_amp * 2.0,
            "key tracking should open cutoff for high notes: low={low_amp:.4} high={high_amp:.4}"
        );
    }

    #[test]
    fn test_two_pole_modulated_cutoff_ignores_self_oscillation_pitch_trim() {
        let sr = 44100.0;
        let mut normal_trim = LadderFilter::default();
        let mut exaggerated_trim = LadderFilter::default();

        for filter in [&mut normal_trim, &mut exaggerated_trim] {
            filter.set_poles(2);
            filter.set_cutoff(700.0);
            filter.set_resonance(1.0);
            filter.set_key_track(1.0);
        }
        exaggerated_trim.set_self_osc_pitch_tuning_cents(1200.0);

        let normal_amp =
            measure_modulated_response(&mut normal_trim, 2500.0, 72.0, 0.0, 0.0, sr, 0.1);
        let exaggerated_amp =
            measure_modulated_response(&mut exaggerated_trim, 2500.0, 72.0, 0.0, 0.0, sr, 0.1);
        let ratio = exaggerated_amp / normal_amp.max(1.0e-9);

        assert!(
            (0.995..=1.005).contains(&ratio),
            "2-pole mode should ignore self-oscillation pitch trim even on the modulated cutoff path: normal={normal_amp:.6} exaggerated={exaggerated_amp:.6} ratio={ratio:.6}"
        );
    }

    #[test]
    fn test_prophet_reference_key_tracking_pushes_c4_self_oscillation_high() {
        let sr = 44100.0;
        let mut filter = LadderFilter::default();
        let base_cutoff_hz = 444.0 / 64.0 * 8.0;
        let samples =
            render_self_oscillation_with_note(&mut filter, base_cutoff_hz, 60.0, 1.0, sr, 70_000);
        let pitch_hz = estimate_frequency_from_positive_crossings(&samples[50_000..], sr);

        assert!(
            (1750.0..=2050.0).contains(&pitch_hz),
            "max key tracking at C4 should move Prophet-offset self-oscillation near the measured 1.9 kHz region, got {pitch_hz:.2} Hz"
        );
    }

    #[test]
    fn test_filter_envelope_amount_modulates_cutoff() {
        let sr = 44100.0;
        let mut closed = LadderFilter::default();
        closed.set_cutoff(400.0);
        closed.set_env_amount(1.0);

        let mut opened = LadderFilter::default();
        opened.set_cutoff(400.0);
        opened.set_env_amount(1.0);

        let closed_amp = measure_modulated_response(&mut closed, 3000.0, 60.0, 0.0, 0.0, sr, 0.1);
        let opened_amp = measure_modulated_response(&mut opened, 3000.0, 60.0, 1.0, 0.0, sr, 0.1);

        assert!(
            opened_amp > closed_amp * 4.0,
            "positive filter EG amount should open cutoff: closed={closed_amp:.4} opened={opened_amp:.4}"
        );
    }

    #[test]
    fn test_prophet_env_amount_depth_is_one_semitone_per_tick() {
        let sr = 44100.0;
        let base_hz = 200.0;
        let env_amount = 12.0 / ENV_DEPTH_SEMITONES;

        let mut closed = LadderFilter::default();
        closed.set_cutoff(base_hz);
        closed.set_resonance(1.0);
        closed.set_poles(4);
        closed.set_env_amount(env_amount);
        closed.set_self_osc_pitch_tuning_cents(default_tuning_cents());

        let mut opened = LadderFilter::default();
        opened.set_cutoff(base_hz);
        opened.set_resonance(1.0);
        opened.set_poles(4);
        opened.set_env_amount(env_amount);
        opened.set_self_osc_pitch_tuning_cents(default_tuning_cents());

        let closed_samples: Vec<f32> = (0..70_000)
            .map(|_| {
                process_modulated(
                    &mut closed,
                    WideF32::ZERO,
                    WideF32::splat(60.0),
                    WideF32::ZERO,
                    WideF32::splat(1.0),
                    WideF32::ZERO,
                    sr,
                )
                .to_array()[0]
            })
            .collect();
        let opened_samples: Vec<f32> = (0..70_000)
            .map(|_| {
                process_modulated(
                    &mut opened,
                    WideF32::ZERO,
                    WideF32::splat(60.0),
                    WideF32::splat(1.0),
                    WideF32::splat(1.0),
                    WideF32::ZERO,
                    sr,
                )
                .to_array()[0]
            })
            .collect();

        let closed_hz = estimate_frequency_from_positive_crossings(&closed_samples[50_000..], sr);
        let opened_hz = estimate_frequency_from_positive_crossings(&opened_samples[50_000..], sr);
        let ratio = opened_hz / closed_hz;

        assert!(
            (1.9..=2.1).contains(&ratio),
            "Env Amount +12 should raise self-osc by one octave (ratio≈2), got closed={closed_hz:.2} opened={opened_hz:.2} ratio={ratio:.3}"
        );
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn test_filter_velocity_adds_envelope_depth_per_lane() {
        let sr = 44100.0;
        let mut filter = LadderFilter::default();
        filter.set_cutoff(400.0);
        filter.set_env_amount(0.0);
        filter.set_env_velocity_amount(1.0);

        let amps =
            measure_velocity_lane_response(&mut filter, 3000.0, [0.0, 0.25, 0.5, 1.0], sr, 0.1);

        // The top two lanes both open well past 3 kHz, where the default
        // model's minimum resonance leaves a passband ripple of about 0.1 dB.
        assert!(
            amps[0] < amps[1] && amps[1] < amps[2] && amps[2] < amps[3] * 1.02,
            "filter velocity should open cutoff monotonically per lane, amps={amps:?}"
        );
        assert!(
            amps[3] > amps[0] * 4.0,
            "filter velocity should open the envelope with Env Amount zero, amps={amps:?}"
        );
    }

    #[test]
    fn test_audio_mod_modulates_cutoff_from_osc1() {
        let sr = 44100.0;
        let mut negative = LadderFilter::default();
        negative.set_cutoff(1000.0);
        negative.set_audio_mod(1.0);

        let mut positive = LadderFilter::default();
        positive.set_cutoff(1000.0);
        positive.set_audio_mod(1.0);

        let negative_amp =
            measure_modulated_response(&mut negative, 2500.0, 60.0, 0.0, -1.0, sr, 0.1);
        let positive_amp =
            measure_modulated_response(&mut positive, 2500.0, 60.0, 0.0, 1.0, sr, 0.1);

        assert!(
            positive_amp > negative_amp * 3.0,
            "positive Osc1 audio mod should open cutoff relative to negative mod: negative={negative_amp:.4} positive={positive_amp:.4}"
        );
    }

    #[test]
    fn audio_mod_full_depth_shifts_cutoff_one_octave() {
        let sr = 44100.0;
        let base_cutoff = 1000.0;
        let probe_hz = 420.0;

        let mut lowered = LadderFilter::default();
        lowered.set_cutoff(base_cutoff);
        lowered.set_audio_mod(1.0);
        lowered.set_resonance(0.0);

        let mut raised = LadderFilter::default();
        raised.set_cutoff(base_cutoff);
        raised.set_audio_mod(1.0);
        raised.set_resonance(0.0);

        let neg_gain = measure_modulated_response(&mut lowered, probe_hz, 60.0, 0.0, -1.0, sr, 0.1);
        let pos_gain =
            measure_modulated_response(&mut raised, probe_hz * 4.0, 60.0, 0.0, 1.0, sr, 0.1);
        let ratio = neg_gain / pos_gain.max(1.0e-9);

        assert!(
            (0.65..=1.35).contains(&ratio),
            "full audio mod should move the passband by one octave: neg={neg_gain:.4} pos={pos_gain:.4} ratio={ratio:.3}"
        );
    }

    #[test]
    fn unity_key_track_zero_cutoff_maps_c4_to_c2() {
        let sr = 44100.0;
        let cutoff = CUTOFF_RAW_0_HZ;
        let key_track = KEY_TRACK_UNITY;
        let c2_hz = midi_to_hz(36);
        let pitch =
            estimate_self_oscillation_pitch_hz(cutoff, 60.0, key_track, default_tuning_cents(), sr);

        assert!(
            (pitch - c2_hz).abs() / c2_hz < 0.15,
            "Key Amount 64 + Cutoff 0 at C4 should self-oscillate near C2: pitch={pitch:.2}Hz c2={c2_hz:.2}Hz"
        );
    }

    #[test]
    fn play_the_filter_recipe_tracks_played_intervals() {
        let sr = 44100.0;
        let cutoff = CUTOFF_RAW_24_HZ;
        let key_track = KEY_TRACK_UNITY;
        assert!((key_track - 1.0).abs() < f32::EPSILON);

        let c3 =
            estimate_self_oscillation_pitch_hz(cutoff, 48.0, key_track, default_tuning_cents(), sr);
        let c4 =
            estimate_self_oscillation_pitch_hz(cutoff, 60.0, key_track, default_tuning_cents(), sr);
        let g4 =
            estimate_self_oscillation_pitch_hz(cutoff, 67.0, key_track, default_tuning_cents(), sr);
        let octave_ratio = c4 / c3.max(1.0e-6);
        let fifth_ratio = g4 / c4.max(1.0e-6);
        let expected_fifth = 2.0_f32.powf(7.0 / 12.0);

        assert!(
            (1.85..=2.15).contains(&octave_ratio),
            "Key Amount 64 + Cutoff 24 should track one octave C3->C4: {c3:.1}Hz -> {c4:.1}Hz ratio={octave_ratio:.3}"
        );
        assert!(
            (expected_fifth - 0.08..=expected_fifth + 0.08).contains(&fifth_ratio),
            "Key Amount 64 + Cutoff 24 should track a fifth C4->G4: {c4:.1}Hz -> {g4:.1}Hz ratio={fifth_ratio:.3} expected={expected_fifth:.3}"
        );
    }

    #[test]
    fn test_max_resonance_self_oscillates_without_blowing_up() {
        let sr = 44100.0;
        let cutoff = 440.0;
        let resonance = 1.0;
        let mut f = LadderFilter::default();
        f.set_cutoff(cutoff);
        f.set_resonance(resonance);

        // Brief impulse
        for _ in 0..10 {
            let _ = process(&mut f, WideF32::splat(0.5), WideF32::splat(60.0), sr);
        }

        let mut prev = 0.0f32;
        let mut zero_crossings = 0usize;
        let mut max_abs = 0.0f32;
        let mut first_energy = 0.0f32;
        let mut last_energy = 0.0f32;
        for i in 0..12000 {
            let out = process(&mut f, WideF32::ZERO, WideF32::splat(60.0), sr);
            let val = out.to_array()[0];
            max_abs = max_abs.max(val.abs());
            if i < 1024 {
                first_energy += val * val;
            } else if i >= 10976 {
                last_energy += val * val;
            }
            if prev < 0.0 && val >= 0.0 {
                zero_crossings += 1;
            }
            prev = val;
        }

        assert!(
            zero_crossings > 5,
            "max resonance should ring after an impulse, got {zero_crossings} crossings"
        );
        assert!(max_abs < 5.0, "self-oscillation blew up: {max_abs:.4}");
        assert!(
            last_energy > first_energy * 0.5,
            "max resonance should sustain instead of decay: first={first_energy:.6} last={last_energy:.6}"
        );
    }

    #[test]
    fn test_max_resonance_self_oscillation_starts_from_silence() {
        let sr = 44100.0;
        let mut f = LadderFilter::default();
        f.set_cutoff(440.0);
        f.set_resonance(1.0);

        let mut first_energy = 0.0f32;
        let mut last_energy = 0.0f32;
        let mut max_abs = 0.0f32;
        for i in 0..60000 {
            let out = process(&mut f, WideF32::ZERO, WideF32::splat(60.0), sr);
            let val = out.to_array()[0];
            assert!(val.is_finite(), "NaN/Inf at i={i}");
            max_abs = max_abs.max(val.abs());
            if i < 2048 {
                first_energy += val * val;
            } else if i >= 57952 {
                last_energy += val * val;
            }
        }

        assert!(
            last_energy > first_energy * 100.0 && last_energy > 1.0e-8,
            "self-oscillation should grow from seeded silence: first={first_energy:.12} last={last_energy:.12}"
        );
        assert!(
            max_abs < 5.0,
            "seeded self-oscillation blew up: {max_abs:.4}"
        );
        assert!(
            max_abs > 0.25,
            "seeded self-oscillation should reach an audible level: {max_abs:.4}"
        );
    }

    #[test]
    fn test_max_resonance_self_oscillation_harmonics_stay_subtle() {
        let sr = 44100.0;
        let mut f = LadderFilter::default();
        f.set_cutoff(440.0);
        f.set_resonance(1.0);

        let mut samples = Vec::with_capacity(70_000);
        for _ in 0..70_000 {
            samples.push(process(&mut f, WideF32::ZERO, WideF32::splat(60.0), sr).to_array()[0]);
        }
        let tail = &samples[50_000..];
        let fundamental_hz = estimate_frequency_from_positive_crossings(tail, sr);
        let fundamental = measure_projected_component(tail, fundamental_hz, sr);
        let second = measure_projected_component(tail, fundamental_hz * 2.0, sr);
        let third = measure_projected_component(tail, fundamental_hz * 3.0, sr);
        let strongest_harmonic = second.max(third);
        let ratio = strongest_harmonic / fundamental.max(1.0e-9);

        assert!(
            ratio < 0.02,
            "self-oscillation harmonics should stay subtle: fundamental_hz={fundamental_hz:.2} fundamental={fundamental:.4} second={second:.4} third={third:.4} ratio={ratio:.3}"
        );
    }

    #[test]
    fn test_below_self_oscillation_threshold_decays() {
        let sr = 44100.0;
        let mut f = LadderFilter::default();
        f.set_cutoff(440.0);
        f.set_resonance(SELF_OSC_RESONANCE_START - 0.02);

        for _ in 0..10 {
            let _ = process(&mut f, WideF32::splat(0.5), WideF32::splat(60.0), sr);
        }

        let mut first_energy = 0.0f32;
        let mut last_energy = 0.0f32;
        for i in 0..12000 {
            let out = process(&mut f, WideF32::ZERO, WideF32::splat(60.0), sr);
            let val = out.to_array()[0];
            assert!(val.is_finite(), "NaN/Inf at i={i}");
            if i < 1024 {
                first_energy += val * val;
            } else if i >= 10976 {
                last_energy += val * val;
            }
        }

        assert!(
            last_energy < first_energy,
            "below self-oscillation threshold should decay: first={first_energy:.6} last={last_energy:.6}"
        );
    }

    #[test]
    fn test_self_oscillation_spans_wide_resonance_range_and_level_rises() {
        let sr = 44100.0;
        let cutoff = 440.0;
        let below =
            measure_self_oscillation_tail_energy(SELF_OSC_RESONANCE_START - 0.02, cutoff, sr);
        let onset =
            measure_self_oscillation_tail_energy(SELF_OSC_RESONANCE_START + 0.02, cutoff, sr);
        let mid = measure_self_oscillation_tail_energy(0.85, cutoff, sr);
        let max = measure_self_oscillation_tail_energy(1.0, cutoff, sr);

        assert!(
            onset > below * 2.0,
            "self-oscillation should begin soon after resonance start {SELF_OSC_RESONANCE_START:.2}: below={below:.6} onset={onset:.6}"
        );
        assert!(
            mid > onset * 1.5 && max > mid * 1.5,
            "self-oscillation level should rise across the resonance range: onset={onset:.6} mid={mid:.6} max={max:.6}"
        );
    }

    #[test]
    #[cfg(not(feature = "wide-1"))]
    fn test_simd_lanes_equal() {
        let mut f = LadderFilter::default();
        f.set_cutoff(500.0);
        f.set_resonance(0.3);
        let sr = 44100.0;
        for _ in 0..1000 {
            let input = WideF32::splat(0.5);
            let out = process(&mut f, input, WideF32::splat(60.0), sr);
            let arr = out.to_array();
            for i in 1..WideF32::LANES {
                assert!(
                    (arr[i] - arr[0]).abs() < 1e-5,
                    "SIMD lane {i} diverged: {} vs {}",
                    arr[i],
                    arr[0]
                );
            }
        }
    }

    #[test]
    fn test_output_stays_bounded() {
        let mut f = LadderFilter::default();
        let sr = 44100.0;
        let mut phase = 0.0f32;
        for i in 0..10000 {
            let freq = if i < 2500 {
                100.0
            } else if i < 5000 {
                1000.0
            } else if i < 7500 {
                5000.0
            } else {
                10000.0
            };
            let res = if i < 2500 {
                0.0
            } else if i < 5000 {
                0.5
            } else if i < 7500 {
                0.9
            } else {
                1.0
            };
            let input = WideF32::splat(phase.sin());
            f.set_cutoff(2000.0);
            f.set_resonance(res);
            let out = process(&mut f, input, WideF32::splat(60.0), sr);
            let val = out.to_array()[0];
            assert!(val.is_finite(), "NaN/Inf at i={i} res={res} freq={freq}");
            assert!(
                val.abs() < 30.0,
                "output exploded to {val} at i={i} res={res} freq={freq}"
            );
            phase += 2.0 * std::f32::consts::PI * freq / sr;
        }
    }

    #[test]
    fn test_high_cutoff_high_resonance_stays_bounded() {
        let mut f = LadderFilter::default();
        let sr = 44100.0;
        let mut phase = 0.0f32;
        f.set_cutoff(18000.0);
        f.set_resonance(1.0);

        let mut max_abs = 0.0f32;
        for i in 0..20000 {
            let input = WideF32::splat((phase.sin() * 0.5) + ((phase * 0.37).sin() * 0.25));
            let out = process(&mut f, input, WideF32::splat(84.0), sr);
            let val = out.to_array()[0];
            assert!(val.is_finite(), "NaN/Inf at i={i}");
            max_abs = max_abs.max(val.abs());
            phase += 2.0 * std::f32::consts::PI * 8000.0 / sr;
        }

        assert!(
            max_abs < 5.0,
            "high cutoff/high resonance should stay bounded, peak {max_abs:.4}"
        );
    }

    #[test]
    #[cfg(feature = "filter-oversampling")]
    fn test_filter_oversampling_auto_resolution() {
        assert_eq!(FilterOversampling::Off.factor(44_100.0), 1);
        assert_eq!(FilterOversampling::Auto.factor(44_100.0), 4);
        assert_eq!(FilterOversampling::Auto.factor(48_000.0), 4);
        assert_eq!(FilterOversampling::Auto.factor(96_000.0), 2);
        assert_eq!(FilterOversampling::Auto.factor(192_000.0), 1);
        assert_eq!(FilterOversampling::X2.factor(192_000.0), 2);
        assert_eq!(FilterOversampling::X4.factor(192_000.0), 4);
    }

    #[test]
    fn test_filter_oversampling_keeps_the_linear_response() {
        // The resampler is flat across the audio band, so below the nonlinear
        // region oversampling must not change the level in the pass band or
        // at the resonance. (Deep in the stop band the base-rate filter is
        // bent by the bilinear warp near Nyquist, which oversampling reduces.)
        let sr = 44_100.0;
        let cutoff = 1_800.0;
        for (poles, resonance) in [(2, 1.0), (4, SELF_OSC_RESONANCE_START - 0.02)] {
            for freq in [330.0, cutoff] {
                let mut off = LadderFilter::default();
                let mut x4 = LadderFilter::default();
                off.set_oversampling(FilterOversampling::Off);
                x4.set_oversampling(FilterOversampling::X4);
                let off_gain =
                    measure_projected_gain(&mut off, freq, cutoff, resonance, poles, sr, 0.01);
                let x4_gain =
                    measure_projected_gain(&mut x4, freq, cutoff, resonance, poles, sr, 0.01);
                let ratio = x4_gain / off_gain;
                assert!(
                    (ratio - 1.0).abs() < 0.02,
                    "poles={poles} freq={freq}: Off gain {off_gain}, X4 gain {x4_gain}"
                );
            }
        }
    }

    #[test]
    fn test_filter_oversampling_reduces_high_cutoff_foldback() {
        let sr = 44100.0;
        let cutoff = 9000.0;
        let render = |mode: FilterOversampling| {
            let mut f = LadderFilter::default();
            f.set_oversampling(mode);
            f.set_cutoff(cutoff);
            f.set_resonance(1.0);
            let mut samples = Vec::with_capacity(90_000);
            for _ in 0..90_000 {
                samples
                    .push(process(&mut f, WideF32::ZERO, WideF32::splat(60.0), sr).to_array()[0]);
            }
            samples
        };

        let off = render(FilterOversampling::Off);
        let x4 = render(FilterOversampling::X4);
        let off_tail = &off[50_000..];
        let x4_tail = &x4[50_000..];
        let off_fundamental_hz = estimate_frequency_from_positive_crossings(off_tail, sr);
        let x4_fundamental_hz = estimate_frequency_from_positive_crossings(x4_tail, sr);
        let off_folded_third_hz = fold_frequency(off_fundamental_hz * 3.0, sr);
        let x4_folded_third_hz = fold_frequency(x4_fundamental_hz * 3.0, sr);
        let off_fundamental = measure_projected_component(off_tail, off_fundamental_hz, sr);
        let x4_fundamental = measure_projected_component(x4_tail, x4_fundamental_hz, sr);
        let off_alias = measure_projected_component(off_tail, off_folded_third_hz, sr);
        let x4_alias = measure_projected_component(x4_tail, x4_folded_third_hz, sr);
        let off_ratio = off_alias / off_fundamental.max(1.0e-9);
        let x4_ratio = x4_alias / x4_fundamental.max(1.0e-9);

        assert!(
            x4_fundamental > off_fundamental * 0.25,
            "4x oversampling should preserve the main self-oscillation component: off={off_fundamental:.4} x4={x4_fundamental:.4}"
        );
        assert!(
            x4_ratio < off_ratio * 0.75,
            "4x oversampling should reduce folded third-harmonic energy: off_ratio={off_ratio:.4} x4_ratio={x4_ratio:.4} off_f={off_fundamental_hz:.1}Hz x4_f={x4_fundamental_hz:.1}Hz"
        );
    }

    #[test]
    fn resonance_step_into_the_self_oscillation_range_does_not_click() {
        // One 7-bit controller step across SELF_OSC_RESONANCE_START, where the
        // models change solver, compared with a filter that holds its setting.
        let sample_rate = 48_000.0;
        let note = WideF32::splat(60.0);
        for filter_type in FilterType::ALL {
            if filter_type == FilterType::PassThrough {
                continue;
            }
            for cutoff in [1_000.0, 6_000.0] {
                let build = || {
                    let mut filter = Filter::new(filter_type);
                    filter.set_cutoff(cutoff);
                    filter.set_oversampling(FilterOversampling::Auto);
                    filter.set_resonance(90.0 / 127.0);
                    filter
                };
                let (mut held, mut stepped) = (build(), build());
                let mut phase = 0.0f32;
                let mut worst = 0.0f32;
                for sample in 0..24_096 {
                    if sample == 24_000 {
                        stepped.set_resonance(91.0 / 127.0);
                    }
                    phase = (phase + 110.0 / sample_rate).fract();
                    let input = WideF32::splat(phase - 0.5);
                    let [held_out, stepped_out] = [&mut held, &mut stepped].map(|filter| {
                        filter
                            .process(
                                input,
                                note,
                                WideF32::ZERO,
                                WideF32::splat(1.0),
                                WideF32::ZERO,
                                WideF32::ZERO,
                                WideF32::ZERO,
                                WideF32::ZERO,
                                sample_rate,
                            )
                            .to_array()[0]
                    });
                    worst = worst.max((stepped_out - held_out).abs());
                }
                // The OTA models have no solver change here. Their steeper,
                // Peak-fitted resonance law changes the steady ringing more
                // per step, and the difference includes that change.
                let tolerance =
                    if matches!(filter_type, FilterType::OtaCascade | FilterType::OtaLite) {
                        0.045
                    } else {
                        0.03
                    };
                assert!(
                    worst < tolerance,
                    "{filter_type:?} cutoff={cutoff} difference={worst}"
                );
            }
        }
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn runtime_wrapper_stays_no_larger_than_the_legacy_filter() {
        // The resampler's state exists only in builds that can oversample;
        // the budgets cover each model's own state.
        let resampler = core::mem::size_of::<resampler::Resampler<1>>();
        assert!(core::mem::size_of::<CascadedTptSvf<1>>() <= 320 + resampler);
        // The OTA cascade keeps two samples of operating point per stage.
        assert!(core::mem::size_of::<OtaCascade<1>>() <= 352 + resampler);
        assert!(core::mem::size_of::<OtaLite<1>>() <= 288 + resampler);
        // The ladder keeps two samples of operating point for five nodes.
        assert!(core::mem::size_of::<TransistorLadder<1>>() <= 384 + resampler);
        assert!(core::mem::size_of::<StateVariable<1>>() <= 256 + resampler);
        // With every model compiled in, the largest model sets the wrapper size.
        assert!(core::mem::size_of::<Filter>() <= 432 + resampler);
    }
}

#[cfg(test)]
mod bank_tests {
    use super::*;
    use crate::math::testing::at_every_size;

    type Vec<const N: usize> = Vectorised<WideF32, N>;

    fn modulation<const N: usize>(first_element: usize, step: usize) -> FilterBankModulation<N> {
        let element_value = |element: usize, scale: f32| {
            let phase = (step * 7 + (first_element + element) * 13) % 101;
            scale * phase as f32 / 101.0
        };
        FilterBankModulation {
            note: Vec::from_fn(|element| 36.0 + element_value(element, 36.0)),
            filter_env: Vec::from_fn(|element| element_value(element, 1.0)),
            velocity: Vec::from_fn(|element| 0.3 + element_value(element, 0.6)),
            env_amount: Vec::splat(0.4),
            env_velocity_amount: 0.25,
            cutoff_mod_semitones: Vec::from_fn(|element| element_value(element, 24.0) - 12.0),
            cutoff_mod_uniform_semitones: None,
            resonance_mod: Vec::from_fn(|element| element_value(element, 0.3)),
            audio_mod: Vec::from_fn(|element| {
                if (first_element + element).is_multiple_of(3) {
                    0.0
                } else {
                    0.2
                }
            }),
        }
    }

    fn input<const N: usize>(first_element: usize, step: usize) -> Vec<N> {
        Vec::from_fn(|element| {
            let phase = ((step * 5 + (first_element + element) * 11) % 64) as f32 / 64.0;
            2.0 * phase - 1.0
        })
    }

    /// Slices of the same signals, for the registers of a bank on its own.
    fn registers_of<const N: usize>(
        modulation: &FilterBankModulation<N>,
        register: usize,
    ) -> FilterBankModulation<1> {
        FilterBankModulation {
            note: Vec::from_registers([modulation.note.registers()[register]]),
            filter_env: Vec::from_registers([modulation.filter_env.registers()[register]]),
            velocity: Vec::from_registers([modulation.velocity.registers()[register]]),
            env_amount: Vec::from_registers([modulation.env_amount.registers()[register]]),
            env_velocity_amount: modulation.env_velocity_amount,
            cutoff_mod_semitones: Vec::from_registers([modulation
                .cutoff_mod_semitones
                .registers()[register]]),
            cutoff_mod_uniform_semitones: modulation.cutoff_mod_uniform_semitones,
            resonance_mod: Vec::from_registers([modulation.resonance_mod.registers()[register]]),
            audio_mod: Vec::from_registers([modulation.audio_mod.registers()[register]]),
        }
    }

    #[test]
    fn an_element_filters_the_same_in_any_grouping() {
        at_every_size!(check_grouping_independence);
    }

    fn check_grouping_independence<const N: usize>() {
        let models: &[FilterType] = if cfg!(feature = "filter-all") {
            &FilterType::ALL
        } else {
            &[FilterType::default()]
        };
        for &filter_type in models {
            if !filter_type.is_implemented() {
                continue;
            }
            for (resonance, poles) in [(0.55, 4), (0.97, 4), (0.4, 2)] {
                check_grouping_of_model::<N>(filter_type, resonance, poles);
            }
        }
    }

    fn check_grouping_of_model<const N: usize>(filter_type: FilterType, resonance: f32, poles: u8) {
        let mut settings = FilterSettings::new();
        settings.set_cutoff(1_200.0);
        settings.set_resonance(resonance);
        settings.set_key_track(1.0);
        settings.set_audio_mod(0.1);
        let mut together = FilterBank::<N>::default();
        let mut alone: [FilterBank<1>; N] = core::array::from_fn(|_| FilterBank::default());
        together.set_filter_type(filter_type);
        together.set_poles(poles);
        for bank in &mut alone {
            bank.set_filter_type(filter_type);
            bank.set_poles(poles);
        }
        for step in 0..400 {
            if step == 200 {
                together.reset_lane(Vec::<N>::LEN - 1);
                let last = Vec::<N>::LEN - 1;
                alone[last / WideF32::LANES]
                    .reset_lane(last - (last / WideF32::LANES) * WideF32::LANES);
            }
            let modulation = modulation::<N>(0, step);
            let terms = settings.resolve_bank(&modulation);
            let signal = input::<N>(0, step);
            let output = together.process_terms(signal, signal, &terms, 48_000.0);
            for (register, bank) in alone.iter_mut().enumerate() {
                let register_drive = settings.resolve_bank(&registers_of(&modulation, register));
                let register_signal = Vec::<1>::from_registers([signal.registers()[register]]);
                let single =
                    bank.process_terms(register_signal, register_signal, &register_drive, 48_000.0);
                for lane in 0..WideF32::LANES {
                    let element = register * WideF32::LANES + lane;
                    assert_eq!(
                        output.lane(element).to_bits(),
                        single.lane(lane).to_bits(),
                        "{filter_type:?} resonance {resonance} poles {poles} N {N}: step {step} element {element}"
                    );
                }
            }
        }
    }

    #[test]
    fn bank_drive_reports_each_registers_controls() {
        at_every_size!(check_drive_controls);
    }

    fn check_drive_controls<const N: usize>() {
        let mut settings = FilterSettings::new();
        settings.set_cutoff(900.0);
        settings.set_resonance(0.4);
        let modulation = modulation::<N>(2, 17);
        let terms = settings.resolve_bank(&modulation);
        let cutoff = terms.cutoff_hz();
        let resonance = terms.resonance_control();
        for register in 0..N {
            let expected = settings.resolve(&modulation.register(register));
            assert_eq!(cutoff.registers()[register], expected.cutoff_hz());
            assert_eq!(resonance.registers()[register], expected.resonance_control);
        }
        // A register without audio-rate terms gets the revision, the others none.
        let mut revised = terms;
        revised.set_revision(7);
        for register in 0..N {
            let terms = revised.register(register);
            let audio = terms.has_audio_rate_terms();
            assert_eq!(terms.revision, (!audio).then_some(7), "register {register}");
        }
    }
}

#[cfg(all(
    test,
    not(feature = "filter-all"),
    feature = "filter-ota-cascade",
    feature = "filter-ota-lite",
))]
mod voice_filter_beside_the_resonator_tests {
    use super::{Filter, FilterType};

    #[test]
    fn the_other_model_stays_the_voice_filter() {
        assert_eq!(FilterType::default(), FilterType::OtaCascade);
        assert_eq!(Filter::default().filter_type(), FilterType::OtaCascade);
        assert!(!FilterType::OtaLite.is_compiled());
    }
}
