//! Per-layer patch parameters and modulation routing targets.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EnvId, EnvParam, FilterParam, GlobalParam,
    LayerSequence, LfoParam, LfoSlot, OscParam, OscSlot, ParamId, Rev2Param, SequencerParam,
    SourceParam, VoiceParam,
    dsp::{
        LfoWaveform, MIN_LFO_RATE_HZ,
        envelope::{
            DEFAULT_ATTACK_SECONDS, DEFAULT_DECAY_SECONDS, DEFAULT_RELEASE_SECONDS,
            DEFAULT_SUSTAIN_LEVEL,
        },
    },
    midi::prophet,
};

pub const PATCH_NAME_CAPACITY: usize = 20;
pub const CHORD_MEMORY_CAPACITY: usize = 16;
pub const LFO_COUNT: usize = 4;
pub const MOD_MATRIX_FREE_SLOT_COUNT: usize = 8;
pub const MAX_ARP_NOTES: usize = 16;
pub const MAX_ARP_STEPS: usize = MAX_ARP_NOTES * 3 * 3;
/// Largest unison detune in cents; Rev2 raw `0..=16` maps one cent per step.
pub const UNISON_DETUNE_MAX_CENTS: f32 = 16.0;

pub type PatchName = heapless::String<PATCH_NAME_CAPACITY>;

pub fn decode_patch_name(bytes: &[u8]) -> PatchName {
    let mut name = PatchName::new();
    for &byte in bytes {
        if (0x20..=0x7e).contains(&byte) {
            let _ = name.push(byte as char);
        }
    }
    while name.ends_with(' ') {
        name.pop();
    }
    name
}

/// Target for a modulation route.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModDestination {
    Off,
    Osc1Frequency,
    Osc2Frequency,
    OscAllFrequency,
    OscMix,
    NoiseLevel,
    SubOscLevel,
    Osc1ShapeMod,
    Osc2ShapeMod,
    OscAllShapeMod,
    FilterCutoff,
    FilterResonance,
    FilterAudioMod,
    Vca,
    Pan,
    Lfo1Frequency,
    Lfo2Frequency,
    Lfo3Frequency,
    Lfo4Frequency,
    LfoAllFrequency,
    Lfo1Amount,
    Lfo2Amount,
    Lfo3Amount,
    Lfo4Amount,
    LfoAllAmount,
    LpFilterEnvAmount,
    AmpEnvAmount,
    Env3Amount,
    EnvAllAmount,
    LpFilterAttack,
    VcaAttack,
    Env3Attack,
    EnvAllAttack,
    LpFilterDecay,
    VcaDecay,
    Env3Decay,
    EnvAllDecay,
    LpFilterRelease,
    VcaRelease,
    Env3Release,
    EnvAllRelease,
    Mod1Amount,
    Mod2Amount,
    Mod3Amount,
    Mod4Amount,
    Mod5Amount,
    Mod6Amount,
    Mod7Amount,
    Mod8Amount,
    OscSlop,
    FxMix,
    FxParam1,
    FxParam2,
}

impl ModDestination {
    pub const COUNT: usize = 53;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Off,
        Self::Osc1Frequency,
        Self::Osc2Frequency,
        Self::OscAllFrequency,
        Self::OscMix,
        Self::NoiseLevel,
        Self::SubOscLevel,
        Self::Osc1ShapeMod,
        Self::Osc2ShapeMod,
        Self::OscAllShapeMod,
        Self::FilterCutoff,
        Self::FilterResonance,
        Self::FilterAudioMod,
        Self::Vca,
        Self::Pan,
        Self::Lfo1Frequency,
        Self::Lfo2Frequency,
        Self::Lfo3Frequency,
        Self::Lfo4Frequency,
        Self::LfoAllFrequency,
        Self::Lfo1Amount,
        Self::Lfo2Amount,
        Self::Lfo3Amount,
        Self::Lfo4Amount,
        Self::LfoAllAmount,
        Self::LpFilterEnvAmount,
        Self::AmpEnvAmount,
        Self::Env3Amount,
        Self::EnvAllAmount,
        Self::LpFilterAttack,
        Self::VcaAttack,
        Self::Env3Attack,
        Self::EnvAllAttack,
        Self::LpFilterDecay,
        Self::VcaDecay,
        Self::Env3Decay,
        Self::EnvAllDecay,
        Self::LpFilterRelease,
        Self::VcaRelease,
        Self::Env3Release,
        Self::EnvAllRelease,
        Self::Mod1Amount,
        Self::Mod2Amount,
        Self::Mod3Amount,
        Self::Mod4Amount,
        Self::Mod5Amount,
        Self::Mod6Amount,
        Self::Mod7Amount,
        Self::Mod8Amount,
        Self::OscSlop,
        Self::FxMix,
        Self::FxParam1,
        Self::FxParam2,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::Off)
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|destination| *destination == self)
            .unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Osc1Frequency => "Osc 1 Freq",
            Self::Osc2Frequency => "Osc 2 Freq",
            Self::OscAllFrequency => "Osc All Freq",
            Self::OscMix => "Osc Mix",
            Self::NoiseLevel => "Noise Level",
            Self::SubOscLevel => "Sub Osc Level",
            Self::Osc1ShapeMod => "Osc 1 Shape Mod",
            Self::Osc2ShapeMod => "Osc 2 Shape Mod",
            Self::OscAllShapeMod => "Osc All Shape Mod",
            Self::FilterCutoff => "Filter Cutoff",
            Self::FilterResonance => "Filter Resonance",
            Self::FilterAudioMod => "Filter Audio Mod",
            Self::Vca => "VCA",
            Self::Pan => "Pan",
            Self::Lfo1Frequency => "LFO 1 Freq",
            Self::Lfo2Frequency => "LFO 2 Freq",
            Self::Lfo3Frequency => "LFO 3 Freq",
            Self::Lfo4Frequency => "LFO 4 Freq",
            Self::LfoAllFrequency => "LFO All Freq",
            Self::Lfo1Amount => "LFO 1 Amount",
            Self::Lfo2Amount => "LFO 2 Amount",
            Self::Lfo3Amount => "LFO 3 Amount",
            Self::Lfo4Amount => "LFO 4 Amount",
            Self::LfoAllAmount => "LFO All Amount",
            Self::LpFilterEnvAmount => "LP Filter Env Amount",
            Self::AmpEnvAmount => "Amp Env Amount",
            Self::Env3Amount => "Env 3 Amount",
            Self::EnvAllAmount => "Env All Amount",
            Self::LpFilterAttack => "LPF Attack",
            Self::VcaAttack => "VCA Attack",
            Self::Env3Attack => "Env 3 Attack",
            Self::EnvAllAttack => "Env All Attack",
            Self::LpFilterDecay => "LPF Decay",
            Self::VcaDecay => "VCA Decay",
            Self::Env3Decay => "Env 3 Decay",
            Self::EnvAllDecay => "Env All Decay",
            Self::LpFilterRelease => "LPF Release",
            Self::VcaRelease => "VCA Release",
            Self::Env3Release => "Env 3 Release",
            Self::EnvAllRelease => "Env All Release",
            Self::Mod1Amount => "Mod 1 Amount",
            Self::Mod2Amount => "Mod 2 Amount",
            Self::Mod3Amount => "Mod 3 Amount",
            Self::Mod4Amount => "Mod 4 Amount",
            Self::Mod5Amount => "Mod 5 Amount",
            Self::Mod6Amount => "Mod 6 Amount",
            Self::Mod7Amount => "Mod 7 Amount",
            Self::Mod8Amount => "Mod 8 Amount",
            Self::OscSlop => "Osc Slop",
            Self::FxMix => "FX Mix",
            Self::FxParam1 => "FX Param 1",
            Self::FxParam2 => "FX Param 2",
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModSource {
    Off,
    Seq1,
    Seq2,
    Seq3,
    Seq4,
    Lfo1,
    Lfo2,
    Lfo3,
    Lfo4,
    EnvLpf,
    EnvVca,
    Env3,
    PitchBend,
    ModWheel,
    Pressure,
    Breath,
    FootPedal,
    ExpressionPedal,
    Velocity,
    NoteNumber,
    Noise,
    Dc,
    AudioOut,
}

