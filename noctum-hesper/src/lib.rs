//! Noctum Hesper, a polysynth based on the Prophet Rev2's architecture, built on [`noctum_core`].
//!
//! - [`instrument`] is Hesper: a complete subtractive voice (two
//!   band-limited oscillators, sub oscillator, noise, a nonlinear ladder
//!   filter, three envelopes and four LFOs) with its patch format, MIDI
//!   mapping, sequencers and engine.
//! - [`prophet_08`] is not an instrument but a program importer: it decodes
//!   Prophet '08 program dumps into Hesper patches.
//! - [`program`] reads a program dump of either kind.
//!
//! # Quick start
//!
//! ```
//! use noctum_core::{DEFAULT_SAMPLE_RATE, VOICE_PACKS};
//! use noctum_hesper::instrument::SynthEngine;
//!
//! let mut engine = SynthEngine::<VOICE_PACKS>::new(DEFAULT_SAMPLE_RATE);
//! engine.note_on(60, 1.0);
//!
//! let mut mono = [0.0f32; 256];
//! engine.process(&mut mono);
//! ```

#![no_std]
#![cfg_attr(feature = "engine-measured", allow(long_running_const_eval))]

#[cfg(not(any(
    feature = "engine-analog",
    feature = "engine-measured",
    feature = "engine-analog-fast"
)))]
compile_error!(
    "At least one source engine is required; enable `engine-analog`, `engine-analog-fast`, `engine-measured`, or `engine-all`."
);

pub mod instrument;
pub mod program;
pub mod prophet_08;
