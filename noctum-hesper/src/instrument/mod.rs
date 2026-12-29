//! Hesper: a sixteen-voice, two-layer subtractive synthesizer.
//!
//! Everything specific to this instrument lives here. It is built from the
//! generic parts in `noctum-core` ([`noctum_core::dsp`], including its effect blocks,
//! the arpeggiator, [`noctum_core::tempo`], [`noctum_core::voice`],
//! [`noctum_core::midi::clock`]) and depends on no other instrument.
//!
//! Hosts use the names re-exported from this module:
//! `noctum_hesper::instrument::{Synth, ControlMessage, ParamId, Patch}`.
//!
//! # Files
//!
//! - [`param_id`], [`param_spec`] — the parameter list, and each parameter's
//!   key, range, unit and description
//! - [`patch`], [`program`] — one layer's sound ([`LayerPatch`]), the two-layer
//!   [`Patch`], modulation sources, destinations and matrix
//! - [`patch_storage`] — compact patch records for non-volatile storage
//! - [`positions`] — the place of each parameter in a stored program
//! - `preset` — programs in the Noctum preset format
//! - [`units`] — conversions between Prophet panel values and engine units,
//!   and SysEx packing; also used by [`crate::prophet_08`]
//! - [`midi`] — CC and NRPN codec, program SysEx to and from [`Patch`], bank
//!   and program selection
//! - [`sequencer`] — gated and polyphonic sequencers
//! - [`voice`] — the voice chain: [`VoiceDriver`], [`VoiceBlock`], modulation,
//!   source engines, and the filter, amplifier, pan, envelope and LFO wrappers
//! - `layer` — [`Layer`]: voice pool, note allocation, unison,
//!   arpeggiator and sequencer hookup for one layer
//! - `control` — [`ControlMessage`], the host-to-engine protocol
//! - `master_volume` — the curve from a volume control to a gain
//! - [`effects`] — the effect section: algorithm choice, mix, the two
//!   effect knobs and clock sync, mapped onto `noctum_core::dsp::effects`
//! - [`engine`] — [`Synth`]: layers, effects, MIDI clock, rendering
//!
//! # Generic in spirit, still here
//!
//! These were moved with the instrument because they use its types. They are
//! candidates for the generic half once a second instrument needs them:
//!
//! - the voice pool and note allocation in `layer`;
//! - the sequencers: a gated track's destination is a Rev2 [`ModDestination`],
//!   sequence messages carry the Rev2 [`LayerId`], and slew time uses a
//!   Prophet time curve from [`units`];
//! - the wrappers in [`voice`] (filter, amplifier, envelopes, LFO): generic
//!   DSP plus a Rev2 parameter mapping.

mod control;
pub mod effects;
pub mod engine;
pub mod global_param;
mod layer;
mod master_volume;
pub mod midi;
pub mod param_id;
pub mod param_spec;
pub mod patch;
pub mod patch_storage;
mod patterns;
pub mod positions;
#[cfg(feature = "preset")]
pub mod preset;
pub mod program;
pub mod sequencer;
pub mod stress;
pub mod units;
pub mod voice;

pub use control::{ModulationParam, UnknownIndex, changes_program, is_layer_setup};
pub use noctum_core::{
    control::{ControlMessage, LayerIndex, LayerTarget, TransportCommand},
    dsp::effects::ReverbAlgorithm,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
    tempo::LfoSyncDivision,
    voice::VoiceRegion,
};

pub use effects::{
    EffectModulation, EffectParams, EffectType, Effects, EffectsState, EffectsWithMemory,
};
pub use engine::{EngineInitError, LayerPlaybackStatus, MIN_SAMPLE_RATE, Synth, SynthWithMemory};
pub use global_param::{GLOBAL_PARAMS, GlobalParam, MultiMode};
pub use layer::{
    ActiveNotes, Layer, MIDI_CC_FILTER_CUTOFF, MIDI_CC_FILTER_RESONANCE, VoicePool,
    midi_filter_cutoff_hz,
};
pub use master_volume::{MASTER_VOLUME_STEPS, master_volume_from_step, master_volume_step};
pub use param_id::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EnvId, EnvParam, FilterParam, LayerParam,
    LfoParam, LfoSlot, ParamId, VoiceParam,
};
pub use param_spec::{PARAM_COUNT, PARAMS};
pub use patch::{
    AmplifierParams, AuxEnvelopeParams, ChordMemory, DedicatedModSlot, DedicatedModSource,
    FilterParams, GlideMode, LFO_COUNT, LayerPatch, LfoParams, LfoSyncRaw,
    MOD_MATRIX_FREE_SLOT_COUNT, ModDestination, ModMatrix, ModMatrixSlot, ModRoute, ModSource,
    OscillatorPatch, PanModMode, PatchName, UNISON_DETUNE_MAX_CENTS, UnisonMode,
};
pub use patch_storage::{PATCH_RECORD_SIZE, PatchRecord, PatchRecordError};
pub use patterns::{ProgramPatterns, RecordedKey};
pub use positions::PARAM_POSITIONS;
pub use program::{LayerId, LayerMode, MAX_SPLIT_POINT, Patch, Program, StoredProgram};
#[cfg(feature = "serde")]
pub use program::{PATCH_SCHEMA_VERSION, PatchFile};
pub use sequencer::model::{
    GatedDestination, GatedSequence, GatedSequencerMode, GatedStep, GatedTrack, LayerSequence,
    POLY_STEP_COUNT, PolyLaneStep, PolyNote, PolySequence, PolyStep, PolyVelocity,
    ProgramSequences, SequenceUpdate, SequencerType,
};
pub use voice::{
    HesperParam, OscParam, OscSlot, OscillatorPreview, PerformanceModulation, SourceEngineKind,
    SourceParam, VoiceBlock, VoiceDriver, glide_seconds,
};