impl ModSource {
    pub const ALL: [Self; 23] = [
        Self::Off,
        Self::Seq1,
        Self::Seq2,
        Self::Seq3,
        Self::Seq4,
        Self::Lfo1,
        Self::Lfo2,
        Self::Lfo3,
        Self::Lfo4,
        Self::EnvLpf,
        Self::EnvVca,
        Self::Env3,
        Self::PitchBend,
        Self::ModWheel,
        Self::Pressure,
        Self::Breath,
        Self::FootPedal,
        Self::ExpressionPedal,
        Self::Velocity,
        Self::NoteNumber,
        Self::Noise,
        Self::Dc,
        Self::AudioOut,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::Off)
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|source| *source == self)
            .unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Seq1 => "Seq 1",
            Self::Seq2 => "Seq 2",
            Self::Seq3 => "Seq 3",
            Self::Seq4 => "Seq 4",
            Self::Lfo1 => "LFO 1",
            Self::Lfo2 => "LFO 2",
            Self::Lfo3 => "LFO 3",
            Self::Lfo4 => "LFO 4",
            Self::EnvLpf => "Env LPF",
            Self::EnvVca => "Env VCA",
            Self::Env3 => "Env 3",
            Self::PitchBend => "Pitch Bend",
            Self::ModWheel => "Mod Wheel",
            Self::Pressure => "Pressure",
            Self::Breath => "Breath",
            Self::FootPedal => "Foot Pedal",
            Self::ExpressionPedal => "Expression Pedal",
            Self::Velocity => "Velocity",
            Self::NoteNumber => "Note Number",
            Self::Noise => "Noise",
            Self::Dc => "DC",
            Self::AudioOut => "Audio Out",
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DedicatedModSource {
    ModWheel,
    Pressure,
    Breath,
    Velocity,
    Footswitch,
}

impl DedicatedModSource {
    pub const COUNT: usize = 5;
    pub const ALL: [Self; Self::COUNT] = [
        Self::ModWheel,
        Self::Pressure,
        Self::Breath,
        Self::Velocity,
        Self::Footswitch,
    ];

    pub fn source(self) -> ModSource {
        match self {
            Self::ModWheel => ModSource::ModWheel,
            Self::Pressure => ModSource::Pressure,
            Self::Breath => ModSource::Breath,
            Self::Velocity => ModSource::Velocity,
            Self::Footswitch => ModSource::FootPedal,
        }
    }

    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|candidate| *candidate == self)
            .unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ModWheel => "Mod Wheel",
            Self::Pressure => "Pressure",
            Self::Breath => "Breath",
            Self::Velocity => "Velocity",
            Self::Footswitch => "MIDI Footswitch",
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModRoute {
    Free(usize),
    Dedicated(DedicatedModSource),
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy)]
pub struct ModMatrixSlot {
    pub enabled: bool,
    pub source: ModSource,
    pub destination: ModDestination,
    pub amount: f32,
}

impl Default for ModMatrixSlot {
    fn default() -> Self {
        Self {
            enabled: false,
            source: ModSource::Off,
            destination: ModDestination::Off,
            amount: 0.0,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy)]
pub struct DedicatedModSlot {
    pub enabled: bool,
    pub destination: ModDestination,
    pub amount: f32,
}

impl Default for DedicatedModSlot {
    fn default() -> Self {
        Self {
            enabled: false,
            destination: ModDestination::Off,
            amount: 0.0,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct ModMatrix {
    pub free_slots: [ModMatrixSlot; MOD_MATRIX_FREE_SLOT_COUNT],
    pub dedicated: [DedicatedModSlot; DedicatedModSource::COUNT],
}

impl Default for ModMatrix {
    fn default() -> Self {
        Self {
            free_slots: [ModMatrixSlot::default(); MOD_MATRIX_FREE_SLOT_COUNT],
            dedicated: [DedicatedModSlot::default(); DedicatedModSource::COUNT],
        }
    }
}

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

/// Master-clock step division relative to one quarter note.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClockDivision {
    Half,
    #[default]
    Quarter,
    Eighth,
    EighthHalfSwing,
    EighthSwing,
    EighthTriplet,
    Sixteenth,
    SixteenthHalfSwing,
    SixteenthSwing,
    SixteenthTriplet,
    ThirtySecond,
    ThirtySecondTriplet,
    SixtyFourthTriplet,
}

impl ClockDivision {
    pub const ALL: [Self; 13] = [
        Self::Half,
        Self::Quarter,
        Self::Eighth,
        Self::EighthHalfSwing,
        Self::EighthSwing,
        Self::EighthTriplet,
        Self::Sixteenth,
        Self::SixteenthHalfSwing,
        Self::SixteenthSwing,
        Self::SixteenthTriplet,
        Self::ThirtySecond,
        Self::ThirtySecondTriplet,
        Self::SixtyFourthTriplet,
    ];

    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Half,
            2 => Self::Eighth,
            3 => Self::EighthHalfSwing,
            4 => Self::EighthSwing,
            5 => Self::EighthTriplet,
            6 => Self::Sixteenth,
            7 => Self::SixteenthHalfSwing,
            8 => Self::SixteenthSwing,
            9 => Self::SixteenthTriplet,
            10 => Self::ThirtySecond,
            11 => Self::ThirtySecondTriplet,
            12 => Self::SixtyFourthTriplet,
            _ => Self::Quarter,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Half => 0,
            Self::Quarter => 1,
            Self::Eighth => 2,
            Self::EighthHalfSwing => 3,
            Self::EighthSwing => 4,
            Self::EighthTriplet => 5,
            Self::Sixteenth => 6,
            Self::SixteenthHalfSwing => 7,
            Self::SixteenthSwing => 8,
            Self::SixteenthTriplet => 9,
            Self::ThirtySecond => 10,
            Self::ThirtySecondTriplet => 11,
            Self::SixtyFourthTriplet => 12,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Half => "1/2",
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
            Self::EighthHalfSwing => "1/8 Half",
            Self::EighthSwing => "1/8 Swing",
            Self::EighthTriplet => "1/8 Trip",
            Self::Sixteenth => "1/16",
            Self::SixteenthHalfSwing => "1/16 Half",
            Self::SixteenthSwing => "1/16 Swing",
            Self::SixteenthTriplet => "1/16 Trip",
            Self::ThirtySecond => "1/32",
            Self::ThirtySecondTriplet => "1/32 Trip",
            Self::SixtyFourthTriplet => "1/64 Trip",
        }
    }

