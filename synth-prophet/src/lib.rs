//! The Prophet instruments, built on [`synth_core`].
//!
//! - [`rev2`] is the Prophet Rev2: a complete subtractive voice (two
//!   band-limited oscillators, sub oscillator, noise, a nonlinear ladder
//!   filter, three envelopes and four LFOs) with its patch format, MIDI
//!   mapping, sequencers and engine.
//! - [`prophet_08`] is not an instrument but a program importer: it decodes
//!   Prophet '08 program dumps into Rev2 patches.
//! - [`program`] reads a program dump of either kind.
//!
//! # Quick start
//!
//! ```
//! use synth_core::{DEFAULT_SAMPLE_RATE, VOICE_PACKS};
//! use synth_prophet::rev2::SynthEngine;
//!
//! let mut engine = SynthEngine::<VOICE_PACKS>::new(DEFAULT_SAMPLE_RATE);
//! engine.note_on(60, 1.0);
//!
//! let mut mono = [0.0f32; 256];
//! engine.process(&mut mono);
//! ```

#![no_std]
#![cfg_attr(feature = "engine-measured-rev2", allow(long_running_const_eval))]

#[cfg(not(any(
    feature = "engine-analog-rev2",
    feature = "engine-measured-rev2",
    feature = "engine-analog-fast"
)))]
compile_error!(
    "At least one source engine is required; enable `engine-analog-rev2`, `engine-analog-fast`, `engine-measured-rev2`, or `engine-all`."
);

pub mod program;
pub mod prophet_08;
pub mod rev2;
