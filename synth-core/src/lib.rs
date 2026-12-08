//! Virtual-analog synthesis engine for Rust.
//!
//! `synth-core` is a `#![no_std]` library that implements a complete subtractive
//! synthesizer voice: dual band-limited oscillators, sub oscillator, noise, a
//! nonlinear ladder filter, three envelopes, and four LFOs. Sixteen voices are
//! rendered in blocks of [`VOICES_PER_BLOCK`] voices (eight, or four or one on the
//! Micro builds) held in SIMD registers, so each [`VoiceBlock`] processes several
//! notes in parallel whatever the register width.
//!
//! DSP algorithms are based on *Designing Software Synthesizer Plugins in C++*
//! by Will C. Pirkle, adapted to the Prophet Rev2 architecture and ported to
//! Rust with SIMD voice rendering.
//!
//! # Architecture
//!
//! ```text
//! ControlMessage ──► SynthEngine ──► LayerEngine(s) ──► VoicePool ──► stereo sum
//!                         │                │                 │
//!                         │                │                 └── [VoiceBlock; VOICE_PACKS]
//!                         │                └── allocation / patch / effects state
//!                         └── layer targeting / note routing / topology
//! ```
//!
//! Host applications send [`ControlMessage`] values (note events, MIDI
//! controllers, and [`ParamId`] parameter updates). [`SynthEngine`] drains
//! those messages and fills an output buffer each audio callback.
//!
//! # Quick start
//!
//! ```
//! use synth_core::{SynthEngine, VOICE_PACKS};
//!
//! let mut engine = SynthEngine::<VOICE_PACKS>::new(synth_core::DEFAULT_SAMPLE_RATE);
//! engine.note_on(60, 1.0);
//!
//! let mut mono = [0.0f32; 256];
//! engine.process(&mut mono);
//! ```
//!
//! # Modules
//!
//! - [`dsp`] — generic signal processing (oscillators, filter, envelopes, LFOs)
//! - [`engine`] — top-level [`SynthEngine`] and master gain
//! - [`midi`] — MIDI clock, program import, and instrument SysEx codecs
//! - [`voice`] — layer allocation, shared voice storage, and per-block DSP chain
//! - [`patch`] — parameter bundles and LFO destinations

#![no_std]
#![cfg_attr(feature = "engine-measured-rev2", allow(long_running_const_eval))]

#[cfg(not(any(
    all(feature = "wide-8", not(feature = "wide-4"), not(feature = "wide-1")),
    all(feature = "wide-4", not(feature = "wide-8"), not(feature = "wide-1")),
    all(feature = "wide-1", not(feature = "wide-8"), not(feature = "wide-4")),
)))]
compile_error!("Exactly one of the `wide-8`, `wide-4`, or `wide-1` features must be enabled.");

#[cfg(all(feature = "voice-block-1", feature = "voice-block-4"))]
compile_error!("At most one of the `voice-block-1` and `voice-block-4` features may be enabled.");

#[cfg(not(any(feature = "engine-analog-rev2", feature = "engine-measured-rev2")))]
compile_error!(
    "At least one source engine is required; enable `engine-analog-rev2`, `engine-measured-rev2`, or `engine-all`."
);

pub(crate) mod arp;
pub mod control_clock;
pub mod dsp;
pub mod effects;
pub mod engine;
pub mod fixed_index_list;
pub mod math;
pub mod midi;
pub mod param_id;
pub mod param_spec;
pub mod patch;
pub mod patch_storage;
pub(crate) mod pressed_keys;
pub mod profiling;
pub mod program;
mod rate_adapter;
pub mod sequencer;
pub mod tempo;
pub mod tuning;
pub mod voice;