    /// Nominal master-clock steps per quarter note. Swing changes event timing,
    /// but not the continuous LFO's average frequency.
    pub const fn steps_per_quarter(self) -> f32 {
        match self {
            Self::Half => 0.5,
            Self::Quarter => 1.0,
            Self::Eighth | Self::EighthHalfSwing | Self::EighthSwing => 2.0,
            Self::EighthTriplet => 3.0,
            Self::Sixteenth | Self::SixteenthHalfSwing | Self::SixteenthSwing => 4.0,
            Self::SixteenthTriplet => 6.0,
            Self::ThirtySecond => 8.0,
            Self::ThirtySecondTriplet => 12.0,
            Self::SixtyFourthTriplet => 16.0,
        }
    }
}

/// LFO cycles relative to one master-clock step while clock sync is enabled.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LfoSyncDivision {
    Steps32,
    Steps16,
    Steps8,
    Steps6,
    Steps4,
    Steps3,
    Steps2,
    StepsOneAndHalf,
    #[default]
    Step1,
    StepTwoThirds,
    StepOneHalf,
    StepOneThird,
    StepOneQuarter,
    StepOneSixth,
    StepOneEighth,
    StepOneSixteenth,
}

impl LfoSyncDivision {
    pub const ALL: [Self; 16] = [
        Self::Steps32,
        Self::Steps16,
        Self::Steps8,
        Self::Steps6,
        Self::Steps4,
        Self::Steps3,
        Self::Steps2,
        Self::StepsOneAndHalf,
        Self::Step1,
        Self::StepTwoThirds,
        Self::StepOneHalf,
        Self::StepOneThird,
        Self::StepOneQuarter,
        Self::StepOneSixth,
        Self::StepOneEighth,
        Self::StepOneSixteenth,
    ];

    pub const fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Steps32,
            1 => Self::Steps16,
            2 => Self::Steps8,
            3 => Self::Steps6,
            4 => Self::Steps4,
            5 => Self::Steps3,
            6 => Self::Steps2,
            7 => Self::StepsOneAndHalf,
            9 => Self::StepTwoThirds,
            10 => Self::StepOneHalf,
            11 => Self::StepOneThird,
            12 => Self::StepOneQuarter,
            13 => Self::StepOneSixth,
            14 => Self::StepOneEighth,
            15 => Self::StepOneSixteenth,
            _ => Self::Step1,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Steps32 => 0,
            Self::Steps16 => 1,
            Self::Steps8 => 2,
            Self::Steps6 => 3,
            Self::Steps4 => 4,
            Self::Steps3 => 5,
            Self::Steps2 => 6,
            Self::StepsOneAndHalf => 7,
            Self::Step1 => 8,
            Self::StepTwoThirds => 9,
            Self::StepOneHalf => 10,
            Self::StepOneThird => 11,
            Self::StepOneQuarter => 12,
            Self::StepOneSixth => 13,
            Self::StepOneEighth => 14,
            Self::StepOneSixteenth => 15,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Steps32 => "32 Steps",
            Self::Steps16 => "16 Steps",
            Self::Steps8 => "8 Steps",
            Self::Steps6 => "6 Steps",
            Self::Steps4 => "4 Steps",
            Self::Steps3 => "3 Steps",
            Self::Steps2 => "2 Steps",
            Self::StepsOneAndHalf => "1.5 Steps",
            Self::Step1 => "1 Step",
            Self::StepTwoThirds => "2/3 Step",
            Self::StepOneHalf => "1/2 Step",
            Self::StepOneThird => "1/3 Step",
            Self::StepOneQuarter => "1/4 Step",
            Self::StepOneSixth => "1/6 Step",
            Self::StepOneEighth => "1/8 Step",
            Self::StepOneSixteenth => "1/16 Step",
        }
    }

    pub const fn cycles_per_step(self) -> f32 {
        match self {
            Self::Steps32 => 1.0 / 32.0,
            Self::Steps16 => 1.0 / 16.0,
            Self::Steps8 => 1.0 / 8.0,
            Self::Steps6 => 1.0 / 6.0,
            Self::Steps4 => 1.0 / 4.0,
            Self::Steps3 => 1.0 / 3.0,
            Self::Steps2 => 1.0 / 2.0,
            Self::StepsOneAndHalf => 2.0 / 3.0,
            Self::Step1 => 1.0,
            Self::StepTwoThirds => 3.0 / 2.0,
            Self::StepOneHalf => 2.0,
            Self::StepOneThird => 3.0,
            Self::StepOneQuarter => 4.0,
            Self::StepOneSixth => 6.0,
            Self::StepOneEighth => 8.0,
            Self::StepOneSixteenth => 16.0,
        }
    }

    pub fn rate_hz(self, bpm: f32, clock_division: ClockDivision) -> f32 {
        bpm.clamp(30.0, 250.0) / 60.0 * clock_division.steps_per_quarter() * self.cycles_per_step()
    }

    pub const fn from_rev2_raw(raw: u16) -> Self {
        Self::from_index(if raw >= 128 { 15 } else { raw as usize / 8 })
    }

    pub const fn rev2_raw(self) -> u16 {
        self.index() as u16 * 8
    }

    pub const fn from_p08_raw(raw: u16) -> Self {
        let index = raw.saturating_sub(151);
        Self::from_index(if index > 15 { 15 } else { index } as usize)
    }

    pub const fn p08_raw(self) -> u16 {
        151 + self.index() as u16
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy)]
pub struct LfoParams {
    pub rate_hz: f32,
    pub sync_division: LfoSyncDivision,
    pub depth: f32,
    pub waveform: LfoWaveform,
    pub destination: ModDestination,
    pub clock_sync: bool,
    pub key_sync: bool,
}

