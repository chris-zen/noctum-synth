//! The Prophet Rev2 instrument: parameters, patch format, MIDI mapping,
//! modulation, sequencers, voice wiring and the engine that plays them.

mod control;
pub mod engine;
mod layer;
pub mod midi;
pub mod param_id;
pub mod param_spec;
pub mod patch;
pub mod patch_storage;
pub mod program;
pub mod sequencer;
pub mod units;
pub mod voice;

pub use control::{ControlMessage, ModulationParam};
pub use engine::{
    EngineInitError, LayerPlaybackStatus, MIN_SAMPLE_RATE, SynthEngine, SynthEngineWithMemory,
};
pub use layer::{ActiveNotes, LayerEngine, VoicePool, VoiceRegion};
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
pub use program::{LayerId, LayerMode, LayerTarget, MAX_SPLIT_POINT, Patch};
#[cfg(feature = "serde")]
pub use program::{PATCH_SCHEMA_VERSION, PatchFile};
pub use sequencer::model::{
    GatedDestination, GatedSequence, GatedSequencerMode, GatedStep, GatedTrack, LayerSequence,
    PolyLaneStep, PolyNote, PolySequence, PolyStep, PolyVelocity, SequenceClear, SequenceUpdate,
    SequencerFeedback, SequencerRecordCommand, SequencerType,
};
pub use voice::{
    OscParam, OscSlot, OscillatorPreview, PerformanceModulation, Rev2Param, SourceEngineKind,
    SourceParam, VoiceBlock, VoiceDriver, glide_seconds,
};
