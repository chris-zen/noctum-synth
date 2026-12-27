//! Chimera: a mono synth in which one engine makes an excitation and another
//! resonates it, and both can be swapped.
//!
//! ```text
//! [ Exciter ] -> [ Body ] -> [ Amp ] -> [ Delay ] -> [ Reverb ]
//! ```
//!
//! "Chimera" is a working name. Each of the two modules has an engine selector,
//! three macros from 0 to 1 and a level. An LFO, an envelope, velocity, the mod
//! wheel and aftertouch move the macros, the pitch and the level through
//! [`MOD_SLOTS`] routes. An arpeggiator plays the held keys, at its own tempo or
//! MIDI clock's, and a delay and a reverb are off until a patch turns them up.
//! [`PARAMS`] lists it all. What a macro does in hertz and
//! seconds is decided here (`macros`); the engines themselves are in
//! [`synth_core::dsp::exciter`] and [`synth_core::dsp::resonator`].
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

mod effects;
mod engine;
mod factory;
mod global_param;
mod macros;
pub mod midi;
mod param;
mod patch;
mod record;
mod voice;

pub use engine::{CONTROL_PERIOD, EngineInitError, MIN_SAMPLE_RATE, SynthEngine, delay_memory_len};
pub use factory::{FACTORY_PATCHES, FactoryPatch};
pub use global_param::{GLOBAL_PARAMS, GlobalParam};
pub use macros::{
    delay_feedback, delay_time_seconds, delay_tone_hz, envelope_seconds, lfo_rate_hz,
    pitch_mod_semitones, reverb_decay_seconds, reverb_tone_hz,
};
pub use param::{MOD_SLOT_PARAMS, PARAMS, ParamId};
pub use patch::{
    ArpPatch, BodyEngine, BodyPatch, ClockPatch, DelayPatch, DelaySync, ExciterEngine,
    ExciterPatch, LfoPatch, MOD_SLOTS, ModDestination, ModEnvelopePatch, ModSlot, ModSource, Patch,
    PlayPatch, ReverbPatch, lfo_wave_name,
};
#[cfg(feature = "serde")]
pub use patch::{PATCH_SCHEMA_VERSION, PatchFile};
pub use record::{
    NamedPatch, PATCH_NAME_CAPACITY, PatchName, RECORD_LEN, RECORD_VERSION, RecordError,
};
pub use synth_core::{arp::ArpMode, dsp::lfo::LfoWaveform, tempo::ClockDivision};