impl Default for LfoParams {
    fn default() -> Self {
        Self {
            rate_hz: MIN_LFO_RATE_HZ,
            sync_division: LfoSyncDivision::default(),
            depth: 0.0,
            waveform: LfoWaveform::Triangle,
            destination: ModDestination::Off,
            clock_sync: false,
            key_sync: true,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy)]
pub struct AuxEnvelopeParams {
    pub destination: ModDestination,
    pub amount: f32,
    pub velocity: f32,
    pub delay: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub repeat: bool,
}

impl Default for AuxEnvelopeParams {
    fn default() -> Self {
        Self {
            destination: ModDestination::Off,
            amount: 0.0,
            velocity: 0.0,
            delay: 0.0,
            attack: DEFAULT_ATTACK_SECONDS,
            decay: DEFAULT_DECAY_SECONDS,
            sustain: DEFAULT_SUSTAIN_LEVEL,
            release: DEFAULT_RELEASE_SECONDS,
            repeat: false,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct FilterParams {
    pub cutoff: f32,
    pub resonance: f32,
    pub poles: u8,
    pub key_track: f32,
    pub env_amount: f32,
    pub velocity: f32,
    pub audio_mod: f32,
    pub eg_delay: f32,
    pub eg_attack: f32,
    pub eg_decay: f32,
    pub eg_sustain: f32,
    pub eg_release: f32,
}

impl Default for FilterParams {
    fn default() -> Self {
        Self {
            cutoff: 1.0,
            resonance: 0.0,
            poles: 4,
            key_track: 0.0,
            env_amount: 0.0,
            velocity: 0.0,
            audio_mod: 0.0,
            eg_delay: 0.0,
            eg_attack: DEFAULT_ATTACK_SECONDS,
            eg_decay: DEFAULT_DECAY_SECONDS,
            eg_sustain: DEFAULT_SUSTAIN_LEVEL,
            eg_release: DEFAULT_RELEASE_SECONDS,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PanModMode {
    /// Pan modulation changes the width of the per-voice spread pattern.
    #[default]
    Alternate,
    /// Pan modulation moves the complete program left or right.
    Fixed,
}

impl PanModMode {
    pub const fn from_param(value: f32) -> Self {
        if value >= 0.5 {
            Self::Fixed
        } else {
            Self::Alternate
        }
    }

    pub const fn as_param(self) -> f32 {
        match self {
            Self::Alternate => 0.0,
            Self::Fixed => 1.0,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct AmplifierParams {
    pub pan_spread: f32,
    pub pan_mod_mode: PanModMode,
    pub initial_level: f32,
    pub env_amount: f32,
    pub velocity: f32,
    pub eg_delay: f32,
    pub eg_attack: f32,
    pub eg_decay: f32,
    pub eg_sustain: f32,
    pub eg_release: f32,
}

impl Default for AmplifierParams {
    fn default() -> Self {
        Self {
            pan_spread: 0.0,
            pan_mod_mode: PanModMode::Alternate,
            initial_level: 0.0,
            env_amount: 1.0,
            velocity: 1.0,
            eg_delay: 0.0,
            eg_attack: DEFAULT_ATTACK_SECONDS,
            eg_decay: DEFAULT_DECAY_SECONDS,
            eg_sustain: DEFAULT_SUSTAIN_LEVEL,
            eg_release: DEFAULT_RELEASE_SECONDS,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlideMode {
    #[default]
    FixedRate,
    FixedRateAuto,
    FixedTime,
    FixedTimeAuto,
}

impl GlideMode {
    pub const ALL: [Self; 4] = [
        Self::FixedRate,
        Self::FixedRateAuto,
        Self::FixedTime,
        Self::FixedTimeAuto,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    pub const fn is_fixed_time(self) -> bool {
        matches!(self, Self::FixedTime | Self::FixedTimeAuto)
    }

    pub const fn is_auto(self) -> bool {
        matches!(self, Self::FixedRateAuto | Self::FixedTimeAuto)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::FixedRate => "Fixed Rate",
            Self::FixedRateAuto => "Fixed Rate Auto",
            Self::FixedTime => "Fixed Time",
            Self::FixedTimeAuto => "Fixed Time Auto",
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyMode {
    #[default]
    Low,
    LowRetrigger,
    High,
    HighRetrigger,
    Last,
    LastRetrigger,
}

impl KeyMode {
    pub const ALL: [Self; 6] = [
        Self::Low,
        Self::LowRetrigger,
        Self::High,
        Self::HighRetrigger,
        Self::Last,
        Self::LastRetrigger,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "Low Note",
            Self::LowRetrigger => "Low / Retrig",
            Self::High => "High Note",
            Self::HighRetrigger => "High / Retrig",
            Self::Last => "Last Note",
            Self::LastRetrigger => "Last / Retrig",
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnisonMode {
    #[default]
    V1,
    V2,
    V3,
    V4,
    V5,
    V6,
    V7,
    V8,
    V9,
    V10,
    V11,
    V12,
    V13,
    V14,
    V15,
    V16,
    Chord,
}

impl UnisonMode {
    pub const ALL: [Self; 17] = [
        Self::V1,
        Self::V2,
        Self::V3,
        Self::V4,
        Self::V5,
        Self::V6,
        Self::V7,
        Self::V8,
        Self::V9,
        Self::V10,
        Self::V11,
        Self::V12,
        Self::V13,
        Self::V14,
        Self::V15,
        Self::V16,
        Self::Chord,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::V1 => "1 Voice",
            Self::V2 => "2 Voices",
            Self::V3 => "3 Voices",
            Self::V4 => "4 Voices",
            Self::V5 => "5 Voices",
            Self::V6 => "6 Voices",
            Self::V7 => "7 Voices",
            Self::V8 => "8 Voices",
            Self::V9 => "9 Voices",
            Self::V10 => "10 Voices",
            Self::V11 => "11 Voices",
            Self::V12 => "12 Voices",
            Self::V13 => "13 Voices",
            Self::V14 => "14 Voices",
            Self::V15 => "15 Voices",
            Self::V16 => "16 Voices",
            Self::Chord => "Chord",
        }
    }

    pub fn voice_count(self) -> Option<usize> {
        (self != Self::Chord).then_some(self.index() + 1)
    }
}

/// Rev2 chord-memory voicing stored as ascending intervals from its lowest note.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChordMemory {
    intervals: [u8; CHORD_MEMORY_CAPACITY],
    len: u8,
}

impl Default for ChordMemory {
    fn default() -> Self {
        Self {
            intervals: [0; CHORD_MEMORY_CAPACITY],
            len: 0,
        }
    }
}

impl ChordMemory {
    /// Build chord memory from root-relative semitone intervals.
    pub fn from_intervals(intervals: &[u8]) -> Self {
        let mut memory = Self::default();
        let count = intervals.len().min(CHORD_MEMORY_CAPACITY);
        memory.intervals[..count].copy_from_slice(&intervals[..count]);
        memory.len = count as u8;
        memory
    }

    pub fn from_notes(notes: impl IntoIterator<Item = u8>) -> Self {
        let mut present = [false; 128];
        for note in notes {
            if note < 128 {
                present[usize::from(note)] = true;
            }
        }
        let Some(root) = present.iter().position(|held| *held) else {
            return Self::default();
        };
        let mut memory = Self::default();
        for (note, held) in present.iter().copied().enumerate().skip(root) {
            if held && memory.len() < CHORD_MEMORY_CAPACITY {
                memory.intervals[usize::from(memory.len)] = (note - root) as u8;
                memory.len += 1;
            }
        }
        memory
    }

    pub fn intervals(&self) -> &[u8] {
        &self.intervals[..self.len()]
    }

    pub fn len(&self) -> usize {
        usize::from(self.len).min(CHORD_MEMORY_CAPACITY)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct OscillatorPatch {
    pub waveform: u8,
    pub enabled: bool,
    pub frequency: f32,
    pub fine_tune: f32,
    #[cfg_attr(feature = "serde", serde(alias = "shape"))]
    pub shape_mod: f32,
    pub level: f32,
    pub note_reset: bool,
    pub keyboard_on: bool,
    pub glide: f32,
}

/// Rev2 Shape Mod center: NRPN raw `50` maps to this float (square / neutral morph).
pub const REV2_SHAPE_MOD_CENTER: f32 = 0.5;

impl Default for OscillatorPatch {
    fn default() -> Self {
        Self {
            waveform: 0,
            enabled: false,
            frequency: 24.0,
            fine_tune: 0.0,
            shape_mod: REV2_SHAPE_MOD_CENTER,
            level: 1.0,
            note_reset: true,
            keyboard_on: true,
            glide: 0.0,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArpMode {
    #[default]
    Up,
    Down,
    UpDown,
    Assign,
    Random,
}

impl ArpMode {
    pub const ALL: [Self; 5] = [
        Self::Up,
        Self::Down,
        Self::UpDown,
        Self::Random,
        Self::Assign,
    ];

    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Down,
            2 => Self::UpDown,
            3 => Self::Assign,
            4 => Self::Random,
            _ => Self::Up,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Up => 0,
            Self::Down => 1,
            Self::UpDown => 2,
            Self::Assign => 3,
            Self::Random => 4,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArpSustainMode {
    ArpHold,
    #[default]
    Sustain,
    ArpHoldMom,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct ArpParams {
    pub enabled: bool,
    pub mode: ArpMode,
    pub range: u8,
    pub repeats: u8,
    pub relatch: bool,
    pub hold: bool,
    pub beat_sync: bool,
    pub sustain_mode: ArpSustainMode,
}

impl Default for ArpParams {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: ArpMode::Up,
            range: 1,
            repeats: 1,
            relatch: false,
            hold: false,
            beat_sync: false,
            sustain_mode: ArpSustainMode::default(),
        }
    }
}

/// One layer's complete sound parameters in a fixed-size serializable snapshot.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[derive(Debug, Clone)]
pub struct LayerPatch {
    pub osc1: OscillatorPatch,
    pub osc2: OscillatorPatch,
    pub osc_mix: f32,
    pub sub_osc_level: f32,
    pub noise_level: f32,
    pub hard_sync: bool,
    pub osc_slop: f32,
    pub glide_mode: GlideMode,
    pub glide_enabled: bool,
    pub pitch_bend_range: f32,
    pub key_mode: KeyMode,
    pub unison_enabled: bool,
    pub unison_mode: UnisonMode,
    pub unison_detune: f32,
    pub unison_chord: ChordMemory,
    pub bpm: f32,
    pub clock_divide: ClockDivision,
    pub filter: FilterParams,
    pub amplifier: AmplifierParams,
    pub aux_envelope: AuxEnvelopeParams,
    pub lfos: [LfoParams; LFO_COUNT],
    pub mod_matrix: ModMatrix,
    pub effects: EffectParams,
    pub arp: ArpParams,
    pub sequence: LayerSequence,
    #[cfg_attr(feature = "serde", serde(alias = "master_volume"))]
    pub program_volume: f32,
    pub name: PatchName,
}

impl LayerPatch {
    fn bool_f32(b: bool) -> f32 {
        if b { 1.0 } else { 0.0 }
    }

    fn lfo_waveform_index(lfo_waveform: LfoWaveform) -> f32 {
        lfo_waveform.index() as f32
    }

    /// Calls `f` once per parameter with the corresponding [`ParamId`] and value
    /// formatted for [`ControlMessage::SetParam`].
    /// Brings every field back inside the patch contract.
    ///
    /// Fields are public and deserialised directly, so a patch built or loaded
    /// outside [`Self::set_param`] can hold anything. Parameters are limited to
    /// their range, a NaN parameter takes its default, non-finite modulation
    /// amounts become zero and the sequences are normalised.
    pub fn validate(&mut self) {
        let mut values = [0.0; crate::PARAM_COUNT];
        self.for_each_param(|id, value| values[id.index()] = value);
        for id in ParamId::ALL {
            let value = values[id.index()];
            self.set_param(
                id,
                if value.is_nan() {
                    id.default_value()
                } else {
                    value
                },
            );
        }
        for slot in &mut self.mod_matrix.free_slots {
            slot.amount = mod_amount(slot.amount);
        }
        for slot in &mut self.mod_matrix.dedicated {
            slot.amount = mod_amount(slot.amount);
        }
        self.sequence.validate();
    }

    pub fn for_each_param(&self, mut f: impl FnMut(ParamId, f32)) {
        let s = Self::bool_f32;
        let wi = Self::lfo_waveform_index;

        for (slot, osc) in [(OscSlot::Osc1, &self.osc1), (OscSlot::Osc2, &self.osc2)] {
            let mut osc_param = |param, value| f(ParamId::rev2_osc(slot, param), value);
            osc_param(OscParam::Waveform, osc.waveform as f32);
            osc_param(OscParam::Enabled, s(osc.enabled));
            osc_param(OscParam::Pitch, osc.frequency);
            osc_param(OscParam::FineTune, osc.fine_tune);
            osc_param(OscParam::Shape, osc.shape_mod);
            osc_param(OscParam::Level, osc.level);
            osc_param(OscParam::NoteReset, s(osc.note_reset));
            osc_param(OscParam::KeyTrack, s(osc.keyboard_on));
            osc_param(OscParam::Glide, osc.glide);
        }

        f(ParamId::rev2(Rev2Param::Mix), self.osc_mix);
        f(ParamId::rev2(Rev2Param::SubLevel), self.sub_osc_level);
        f(ParamId::rev2(Rev2Param::NoiseLevel), self.noise_level);
        f(ParamId::rev2(Rev2Param::HardSync), s(self.hard_sync));
        f(ParamId::rev2(Rev2Param::Slop), self.osc_slop);
        f(
            ParamId::Voice(VoiceParam::GlideMode),
            self.glide_mode.index() as f32,
        );
        f(
            ParamId::Voice(VoiceParam::GlideEnabled),
            s(self.glide_enabled),
        );
        f(
            ParamId::Voice(VoiceParam::PitchBendRange),
            self.pitch_bend_range,
        );
        f(
            ParamId::Voice(VoiceParam::KeyMode),
            self.key_mode.index() as f32,
        );
        f(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            s(self.unison_enabled),
        );
        f(
            ParamId::Voice(VoiceParam::UnisonMode),
            self.unison_mode.index() as f32,
        );
        f(ParamId::Voice(VoiceParam::UnisonDetune), self.unison_detune);
        f(ParamId::Global(GlobalParam::Bpm), self.bpm);
        f(
            ParamId::Global(GlobalParam::ClockDivide),
            self.clock_divide.index() as f32,
        );

        f(ParamId::Filter(FilterParam::Cutoff), self.filter.cutoff);
        f(
            ParamId::Filter(FilterParam::Resonance),
            self.filter.resonance,
        );
        f(
            ParamId::Filter(FilterParam::Poles),
            if self.filter.poles <= 2 { 0.0 } else { 1.0 },
        );
        f(
            ParamId::Filter(FilterParam::KeyTrack),
            self.filter.key_track,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            self.filter.env_amount,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Velocity),
            self.filter.velocity,
        );
        f(
            ParamId::Filter(FilterParam::AudioMod),
            self.filter.audio_mod,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Delay),
            self.filter.eg_delay,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Attack),
            self.filter.eg_attack,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Decay),
            self.filter.eg_decay,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Sustain),
            self.filter.eg_sustain,
        );
        f(
            ParamId::Env(EnvId::Filter, EnvParam::Release),
            self.filter.eg_release,
        );

        f(ParamId::Amp(AmpParam::PanSpread), self.amplifier.pan_spread);
        f(
            ParamId::Amp(AmpParam::PanModMode),
            self.amplifier.pan_mod_mode.as_param(),
        );
        f(ParamId::Amp(AmpParam::Level), self.amplifier.initial_level);
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Amount),
            self.amplifier.env_amount,
        );
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Velocity),
            self.amplifier.velocity,
        );
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Delay),
            self.amplifier.eg_delay,
        );
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            self.amplifier.eg_attack,
        );
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Decay),
            self.amplifier.eg_decay,
        );
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Sustain),
            self.amplifier.eg_sustain,
        );
        f(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            self.amplifier.eg_release,
        );

        f(
            ParamId::AuxEnv(AuxEnvParam::Destination),
            self.aux_envelope.destination.index() as f32,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Amount),
            self.aux_envelope.amount,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Velocity),
            self.aux_envelope.velocity,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Delay),
            self.aux_envelope.delay,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Attack),
            self.aux_envelope.attack,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Decay),
            self.aux_envelope.decay,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Sustain),
            self.aux_envelope.sustain,
        );
        f(
            ParamId::Env(EnvId::Aux, EnvParam::Release),
            self.aux_envelope.release,
        );
        f(
            ParamId::AuxEnv(AuxEnvParam::Loop),
            s(self.aux_envelope.repeat),
        );

