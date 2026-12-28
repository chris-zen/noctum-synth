//! Parameter addresses.
//!
//! A parameter is addressed by the module it belongs to, the instance of that
//! module where there is more than one, and the parameter within it. The
//! parameters of the sound source belong to the source engine: see
//! [`SourceParam`].

use noctum_core::param::{ParamIndex, ParamSpec};

use crate::instrument::{
    param_spec::{self, PARAM_COUNT, PARAMS},
    voice::{HesperParam, OscParam, OscSlot, SourceParam},
};

/// Identifies a single synthesizer parameter for
/// [`crate::instrument::ControlMessage::SetParam`].
///
/// The UI, MIDI mapping layer, and [`crate::instrument::LayerEngine`] all use
/// this enum to address patch state uniformly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamId {
    /// A parameter of the source engine.
    Source(SourceParam),
    Filter(FilterParam),
    /// A parameter every envelope has.
    Env(EnvId, EnvParam),
    /// A parameter only the auxiliary envelope has.
    AuxEnv(AuxEnvParam),
    Amp(AmpParam),
    Lfo(LfoSlot, LfoParam),
    Voice(VoiceParam),
    Effect(EffectParam),
    Arp(ArpParam),
    Layer(LayerParam),
}

impl From<ParamId> for ParamIndex {
    fn from(id: ParamId) -> Self {
        id.param_index()
    }
}