pub use arp::{ArpMode, ArpParams, ArpSustainMode};
pub use control_clock::{ControlClock, MAX_CONTROL_DIVISOR};
#[cfg(feature = "engine-measured-rev2")]
pub use dsp::{MONOLOGUE_MEASURED_PROFILE, PROPHET5_MEASURED_PROFILE};
pub use dsp::{
    MeasuredBankId, MeasuredSupportStatus, oscillator::analog_oscillator::REV2_SHAPE_MOD_CENTER,
};
pub use effects::{EffectModulation, EffectParams, EffectType, Effects};
pub use engine::{
    EngineInitError, LayerPlaybackStatus, MIN_SAMPLE_RATE, SynthEngine, SynthEngineWithMemory,
};
pub use param_id::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EnvId, EnvParam, FilterParam, GlobalParam,
    LfoParam, LfoSlot, ParamId, SequencerParam, VoiceParam,
};
pub use param_spec::{PARAM_COUNT, ParamGroup, ParamKind, ParamSpec, ParamUnit};
pub use patch::{
    AmplifierParams, AuxEnvelopeParams, ChordMemory, DedicatedModSlot, DedicatedModSource,
    FilterParams, GlideMode, LFO_COUNT, LayerPatch, LfoParams, LfoSyncDivision,
    MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, ModMatrix, ModMatrixSlot, ModRoute, ModSource,
    OscillatorPatch, PanModMode, PatchName, UNISON_DETUNE_MAX_CENTS, UnisonMode,
};
pub use patch_storage::{PATCH_RECORD_SIZE, PatchRecord, PatchRecordError};
pub use pressed_keys::KeyMode;
pub use profiling::{RenderProfiler, RenderStage};
pub use program::{LayerId, LayerMode, LayerTarget, MAX_SPLIT_POINT, Patch};
#[cfg(feature = "serde")]
pub use program::{PATCH_SCHEMA_VERSION, PatchFile};
pub use sequencer::model::{
    GatedDestination, GatedSequence, GatedSequencerMode, GatedStep, GatedTrack, LayerSequence,
    PolyLaneStep, PolyNote, PolySequence, PolyStep, PolyVelocity, SequenceClear, SequenceUpdate,
    SequencerFeedback, SequencerRecordCommand, SequencerType,
};
pub use tempo::{ClockDivision, DEFAULT_TEMPO_BPM};
pub use voice::{
    BLOCK_REGISTERS, PerformanceModulation, VOICES_PER_BLOCK, VoiceBlock, VoiceDriver,
    VoicesArrayOf, VoicesVecF32, glide_seconds,
};
pub use voice::{OscParam, OscSlot, OscillatorPreview, Rev2Param, SourceEngineKind, SourceParam};

use crate::{
    dsp::{FilterOversampling, FilterType},
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
};

/// One independently addressable field of a modulation route.
///
/// MIDI NRPN messages update modulation source, amount, and destination as
/// separate parameters, whereas the UI normally submits a complete route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModulationParam {
    Source(ModSource),
    Destination(ModDestination),
    Amount(f32),
}