        for (slot, lfo) in LfoSlot::ALL.into_iter().zip(&self.lfos) {
            let mut lfo_param = |param, value| f(ParamId::Lfo(slot, param), value);
            lfo_param(LfoParam::Rate, lfo.rate_hz);
            lfo_param(LfoParam::Depth, lfo.depth);
            lfo_param(LfoParam::Waveform, wi(lfo.waveform));
            lfo_param(LfoParam::Destination, lfo.destination.index() as f32);
            lfo_param(LfoParam::ClockSync, s(lfo.clock_sync));
            lfo_param(LfoParam::SyncDivision, lfo.sync_division.index() as f32);
            lfo_param(LfoParam::KeySync, s(lfo.key_sync));
        }

        f(
            ParamId::Effect(EffectParam::Enabled),
            s(self.effects.enabled),
        );
        f(
            ParamId::Effect(EffectParam::Type),
            self.effects.effect_type.index() as f32,
        );
        f(ParamId::Effect(EffectParam::Mix), self.effects.mix);
        f(
            ParamId::Effect(EffectParam::ClockSync),
            s(self.effects.clock_sync),
        );
        f(ParamId::Effect(EffectParam::Param1), self.effects.param1);
        f(ParamId::Effect(EffectParam::Param2), self.effects.param2);