impl ParamId {
    /// Every parameter in index order (`ALL[id.index()] == id`).
    pub const ALL: [Self; PARAM_COUNT] = [
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Waveform,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Enabled,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Pitch,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::FineTune,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Shape,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Level,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Waveform,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Enabled,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Pitch,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::FineTune,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Shape,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Level,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Mix)),
        Self::Source(SourceParam::Hesper(HesperParam::SubLevel)),
        Self::Source(SourceParam::Hesper(HesperParam::NoiseLevel)),
        Self::Source(SourceParam::Hesper(HesperParam::HardSync)),
        Self::Source(SourceParam::Hesper(HesperParam::Slop)),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::NoteReset,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::NoteReset,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::KeyTrack,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::KeyTrack,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc1,
            OscParam::Glide,
        ))),
        Self::Source(SourceParam::Hesper(HesperParam::Osc(
            OscSlot::Osc2,
            OscParam::Glide,
        ))),
        Self::Filter(FilterParam::Cutoff),
        Self::Filter(FilterParam::Resonance),
        Self::Filter(FilterParam::Poles),
        Self::Filter(FilterParam::KeyTrack),
        Self::Env(EnvId::Filter, EnvParam::Amount),
        Self::Env(EnvId::Filter, EnvParam::Velocity),
        Self::Filter(FilterParam::AudioMod),
        Self::Env(EnvId::Filter, EnvParam::Delay),
        Self::Env(EnvId::Filter, EnvParam::Attack),
        Self::Env(EnvId::Filter, EnvParam::Decay),
        Self::Env(EnvId::Filter, EnvParam::Sustain),
        Self::Env(EnvId::Filter, EnvParam::Release),
        Self::Amp(AmpParam::Level),
        Self::Env(EnvId::Amp, EnvParam::Amount),
        Self::Env(EnvId::Amp, EnvParam::Velocity),
        Self::Env(EnvId::Amp, EnvParam::Delay),
        Self::Env(EnvId::Amp, EnvParam::Attack),
        Self::Env(EnvId::Amp, EnvParam::Decay),
        Self::Env(EnvId::Amp, EnvParam::Sustain),
        Self::Env(EnvId::Amp, EnvParam::Release),
        Self::AuxEnv(AuxEnvParam::Destination),
        Self::Env(EnvId::Aux, EnvParam::Amount),
        Self::Env(EnvId::Aux, EnvParam::Velocity),
        Self::Env(EnvId::Aux, EnvParam::Delay),
        Self::Env(EnvId::Aux, EnvParam::Attack),
        Self::Env(EnvId::Aux, EnvParam::Decay),
        Self::Env(EnvId::Aux, EnvParam::Sustain),
        Self::Env(EnvId::Aux, EnvParam::Release),
        Self::AuxEnv(AuxEnvParam::Loop),
        Self::Voice(VoiceParam::GlideMode),
        Self::Voice(VoiceParam::GlideEnabled),
        Self::Voice(VoiceParam::KeyMode),
        Self::Voice(VoiceParam::UnisonEnabled),
        Self::Voice(VoiceParam::UnisonMode),
        Self::Voice(VoiceParam::UnisonDetune),
        Self::Layer(LayerParam::Bpm),
        Self::Layer(LayerParam::ClockDivide),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision),
        Self::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::Rate),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::Depth),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::Waveform),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision),
        Self::Lfo(LfoSlot::Lfo2, LfoParam::KeySync),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::Rate),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::Depth),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::Waveform),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::Destination),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision),
        Self::Lfo(LfoSlot::Lfo3, LfoParam::KeySync),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::Rate),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::Depth),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::Waveform),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::Destination),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision),
        Self::Lfo(LfoSlot::Lfo4, LfoParam::KeySync),
        Self::Effect(EffectParam::Enabled),
        Self::Effect(EffectParam::Type),
        Self::Effect(EffectParam::Mix),
        Self::Effect(EffectParam::ClockSync),
        Self::Effect(EffectParam::Param1),
        Self::Effect(EffectParam::Param2),
        Self::Voice(VoiceParam::AnalogDrift),
        Self::Amp(AmpParam::Drive),
        Self::Amp(AmpParam::PanSpread),
        Self::Amp(AmpParam::PanModMode),
        Self::Arp(ArpParam::Enabled),
        Self::Arp(ArpParam::Mode),
        Self::Arp(ArpParam::Range),
        Self::Arp(ArpParam::Repeats),
        Self::Arp(ArpParam::Relatch),
        Self::Arp(ArpParam::Hold),
        Self::Arp(ArpParam::BeatSync),
        Self::Arp(ArpParam::SustainMode),
        Self::Layer(LayerParam::ProgramVolume),
        Self::Voice(VoiceParam::PitchBendRange),
    ];

    /// A parameter of the Rev2 source engines.
    pub const fn hesper(param: HesperParam) -> Self {
        Self::Source(SourceParam::Hesper(param))
    }

    /// A parameter of oscillator 1 or 2 of the Rev2 source engines.
    pub const fn hesper_osc(slot: OscSlot, param: OscParam) -> Self {
        Self::hesper(HesperParam::Osc(slot, param))
    }

    /// Dense position of this parameter, for arrays that hold one value per
    /// parameter. The order is fixed: it is the order of [`Self::ALL`].
    pub const fn index(self) -> usize {
        match self {
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::Waveform,
            ))) => 0,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::Enabled,
            ))) => 1,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Pitch))) => {
                2
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::FineTune,
            ))) => 3,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Shape))) => {
                4
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Level))) => {
                5
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::Waveform,
            ))) => 6,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::Enabled,
            ))) => 7,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Pitch))) => {
                8
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::FineTune,
            ))) => 9,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Shape))) => {
                10
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Level))) => {
                11
            }
            Self::Source(SourceParam::Hesper(HesperParam::Mix)) => 12,
            Self::Source(SourceParam::Hesper(HesperParam::SubLevel)) => 13,
            Self::Source(SourceParam::Hesper(HesperParam::NoiseLevel)) => 14,
            Self::Source(SourceParam::Hesper(HesperParam::HardSync)) => 15,
            Self::Source(SourceParam::Hesper(HesperParam::Slop)) => 16,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::NoteReset,
            ))) => 17,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::NoteReset,
            ))) => 18,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::KeyTrack,
            ))) => 19,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::KeyTrack,
            ))) => 20,
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Glide))) => {
                21
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Glide))) => {
                22
            }
            Self::Filter(FilterParam::Cutoff) => 23,
            Self::Filter(FilterParam::Resonance) => 24,
            Self::Filter(FilterParam::Poles) => 25,
            Self::Filter(FilterParam::KeyTrack) => 26,
            Self::Env(EnvId::Filter, EnvParam::Amount) => 27,
            Self::Env(EnvId::Filter, EnvParam::Velocity) => 28,
            Self::Filter(FilterParam::AudioMod) => 29,
            Self::Env(EnvId::Filter, EnvParam::Delay) => 30,
            Self::Env(EnvId::Filter, EnvParam::Attack) => 31,
            Self::Env(EnvId::Filter, EnvParam::Decay) => 32,
            Self::Env(EnvId::Filter, EnvParam::Sustain) => 33,
            Self::Env(EnvId::Filter, EnvParam::Release) => 34,
            Self::Amp(AmpParam::Level) => 35,
            Self::Env(EnvId::Amp, EnvParam::Amount) => 36,
            Self::Env(EnvId::Amp, EnvParam::Velocity) => 37,
            Self::Env(EnvId::Amp, EnvParam::Delay) => 38,
            Self::Env(EnvId::Amp, EnvParam::Attack) => 39,
            Self::Env(EnvId::Amp, EnvParam::Decay) => 40,
            Self::Env(EnvId::Amp, EnvParam::Sustain) => 41,
            Self::Env(EnvId::Amp, EnvParam::Release) => 42,
            Self::AuxEnv(AuxEnvParam::Destination) => 43,
            Self::Env(EnvId::Aux, EnvParam::Amount) => 44,
            Self::Env(EnvId::Aux, EnvParam::Velocity) => 45,
            Self::Env(EnvId::Aux, EnvParam::Delay) => 46,
            Self::Env(EnvId::Aux, EnvParam::Attack) => 47,
            Self::Env(EnvId::Aux, EnvParam::Decay) => 48,
            Self::Env(EnvId::Aux, EnvParam::Sustain) => 49,
            Self::Env(EnvId::Aux, EnvParam::Release) => 50,
            Self::AuxEnv(AuxEnvParam::Loop) => 51,
            Self::Voice(VoiceParam::GlideMode) => 52,
            Self::Voice(VoiceParam::GlideEnabled) => 53,
            Self::Voice(VoiceParam::KeyMode) => 54,
            Self::Voice(VoiceParam::UnisonEnabled) => 55,
            Self::Voice(VoiceParam::UnisonMode) => 56,
            Self::Voice(VoiceParam::UnisonDetune) => 57,
            Self::Layer(LayerParam::Bpm) => 58,
            Self::Layer(LayerParam::ClockDivide) => 59,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Rate) => 60,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Depth) => 61,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Waveform) => 62,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Destination) => 63,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync) => 64,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision) => 65,
            Self::Lfo(LfoSlot::Lfo1, LfoParam::KeySync) => 66,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Rate) => 67,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Depth) => 68,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Waveform) => 69,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Destination) => 70,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync) => 71,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision) => 72,
            Self::Lfo(LfoSlot::Lfo2, LfoParam::KeySync) => 73,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Rate) => 74,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Depth) => 75,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Waveform) => 76,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Destination) => 77,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync) => 78,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision) => 79,
            Self::Lfo(LfoSlot::Lfo3, LfoParam::KeySync) => 80,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Rate) => 81,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Depth) => 82,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Waveform) => 83,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Destination) => 84,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync) => 85,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision) => 86,
            Self::Lfo(LfoSlot::Lfo4, LfoParam::KeySync) => 87,
            Self::Effect(EffectParam::Enabled) => 88,
            Self::Effect(EffectParam::Type) => 89,
            Self::Effect(EffectParam::Mix) => 90,
            Self::Effect(EffectParam::ClockSync) => 91,
            Self::Effect(EffectParam::Param1) => 92,
            Self::Effect(EffectParam::Param2) => 93,
            Self::Voice(VoiceParam::AnalogDrift) => 94,
            Self::Amp(AmpParam::Drive) => 95,
            Self::Amp(AmpParam::PanSpread) => 96,
            Self::Amp(AmpParam::PanModMode) => 97,
            Self::Arp(ArpParam::Enabled) => 98,
            Self::Arp(ArpParam::Mode) => 99,
            Self::Arp(ArpParam::Range) => 100,
            Self::Arp(ArpParam::Repeats) => 101,
            Self::Arp(ArpParam::Relatch) => 102,
            Self::Arp(ArpParam::Hold) => 103,
            Self::Arp(ArpParam::BeatSync) => 104,
            Self::Arp(ArpParam::SustainMode) => 105,
            Self::Layer(LayerParam::ProgramVolume) => 106,
            Self::Voice(VoiceParam::PitchBendRange) => 107,
        }
    }

    /// This parameter's number for hosts that do not know the Rev2.
    pub const fn param_index(self) -> ParamIndex {
        ParamIndex(self.index() as u16)
    }

    /// The parameter `index` stands for, or `None` when there is none.
    pub fn from_index(index: ParamIndex) -> Option<Self> {
        Self::ALL.get(index.position()).copied()
    }

    /// Host-facing metadata: key, range, unit, choices, and description.
    pub fn spec(self) -> &'static ParamSpec {
        param_spec::spec(self)
    }

    /// Looks up a parameter by its [`ParamSpec::key`], ignoring ASCII case.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::from_index(PARAMS.from_key(key)?.index)
    }

    /// Value this parameter has in [`crate::instrument::LayerPatch::default`].
    pub fn default_value(self) -> f32 {
        param_spec::default_value(self)
    }

    /// Human-readable parameter label shared by hosts and diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::Waveform,
            ))) => "Osc 1 Waveform",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::Enabled,
            ))) => "Osc 1 Enabled",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Pitch))) => {
                "Osc 1 Frequency"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::FineTune,
            ))) => "Osc 1 Fine Tune",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Shape))) => {
                "Osc 1 Shape Mod"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Level))) => {
                "Osc 1 Level"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::Waveform,
            ))) => "Osc 2 Waveform",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::Enabled,
            ))) => "Osc 2 Enabled",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Pitch))) => {
                "Osc 2 Frequency"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::FineTune,
            ))) => "Osc 2 Fine Tune",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Shape))) => {
                "Osc 2 Shape Mod"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Level))) => {
                "Osc 2 Level"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Mix)) => "Osc Mix",
            Self::Source(SourceParam::Hesper(HesperParam::SubLevel)) => "Sub Osc Level",
            Self::Source(SourceParam::Hesper(HesperParam::NoiseLevel)) => "Noise Level",
            Self::Source(SourceParam::Hesper(HesperParam::HardSync)) => "Hard Sync",
            Self::Source(SourceParam::Hesper(HesperParam::Slop)) => "Osc Slop",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::NoteReset,
            ))) => "Osc 1 Note Reset",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::NoteReset,
            ))) => "Osc 2 Note Reset",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc1,
                OscParam::KeyTrack,
            ))) => "Osc 1 Keyboard",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(
                OscSlot::Osc2,
                OscParam::KeyTrack,
            ))) => "Osc 2 Keyboard",
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Glide))) => {
                "Osc 1 Glide"
            }
            Self::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Glide))) => {
                "Osc 2 Glide"
            }
            Self::Filter(FilterParam::Cutoff) => "Filter Cutoff",
            Self::Filter(FilterParam::Resonance) => "Filter Resonance",
            Self::Filter(FilterParam::Poles) => "Filter Poles",
            Self::Filter(FilterParam::KeyTrack) => "Filter Key Track",
            Self::Env(EnvId::Filter, EnvParam::Amount) => "Filter Env Amount",
            Self::Env(EnvId::Filter, EnvParam::Velocity) => "Filter Velocity",
            Self::Filter(FilterParam::AudioMod) => "Filter Audio Mod",
            Self::Env(EnvId::Filter, EnvParam::Delay) => "Filter Delay",
            Self::Env(EnvId::Filter, EnvParam::Attack) => "Filter Attack",
            Self::Env(EnvId::Filter, EnvParam::Decay) => "Filter Decay",
            Self::Env(EnvId::Filter, EnvParam::Sustain) => "Filter Sustain",
            Self::Env(EnvId::Filter, EnvParam::Release) => "Filter Release",
            Self::Amp(AmpParam::Level) => "VCA Level",
            Self::Env(EnvId::Amp, EnvParam::Amount) => "Amp Env Amount",
            Self::Env(EnvId::Amp, EnvParam::Velocity) => "Amp Velocity",
            Self::Env(EnvId::Amp, EnvParam::Delay) => "Amp Delay",
            Self::Env(EnvId::Amp, EnvParam::Attack) => "Amp Attack",
            Self::Env(EnvId::Amp, EnvParam::Decay) => "Amp Decay",
            Self::Env(EnvId::Amp, EnvParam::Sustain) => "Amp Sustain",
            Self::Env(EnvId::Amp, EnvParam::Release) => "Amp Release",
            Self::AuxEnv(AuxEnvParam::Destination) => "Aux Env Destination",
            Self::Env(EnvId::Aux, EnvParam::Amount) => "Aux Env Amount",
            Self::Env(EnvId::Aux, EnvParam::Velocity) => "Aux Env Velocity",
            Self::Env(EnvId::Aux, EnvParam::Delay) => "Aux Env Delay",
            Self::Env(EnvId::Aux, EnvParam::Attack) => "Aux Env Attack",
            Self::Env(EnvId::Aux, EnvParam::Decay) => "Aux Env Decay",
            Self::Env(EnvId::Aux, EnvParam::Sustain) => "Aux Env Sustain",
            Self::Env(EnvId::Aux, EnvParam::Release) => "Aux Env Release",
            Self::AuxEnv(AuxEnvParam::Loop) => "Aux Env Loop",
            Self::Voice(VoiceParam::GlideMode) => "Glide Mode",
            Self::Voice(VoiceParam::GlideEnabled) => "Glide On/Off",
            Self::Voice(VoiceParam::KeyMode) => "Key Mode",
            Self::Voice(VoiceParam::UnisonEnabled) => "Unison",
            Self::Voice(VoiceParam::UnisonMode) => "Unison Mode",
            Self::Voice(VoiceParam::UnisonDetune) => "Unison Detune",
            Self::Layer(LayerParam::Bpm) => "BPM",
            Self::Layer(LayerParam::ClockDivide) => "Clock Divide",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Rate) => "LFO 1 Rate",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Depth) => "LFO 1 Depth",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Waveform) => "LFO 1 Waveform",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::Destination) => "LFO 1 Destination",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync) => "LFO 1 Clock Sync",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision) => "LFO 1 Sync Division",
            Self::Lfo(LfoSlot::Lfo1, LfoParam::KeySync) => "LFO 1 Key Sync",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Rate) => "LFO 2 Rate",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Depth) => "LFO 2 Depth",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Waveform) => "LFO 2 Waveform",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::Destination) => "LFO 2 Destination",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync) => "LFO 2 Clock Sync",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision) => "LFO 2 Sync Division",
            Self::Lfo(LfoSlot::Lfo2, LfoParam::KeySync) => "LFO 2 Key Sync",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Rate) => "LFO 3 Rate",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Depth) => "LFO 3 Depth",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Waveform) => "LFO 3 Waveform",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::Destination) => "LFO 3 Destination",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync) => "LFO 3 Clock Sync",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision) => "LFO 3 Sync Division",
            Self::Lfo(LfoSlot::Lfo3, LfoParam::KeySync) => "LFO 3 Key Sync",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Rate) => "LFO 4 Rate",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Depth) => "LFO 4 Depth",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Waveform) => "LFO 4 Waveform",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::Destination) => "LFO 4 Destination",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync) => "LFO 4 Clock Sync",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision) => "LFO 4 Sync Division",
            Self::Lfo(LfoSlot::Lfo4, LfoParam::KeySync) => "LFO 4 Key Sync",
            Self::Effect(EffectParam::Enabled) => "Effect Enabled",
            Self::Effect(EffectParam::Type) => "Effect Type",
            Self::Effect(EffectParam::Mix) => "Effect Mix",
            Self::Effect(EffectParam::ClockSync) => "Effect Clock Sync",
            Self::Effect(EffectParam::Param1) => "Effect Param 1",
            Self::Effect(EffectParam::Param2) => "Effect Param 2",
            Self::Voice(VoiceParam::AnalogDrift) => "Analog Drift",
            Self::Amp(AmpParam::Drive) => "VCA Drive",
            Self::Amp(AmpParam::PanSpread) => "Pan Spread",
            Self::Amp(AmpParam::PanModMode) => "Pan Mod Mode",
            Self::Arp(ArpParam::Enabled) => "Arp On/Off",
            Self::Arp(ArpParam::Mode) => "Arp Mode",
            Self::Arp(ArpParam::Range) => "Arp Range",
            Self::Arp(ArpParam::Repeats) => "Arp Repeats",
            Self::Arp(ArpParam::Relatch) => "Arp Relatch",
            Self::Arp(ArpParam::Hold) => "Arp Hold",
            Self::Arp(ArpParam::BeatSync) => "Arp Beat Sync",
            Self::Arp(ArpParam::SustainMode) => "Arp Sustain Mode",
            Self::Layer(LayerParam::ProgramVolume) => "Program Volume",
            Self::Voice(VoiceParam::PitchBendRange) => "Pitch Bend Range",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterParam {
    Cutoff,
    Resonance,
    Poles,
    KeyTrack,
    AudioMod,
}