/// Host-to-engine control and performance input.
pub enum ControlMessage {
    SetParam {
        target: LayerTarget,
        param: ParamId,
        value: f32,
    },
    /// Replaces the native chord-memory voicing used by unison Chord mode.
    SetUnisonChord {
        target: LayerTarget,
        chord: ChordMemory,
    },
    /// Updates the local tempo used when an external MIDI clock is not active.
    SetTempoBpm {
        target: LayerTarget,
        bpm: f32,
    },
    SetMidiClockMode(MidiClockMode),
    /// Sets the device-global master output level (not stored in the patch).
    SetMasterVolume(f32),
    MidiRealtime(MidiRealtimeEvent),
    SetModulation {
        target: LayerTarget,
        route: ModRoute,
        enabled: bool,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    },
    SetModulationParam {
        target: LayerTarget,
        route: ModRoute,
        parameter: ModulationParam,
    },
    SetSequence {
        target: LayerTarget,
        update: SequenceUpdate,
    },
    SetSequencerTransport {
        target: LayerTarget,
        command: sequencer::model::SequencerTransportCommand,
    },
    /// Convenience transport control used by UI and Rev2 play/stop NRPN paths.
    SetSequencerRunning {
        target: LayerTarget,
        running: bool,
    },
    SequencerRecord {
        target: LayerTarget,
        command: SequencerRecordCommand,
    },
    ClearSequence {
        target: LayerTarget,
        section: SequenceClear,
    },
    SetLayerMode(LayerMode),
    SetSplitPoint(u8),
    SetEditLayer(LayerId),
    /// Changes nonlinear filter self-oscillation oversampling without rebuilding
    /// the audio stream.
    SetFilterOversampling(FilterOversampling),
    /// Sets how many samples pass between modulation updates (1 = sample rate).
    SetControlDivisor(u32),
    /// Selects a filter model and resets its per-voice DSP state.
    SetFilterType(FilterType),
    /// Lets the two-pole filter self-oscillate at the top of the resonance
    /// knob, as the Peak's does, instead of stopping just short, as the Rev2's
    /// does. An instrument voicing, not part of the patch.
    SetTwoPoleSelfOscillation(bool),
    /// Adds the saturation that follows the Peak's filter: harmonics on
    /// self-oscillation, distortion on loud patches. An instrument voicing,
    /// not part of the patch.
    SetFilterOutputSaturation(bool),
    /// Selects the source engine outside patch state.
    SetSourceEngine(SourceEngineKind),
    /// Selects the BLEP kernel without making it part of patch state.
    SetBlepMethod(dsp::BandlimitingMethod),
    /// Selects a compiled measured bank without making it part of patch state.
    SetMeasuredBank(MeasuredBankId),
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    AllNotesOff,
    PitchBend {
        value: f32,
    },
    ModWheel {
        value: f32,
    },
    Pressure {
        value: f32,
    },
    SustainPedal {
        pressed: bool,
    },
    ControlChange {
        controller: u8,
        value: f32,
    },
}

impl ControlMessage {
    /// Whether the message carries a NaN value.
    ///
    /// NaN has no meaning as a control value and survives every clamp, so the
    /// engine drops such a message instead of letting it into the DSP state.
    /// Infinities are left alone: the receiving parameter clamps them to the
    /// end of its range.
    pub(crate) fn carries_nan(&self) -> bool {
        match *self {
            Self::SetParam { value, .. }
            | Self::SetMasterVolume(value)
            | Self::PitchBend { value }
            | Self::ModWheel { value }
            | Self::Pressure { value }
            | Self::ControlChange { value, .. } => value.is_nan(),
            Self::SetTempoBpm { bpm, .. } => bpm.is_nan(),
            Self::NoteOn { velocity, .. } => velocity.is_nan(),
            Self::SetModulation { amount, .. } => amount.is_nan(),
            Self::SetModulationParam { parameter, .. } => {
                matches!(parameter, ModulationParam::Amount(amount) if amount.is_nan())
            }
            _ => false,
        }
    }

    /// Builds an edit-layer parameter update for controls without an explicit layer.
    pub const fn edit_param(param: ParamId, value: f32) -> Self {
        Self::SetParam {
            target: LayerTarget::Edit,
            param,
            value,
        }
    }

    /// Builds an edit-layer chord-memory update.
    pub const fn edit_unison_chord(chord: ChordMemory) -> Self {
        Self::SetUnisonChord {
            target: LayerTarget::Edit,
            chord,
        }
    }
}

/// Total polyphonic voice count.
pub const VOICE_COUNT: usize = 16;
/// Number of [`VoiceBlock`] instances (`VOICE_COUNT / VOICES_PER_BLOCK`).
pub const VOICE_PACKS: usize = VOICE_COUNT / VOICES_PER_BLOCK;
const _: () = assert!(VOICE_COUNT.is_multiple_of(VOICES_PER_BLOCK));

/// Default sample rate used when constructing DSP objects (44.1 kHz).
pub const DEFAULT_SAMPLE_RATE: f32 = 44100.0;