        f(ParamId::Arp(ArpParam::Enabled), s(self.arp.enabled));
        f(ParamId::Arp(ArpParam::Mode), self.arp.mode.index() as f32);
        f(
            ParamId::Arp(ArpParam::Range),
            (self.arp.range.saturating_sub(1)) as f32,
        );
        f(
            ParamId::Arp(ArpParam::Repeats),
            (self.arp.repeats.saturating_sub(1)) as f32,
        );
        f(ParamId::Arp(ArpParam::Relatch), s(self.arp.relatch));
        f(ParamId::Arp(ArpParam::Hold), s(self.arp.hold));
        f(ParamId::Arp(ArpParam::BeatSync), s(self.arp.beat_sync));
        f(
            ParamId::Arp(ArpParam::SustainMode),
            match self.arp.sustain_mode {
                ArpSustainMode::ArpHold => 0.0,
                ArpSustainMode::Sustain => 1.0,
                ArpSustainMode::ArpHoldMom => 2.0,
            },
        );
        f(
            ParamId::Sequencer(SequencerParam::Type),
            self.sequence.sequencer_type.index() as f32,
        );
        f(
            ParamId::Sequencer(SequencerParam::GatedMode),
            self.sequence.gated_mode.index() as f32,
        );

        f(
            ParamId::Global(GlobalParam::ProgramVolume),
            self.program_volume,
        );
        f(ParamId::Voice(VoiceParam::AnalogDrift), self.osc_slop);
    }

    pub fn for_each_modulation(&self, mut f: impl FnMut(ModRoute, ModMatrixSlot)) {
        for (index, slot) in self.mod_matrix.free_slots.iter().copied().enumerate() {
            f(ModRoute::Free(index), slot);
        }

        for (index, slot) in self.mod_matrix.dedicated.iter().copied().enumerate() {
            let source = DedicatedModSource::ALL[index];
            f(
                ModRoute::Dedicated(source),
                ModMatrixSlot {
                    enabled: slot.enabled,
                    source: source.source(),
                    destination: slot.destination,
                    amount: slot.amount,
                },
            );
        }
    }

    /// Updates one patch parameter using the same normalization as MIDI and UI hosts.
    /// Stores one parameter, limited to the range in its [`ParamSpec`].
    ///
    /// This is the only way a parameter value enters the patch from outside
    /// (control messages, MIDI, flash records), so a stored value can always be
    /// shown, saved and rendered. NaN is ignored and leaves the field as it was.
    ///
    /// [`ParamSpec`]: crate::ParamSpec
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        if value.is_nan() {
            return;
        }
        let value = id.spec().bound(value);
        let flag = value >= 0.5;
        match id {
            ParamId::Source(SourceParam::Rev2(Rev2Param::Osc(slot, param))) => {
                let osc = match slot {
                    OscSlot::Osc1 => &mut self.osc1,
                    OscSlot::Osc2 => &mut self.osc2,
                };
                match param {
                    OscParam::Waveform => osc.waveform = value as u8,
                    OscParam::Enabled => osc.enabled = flag,
                    OscParam::Pitch => osc.frequency = value,
                    OscParam::FineTune => osc.fine_tune = value,
                    OscParam::Shape => osc.shape_mod = value,
                    OscParam::Level => osc.level = value,
                    OscParam::NoteReset => osc.note_reset = flag,
                    OscParam::KeyTrack => osc.keyboard_on = flag,
                    OscParam::Glide => osc.glide = value,
                }
            }
            ParamId::Source(SourceParam::Rev2(Rev2Param::Mix)) => self.osc_mix = value,
            ParamId::Source(SourceParam::Rev2(Rev2Param::SubLevel)) => self.sub_osc_level = value,
            ParamId::Source(SourceParam::Rev2(Rev2Param::NoiseLevel)) => self.noise_level = value,
            ParamId::Source(SourceParam::Rev2(Rev2Param::HardSync)) => self.hard_sync = flag,
            ParamId::Source(SourceParam::Rev2(Rev2Param::Slop))
            | ParamId::Voice(VoiceParam::AnalogDrift) => self.osc_slop = value,
            ParamId::Voice(VoiceParam::GlideMode) => {
                self.glide_mode = GlideMode::from_index(value as usize)
            }
            ParamId::Voice(VoiceParam::GlideEnabled) => self.glide_enabled = flag,
            ParamId::Voice(VoiceParam::PitchBendRange) => {
                self.pitch_bend_range = value.clamp(0.0, 12.0)
            }
            ParamId::Voice(VoiceParam::KeyMode) => {
                self.key_mode = KeyMode::from_index(value as usize)
            }
            ParamId::Voice(VoiceParam::UnisonEnabled) => self.unison_enabled = flag,
            ParamId::Voice(VoiceParam::UnisonMode) => {
                self.unison_mode = UnisonMode::from_index(value as usize)
            }
            ParamId::Voice(VoiceParam::UnisonDetune) => {
                self.unison_detune = value.clamp(0.0, UNISON_DETUNE_MAX_CENTS)
            }
            ParamId::Global(GlobalParam::Bpm) => self.bpm = value.clamp(30.0, 250.0),
            ParamId::Global(GlobalParam::ClockDivide) => {
                self.clock_divide = ClockDivision::from_index(value as usize)
            }
            ParamId::Filter(FilterParam::Cutoff) => self.filter.cutoff = value,
            ParamId::Filter(FilterParam::Resonance) => self.filter.resonance = value,
            ParamId::Filter(FilterParam::Poles) => self.filter.poles = if flag { 4 } else { 2 },
            ParamId::Filter(FilterParam::KeyTrack) => self.filter.key_track = value,
            ParamId::Env(EnvId::Filter, EnvParam::Amount) => self.filter.env_amount = value,
            ParamId::Env(EnvId::Filter, EnvParam::Velocity) => self.filter.velocity = value,
            ParamId::Filter(FilterParam::AudioMod) => self.filter.audio_mod = value,
            ParamId::Env(EnvId::Filter, EnvParam::Delay) => self.filter.eg_delay = value,
            ParamId::Env(EnvId::Filter, EnvParam::Attack) => self.filter.eg_attack = value,
            ParamId::Env(EnvId::Filter, EnvParam::Decay) => self.filter.eg_decay = value,
            ParamId::Env(EnvId::Filter, EnvParam::Sustain) => self.filter.eg_sustain = value,
            ParamId::Env(EnvId::Filter, EnvParam::Release) => self.filter.eg_release = value,
            ParamId::Amp(AmpParam::PanSpread) => self.amplifier.pan_spread = value,
            ParamId::Amp(AmpParam::PanModMode) => {
                self.amplifier.pan_mod_mode = PanModMode::from_param(value)
            }
            ParamId::Amp(AmpParam::Level) => self.amplifier.initial_level = value.clamp(0.0, 1.0),
            ParamId::Env(EnvId::Amp, EnvParam::Amount) => self.amplifier.env_amount = value,
            ParamId::Env(EnvId::Amp, EnvParam::Velocity) => self.amplifier.velocity = value,
            ParamId::Env(EnvId::Amp, EnvParam::Delay) => self.amplifier.eg_delay = value,
            ParamId::Env(EnvId::Amp, EnvParam::Attack) => self.amplifier.eg_attack = value,
            ParamId::Env(EnvId::Amp, EnvParam::Decay) => self.amplifier.eg_decay = value,
            ParamId::Env(EnvId::Amp, EnvParam::Sustain) => self.amplifier.eg_sustain = value,
            ParamId::Env(EnvId::Amp, EnvParam::Release) => self.amplifier.eg_release = value,
            ParamId::AuxEnv(AuxEnvParam::Destination) => {
                self.aux_envelope.destination = ModDestination::from_index(value as usize)
            }
            ParamId::Env(EnvId::Aux, EnvParam::Amount) => self.aux_envelope.amount = value,
            ParamId::Env(EnvId::Aux, EnvParam::Velocity) => self.aux_envelope.velocity = value,
            ParamId::Env(EnvId::Aux, EnvParam::Delay) => self.aux_envelope.delay = value,
            ParamId::Env(EnvId::Aux, EnvParam::Attack) => self.aux_envelope.attack = value,
            ParamId::Env(EnvId::Aux, EnvParam::Decay) => self.aux_envelope.decay = value,
            ParamId::Env(EnvId::Aux, EnvParam::Sustain) => self.aux_envelope.sustain = value,
            ParamId::Env(EnvId::Aux, EnvParam::Release) => self.aux_envelope.release = value,
            ParamId::AuxEnv(AuxEnvParam::Loop) => self.aux_envelope.repeat = flag,
            ParamId::Lfo(slot, param) => {
                let lfo = &mut self.lfos[slot.index()];
                match param {
                    LfoParam::Rate => lfo.rate_hz = value,
                    LfoParam::Depth => lfo.depth = value,
                    LfoParam::Waveform => lfo.waveform = LfoWaveform::from_index(value as usize),
                    LfoParam::Destination => {
                        lfo.destination = ModDestination::from_index(value as usize)
                    }
                    LfoParam::ClockSync => lfo.clock_sync = flag,
                    LfoParam::SyncDivision => {
                        lfo.sync_division = LfoSyncDivision::from_index(value as usize)
                    }
                    LfoParam::KeySync => lfo.key_sync = flag,
                }
            }
            ParamId::Effect(EffectParam::Enabled) => self.effects.enabled = flag,
            ParamId::Effect(EffectParam::Type) => {
                self.effects.effect_type = EffectType::from_index(value as usize)
            }
            ParamId::Effect(EffectParam::Mix) => self.effects.mix = value,
            ParamId::Effect(EffectParam::ClockSync) => self.effects.clock_sync = flag,
            ParamId::Effect(EffectParam::Param1) => self.effects.param1 = value,
            ParamId::Effect(EffectParam::Param2) => self.effects.param2 = value,
            ParamId::Global(GlobalParam::ProgramVolume) => self.program_volume = value,
            ParamId::Arp(ArpParam::Enabled) => self.arp.enabled = flag,
            ParamId::Arp(ArpParam::Mode) => self.arp.mode = ArpMode::from_index(value as usize),
            ParamId::Arp(ArpParam::Range) => self.arp.range = (value as u8).clamp(0, 2) + 1,
            ParamId::Arp(ArpParam::Repeats) => self.arp.repeats = (value as u8).clamp(0, 2) + 1,
            ParamId::Arp(ArpParam::Relatch) => self.arp.relatch = flag,
            ParamId::Arp(ArpParam::Hold) => self.arp.hold = flag,
            ParamId::Arp(ArpParam::BeatSync) => self.arp.beat_sync = flag,
            ParamId::Arp(ArpParam::SustainMode) => {
                self.arp.sustain_mode = match value as usize {
                    0 => ArpSustainMode::ArpHold,
                    2 => ArpSustainMode::ArpHoldMom,
                    _ => ArpSustainMode::Sustain,
                }
            }
            ParamId::Sequencer(SequencerParam::Type) => {
                self.sequence.sequencer_type = crate::SequencerType::from_index(value as usize)
            }
            ParamId::Sequencer(SequencerParam::GatedMode) => {
                self.sequence.gated_mode = crate::GatedSequencerMode::from_index(value as usize)
            }
            ParamId::Amp(AmpParam::Drive) => {}
        }
    }

    pub fn set_modulation(
        &mut self,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    ) {
        match route {
            ModRoute::Free(index) => {
                if let Some(slot) = self.mod_matrix.free_slots.get_mut(index) {
                    slot.enabled = enabled;
                    slot.source = source;
                    slot.destination = destination;
                    slot.amount = mod_amount(amount);
                }
            }
            ModRoute::Dedicated(dedicated) => {
                if let Some(slot) = self.mod_matrix.dedicated.get_mut(dedicated.index()) {
                    slot.enabled = enabled;
                    slot.destination = destination;
                    slot.amount = mod_amount(amount);
                }
            }
        }
    }

    pub fn set_modulation_param(&mut self, route: ModRoute, parameter: crate::ModulationParam) {
        match route {
            ModRoute::Free(index) => {
                if let Some(slot) = self.mod_matrix.free_slots.get_mut(index) {
                    match parameter {
                        crate::ModulationParam::Source(source) => slot.source = source,
                        crate::ModulationParam::Destination(destination) => {
                            slot.destination = destination
                        }
                        crate::ModulationParam::Amount(amount) => slot.amount = mod_amount(amount),
                    }
                    slot.enabled =
                        slot.source != ModSource::Off && slot.destination != ModDestination::Off;
                }
            }
            ModRoute::Dedicated(source) => {
                if let Some(slot) = self.mod_matrix.dedicated.get_mut(source.index()) {
                    match parameter {
                        crate::ModulationParam::Destination(destination) => {
                            slot.destination = destination
                        }
                        crate::ModulationParam::Amount(amount) => slot.amount = mod_amount(amount),
                        crate::ModulationParam::Source(_) => {}
                    }
                    slot.enabled = slot.destination != ModDestination::Off;
                }
            }
        }
    }
}

