//! Talos: a drum synth of [`VOICES`] equal voices, each of which plays any of the
//! drums in [`Model::ALL`].
//!
//! ```text
//! hit -> [ Voice: model -> drive -> level, pan ] x 8 -> [ Drive ] -> + -> [ Level, limiter ]
//!                                   | sends -> [ Delay ], [ Reverb ] ^
//! ```
//!
//! A drum has six [`Knobs`] from 0 to 1. Four mean the same on every model and two
//! belong to the model ([`Model::own_knobs`]). What they do in hertz and seconds is
//! decided here (`laws`); the drums themselves are in [`noctum_core::dsp::drum`].
//!
//! A hit takes the settings that its voice has at that moment, and what rings goes on
//! as it was. Voices of one choke group cut each other off.
//!
//! A sequencer plays patterns on the voices ([`Program`]): a row of notes for each voice
//! ([`drum_pattern`]), and rows that move a parameter from step to step. Keys only play
//! drums, so [`free_from_keys`] is what a pattern says about them. [`midi`] says what MIDI
//! messages do.
//!
//! # Quick start
//!
//! ```
//! use noctum_talos::{Kit, Synth, effects_memory_len};
//!
//! let memory = vec![0.0; effects_memory_len(48_000.0)];
//! let mut engine = Synth::new(48_000.0, memory).unwrap();
//! engine.set_kit(&Kit::default());
//! engine.hit(0, 1.0, 0.0);
//!
//! let mut stereo = [0.0; 512];
//! engine.process_interleaved(&mut stereo, 2);
//! ```

#![no_std]

#[cfg(feature = "preset")]
extern crate alloc;

mod effects;
mod engine;
mod factory;
mod global_param;
mod kit;
mod laws;
pub mod midi;
mod model;
mod param;
#[cfg(feature = "preset")]
pub mod preset;
mod program;
mod sound;
mod voice;

pub use engine::{EngineInitError, MIN_SAMPLE_RATE, Synth, effects_memory_len};
pub use factory::{FACTORY_KITS, FactoryKit};
pub use global_param::{GLOBAL_PARAMS, GlobalParam};
pub use kit::{
    CHOKE_GROUPS, DelaySettings, FIRST_VOICE_NOTE, Kit, ReverbSettings, VOICES, VoiceSettings,
};
pub use laws::{
    delay_time_seconds, delay_tone_hz, glide_seconds, reverb_decay_seconds, reverb_tone_hz,
};
pub use model::{Knobs, Model, Style};
pub use param::{KitParam, PARAMS, ParamId, VoiceParam, pattern_target, pattern_target_index};
pub use program::{FIRST_ROW_NOTE, Program, drum_pattern, drum_row, free_from_keys, voice_of_row};
#[cfg(feature = "serde")]
pub use program::{PROGRAM_SCHEMA_VERSION, ProgramFile};
pub use sound::{FACTORY_SOUNDS, FactorySound};