/// One of the three envelopes of a voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnvId {
    Filter,
    Amp,
    Aux,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnvParam {
    /// How far the envelope moves its destination.
    Amount,
    /// How much note velocity scales the amount.
    Velocity,
    Delay,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuxEnvParam {
    Destination,
    Loop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmpParam {
    Level,
    Drive,
    PanSpread,
    PanModMode,
}

/// One of the four LFOs of a voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LfoSlot {
    Lfo1,
    Lfo2,
    Lfo3,
    Lfo4,
}

impl LfoSlot {
    pub const ALL: [Self; 4] = [Self::Lfo1, Self::Lfo2, Self::Lfo3, Self::Lfo4];

    /// Zero-based position, for arrays that hold one value per LFO.
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LfoParam {
    Rate,
    Depth,
    Waveform,
    Destination,
    ClockSync,
    SyncDivision,
    KeySync,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VoiceParam {
    GlideMode,
    GlideEnabled,
    KeyMode,
    UnisonEnabled,
    UnisonMode,
    UnisonDetune,
    AnalogDrift,
    PitchBendRange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectParam {
    Enabled,
    Type,
    Mix,
    ClockSync,
    Param1,
    Param2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArpParam {
    Enabled,
    Mode,
    Range,
    Repeats,
    Relatch,
    Hold,
    BeatSync,
    SustainMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerParam {
    Bpm,
    ClockDivide,
    ProgramVolume,
}

#[cfg(test)]
mod tests {
    use crate::instrument::{
        EffectParam, EnvId, EnvParam, HesperParam, LayerParam, LfoParam, LfoSlot, OscParam,
        OscSlot, PARAM_COUNT, ParamId, SourceParam,
    };

    #[test]
    fn parameter_names_are_human_readable() {
        let osc1_pitch = SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Pitch));
        assert_eq!(ParamId::Source(osc1_pitch).name(), "Osc 1 Frequency");
        assert_eq!(
            ParamId::Env(EnvId::Filter, EnvParam::Attack).name(),
            "Filter Attack"
        );
        assert_eq!(
            ParamId::Env(EnvId::Amp, EnvParam::Attack).name(),
            "Amp Attack"
        );
        assert_eq!(
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Destination).name(),
            "LFO 4 Destination"
        );
        assert_eq!(
            ParamId::Effect(EffectParam::Param2).name(),
            "Effect Param 2"
        );
        assert_eq!(
            ParamId::Layer(LayerParam::ProgramVolume).name(),
            "Program Volume"
        );
    }

    #[test]
    fn index_is_the_position_in_all() {
        for (position, id) in ParamId::ALL.iter().copied().enumerate() {
            assert_eq!(id.index(), position, "{id:?}");
        }
        assert_eq!(ParamId::ALL.len(), PARAM_COUNT);
    }
}