/// A modulation amount as the voices use it: -1 to 1, and no modulation for
/// a value that is not a number.
fn mod_amount(amount: f32) -> f32 {
    if amount.is_nan() {
        0.0
    } else {
        amount.clamp(-1.0, 1.0)
    }
}

impl Default for LayerPatch {
    fn default() -> Self {
        Self {
            osc1: OscillatorPatch {
                enabled: true,
                ..OscillatorPatch::default()
            },
            osc2: OscillatorPatch::default(),
            osc_mix: 0.0,
            sub_osc_level: 0.0,
            noise_level: 0.0,
            hard_sync: false,
            osc_slop: 0.0,
            glide_mode: GlideMode::default(),
            glide_enabled: false,
            pitch_bend_range: 2.0,
            key_mode: KeyMode::default(),
            unison_enabled: false,
            unison_mode: UnisonMode::default(),
            unison_detune: 0.0,
            unison_chord: ChordMemory::default(),
            bpm: crate::DEFAULT_TEMPO_BPM,
            clock_divide: ClockDivision::default(),
            filter: FilterParams {
                cutoff: prophet::filter_cutoff_max_hz(),
                ..FilterParams::default()
            },
            amplifier: AmplifierParams::default(),
            aux_envelope: AuxEnvelopeParams::default(),
            lfos: [LfoParams::default(); LFO_COUNT],
            mod_matrix: ModMatrix::default(),
            effects: EffectParams::default(),
            arp: ArpParams::default(),
            sequence: crate::LayerSequence::default(),
            program_volume: 0.8,
            name: PatchName::new(),
        }
    }
}

