//! Chimera: a mono synth in which one engine makes an excitation and another
//! resonates it, and both can be swapped.
//!
//! ```text
//! [ Exciter ] -> [ Body ] -> [ Amp ]
//! ```
//!
//! "Chimera" is a working name. Each of the two modules has an engine selector,
//! three macros from 0 to 1 and a level; [`PARAMS`] lists them. What a macro
//! does in hertz and seconds is decided here (`macros`); the engines themselves
//! are in [`synth_core::dsp::exciter`] and [`synth_core::dsp::resonator`].
//!
//! # Quick start
//!
//! ```
//! use synth_chimera::{SynthEngine, delay_memory_len};
//!
//! let sample_rate = 48_000.0;
//! let memory = vec![0.0; delay_memory_len(sample_rate)];
//! let mut engine = SynthEngine::new(sample_rate, memory).unwrap();
//! engine.note_on(48, 0.9);
//!
//! let mut stereo = [0.0; 512];
//! engine.process_interleaved(&mut stereo, 2);
//! ```

#![no_std]

mod engine;
mod global_param;
mod macros;
mod param;
mod patch;
mod voice;

pub use engine::{CONTROL_PERIOD, EngineInitError, MIN_SAMPLE_RATE, SynthEngine, delay_memory_len};
pub use global_param::{GLOBAL_PARAMS, GlobalParam};
pub use param::{PARAMS, ParamId};
pub use patch::{BodyEngine, BodyPatch, ExciterEngine, ExciterPatch, Patch, PlayPatch};
#[cfg(feature = "serde")]
pub use patch::{PATCH_SCHEMA_VERSION, PatchFile};
