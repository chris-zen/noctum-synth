//! Selkie: a synth in which one engine makes an excitation and another
//! resonates it, and both can be swapped. It has [`VOICES`] voices, one on the
//! Daisy, and plays mono or poly, with unison.
//!
//! ```text
//! [ Exciter ] -> [ Resonator ] -> [ Amp ] -> [ Delay ] -> [ Reverb ]
//! ```
//!
//! Each of the two modules has an engine selector,
//! three macros from 0 to 1 and a level; each engine has one or two settings of
//! its own besides ([`ExciterModels`], [`ResonatorModels`]). An LFO, an
//! envelope, velocity, the mod wheel and aftertouch move the macros, the pitch
//! and the level through [`MOD_SLOTS`] routes. An arpeggiator plays the held
//! keys. It runs at one tempo with the LFO and the delay where these are synced:
//! the patch's or MIDI clock's. A pattern sequencer plays notes and moves parameters
//! ([`PATTERN_TARGETS`]); its patterns are not part of a [`Patch`]
//! ([`Synth::set_patterns`]). The delay and a reverb are off until a patch
//! turns them up.
//! [`PARAMS`] lists it all. What a macro does in hertz and seconds is decided
//! here (`macros`); the engines themselves are in
//! [`noctum_core::dsp::exciter`] and [`noctum_core::dsp::resonator`].
//!
//! # Quick start
//!
//! ```
//! use noctum_selkie::{Synth, delay_memory_len};
//!
//! let sample_rate = 48_000.0;
//! let memory = vec![0.0; delay_memory_len(sample_rate)];
//! let mut engine = Synth::new(sample_rate, memory).unwrap();
//! engine.note_on(48, 0.9);
//!
//! let mut stereo = [0.0; 512];
//! engine.process_interleaved(&mut stereo, 2);
//! ```

#![no_std]

// Setups of several timbres come from files, so only hosts with files have them.
#[cfg(any(feature = "serde", feature = "preset"))]
extern crate alloc;

mod effects;
mod engine;
mod factory;
mod global_param;
mod macros;
pub mod midi;
mod models;
#[cfg(any(feature = "serde", feature = "preset"))]
mod multi;
mod param;
mod patch;
mod pattern_target;
#[cfg(feature = "preset")]
pub mod preset;
mod program;
mod record;
mod voice;
mod zone;

pub use engine::{
    CONTROL_PERIOD, EngineInitError, MIN_SAMPLE_RATE, Synth, TIMBRES, VOICES, delay_memory_len,
};
pub use factory::{FACTORY_PATCHES, FactoryPatch, sequence};
pub use global_param::{GLOBAL_PARAMS, GlobalParam};
pub use macros::{
    comb_tuning_semitones, delay_feedback, delay_time_seconds, delay_tone_hz, envelope_seconds,
    fm_fine_semitones, glide_seconds, lfo_rate_hz, pitch_mod_semitones, reverb_decay_seconds,
    reverb_tone_hz, unison_width_cents, wavetable_detune_cents,
};
pub use models::{
    AdditiveModel, CombModel, CombPolarity, ExciterModels, FilterMode, FilterModel, FmModel,
    MalletModel, NoiseModel, PositionModel, ResonatorModels, SawModel, TubeModel, WavetableBank,
    WavetableModel,
};
#[cfg(any(feature = "serde", feature = "preset"))]
pub use multi::{Layer, MAX_TIMBRES, Multi, timbre_count_of};
pub use noctum_core::{
    arp::ArpMode,
    dsp::lfo::LfoWaveform,
    tempo::{ClockDivision, LfoSyncDivision},
};
pub use param::{MOD_ENABLED_PARAMS, MOD_SLOT_PARAMS, PARAMS, ParamId};
pub use patch::{
    ArpPatch, ClockPatch, DelayPatch, DelaySync, ExciterEngine, ExciterPatch, LfoPatch, MOD_SLOTS,
    ModDestination, ModEnvelopePatch, ModSlot, ModSource, Patch, PlayMode, PlayPatch,
    ResonatorEngine, ResonatorPatch, ReverbPatch, lfo_wave_name,
};
#[cfg(feature = "serde")]
pub use patch::{PATCH_SCHEMA_VERSION, PatchFile, TIMBRES_SCHEMA_VERSION};
pub use pattern_target::{PATTERN_TARGETS, pattern_target, pattern_target_index};
pub use program::Program;
pub use record::{
    NamedPatch, PATCH_NAME_CAPACITY, PatchName, RECORD_LEN, RECORD_VERSION, RecordError,
};

/// Just below MIDI note 0 with the pitch wheel all the way down. Every
/// delay-based resonator has memory for this period.
const LOWEST_HZ: f32 = 7.2;
pub use zone::Zone;