#[cfg(all(test, feature = "serde"))]
mod tests {
    #[test]
    fn set_param_limits_values_to_the_spec_range_and_ignores_nan() {
        let mut patch = super::LayerPatch::default();
        for id in crate::ParamId::ALL {
            let spec = id.spec();
            if spec.hidden {
                continue;
            }
            let read = |patch: &super::LayerPatch| {
                let mut found = f32::NAN;
                patch.for_each_param(|param, value| {
                    if param == id {
                        found = value;
                    }
                });
                found
            };
            patch.set_param(id, f32::INFINITY);
            assert_eq!(read(&patch), spec.max, "{id:?} upper bound");
            patch.set_param(id, f32::NEG_INFINITY);
            assert_eq!(read(&patch), spec.min, "{id:?} lower bound");
            patch.set_param(id, f32::NAN);
            assert_eq!(read(&patch), spec.min, "{id:?} after NaN");
        }
    }

    use super::*;

    #[test]
    fn patch_name_round_trips_through_serde() {
        let mut patch = LayerPatch::default();
        patch.name.push_str("LosVangelis2041").unwrap();
        let encoded = serde_json::to_value(&patch).unwrap();
        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.name.as_str(), "LosVangelis2041");
    }

    #[test]
    fn obsolete_glide_time_field_is_ignored_when_loading_old_patches() {
        let mut encoded = serde_json::to_value(LayerPatch::default()).unwrap();
        encoded
            .as_object_mut()
            .unwrap()
            .insert("glide_time".into(), serde_json::json!(8.0));

        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();

        assert_eq!(decoded.osc1.glide, 0.0);
        assert_eq!(decoded.osc2.glide, 0.0);
    }

    #[test]
    fn clock_divisions_have_stable_indices_and_nominal_rates() {
        let expected = [
            0.5, 1.0, 2.0, 2.0, 2.0, 3.0, 4.0, 4.0, 4.0, 6.0, 8.0, 12.0, 16.0,
        ];
        for (index, division) in ClockDivision::ALL.iter().copied().enumerate() {
            assert_eq!(division.index(), index);
            assert_eq!(ClockDivision::from_index(index), division);
            assert_eq!(division.steps_per_quarter(), expected[index]);
        }
    }

    #[test]
    fn lfo_sync_divisions_have_stable_hardware_ratios() {
        let expected = [
            1.0 / 32.0,
            1.0 / 16.0,
            1.0 / 8.0,
            1.0 / 6.0,
            1.0 / 4.0,
            1.0 / 3.0,
            1.0 / 2.0,
            2.0 / 3.0,
            1.0,
            3.0 / 2.0,
            2.0,
            3.0,
            4.0,
            6.0,
            8.0,
            16.0,
        ];
        for (index, division) in LfoSyncDivision::ALL.iter().copied().enumerate() {
            assert_eq!(division.index(), index);
            assert_eq!(LfoSyncDivision::from_index(index), division);
            assert_eq!(division.cycles_per_step(), expected[index]);
            assert_eq!(LfoSyncDivision::from_rev2_raw((index * 8) as u16), division);
            assert_eq!(LfoSyncDivision::from_p08_raw(151 + index as u16), division);
            assert_eq!(division.rev2_raw(), (index * 8) as u16);
            assert_eq!(division.p08_raw(), 151 + index as u16);
        }
        for raw in 0..=150 {
            assert_eq!(
                LfoSyncDivision::from_rev2_raw(raw),
                LfoSyncDivision::from_index((usize::from(raw) / 8).min(15))
            );
        }
    }

    #[test]
    fn typed_clock_fields_round_trip_through_serde() {
        let mut patch = LayerPatch {
            clock_divide: ClockDivision::SixteenthTriplet,
            ..Default::default()
        };
        patch.lfos[2].clock_sync = true;
        patch.lfos[2].sync_division = LfoSyncDivision::StepTwoThirds;
        let encoded = serde_json::to_value(&patch).unwrap();
        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.clock_divide, ClockDivision::SixteenthTriplet);
        assert_eq!(
            decoded.lfos[2].sync_division,
            LfoSyncDivision::StepTwoThirds
        );
    }

    #[test]
    fn decode_patch_name_trims_trailing_spaces() {
        let mut bytes = [b' '; PATCH_NAME_CAPACITY];
        bytes[..15].copy_from_slice(b"LosVangelis2041");
        assert_eq!(decode_patch_name(&bytes).as_str(), "LosVangelis2041");
    }

    #[test]
    fn vca_initial_level_round_trips_through_serde() {
        let mut patch = LayerPatch::default();
        patch.amplifier.initial_level = 0.5;
        let encoded = serde_json::to_value(&patch).unwrap();
        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.amplifier.initial_level, 0.5);
    }

    #[test]
    fn pan_mod_mode_round_trips_through_serde() {
        let mut patch = LayerPatch::default();
        patch.amplifier.pan_mod_mode = PanModMode::Fixed;
        let encoded = serde_json::to_value(&patch).unwrap();
        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.amplifier.pan_mod_mode, PanModMode::Fixed);
    }

    #[test]
    fn chord_memory_preserves_voicing_and_round_trips() {
        let mut patch = LayerPatch {
            unison_mode: UnisonMode::Chord,
            ..Default::default()
        };
        patch.unison_chord = ChordMemory::from_notes([64, 67, 72]);
        assert_eq!(patch.unison_chord.intervals(), &[0, 3, 8]);
        let encoded = serde_json::to_value(&patch).unwrap();
        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.unison_mode, UnisonMode::Chord);
        assert_eq!(decoded.unison_chord, patch.unison_chord);
    }

    #[test]
    fn old_patch_without_chord_memory_gets_an_empty_default() {
        let patch = LayerPatch::default();
        let mut encoded = serde_json::to_value(&patch).unwrap();
        encoded.as_object_mut().unwrap().remove("unison_chord");
        let decoded: LayerPatch = serde_json::from_value(encoded).unwrap();
        assert!(decoded.unison_chord.is_empty());
    }
}
