//! Virtual-analog synthesis for Rust: shared parts and the instruments built
//! from them.
//!
//! `synth-core` is a `#![no_std]` library with two halves:
//!
//! - **Generic parts** any synthesizer could use: [`math`], [`dsp`]
//!   (band-limited oscillators, filter models, envelopes, LFOs), [`effects`],
//!   the arpeggiator, [`tempo`], the voice-block layout in [`voice`] and the
//!   MIDI clock in [`midi::clock`].
//! - **Instruments**, one module each. [`prophet_rev2`] is the only instrument
//!   implemented: a complete subtractive voice (two band-limited oscillators,
//!   sub oscillator, noise, a nonlinear ladder filter, three envelopes and
//!   four LFOs) with its patch format, MIDI mapping, sequencers and engine.
//!   [`prophet_08`] is not an instrument but a program importer: it decodes
//!   Prophet '08 program dumps into Rev2 patches.
//!
//! Two rules keep the halves apart:
//!
//! - **Naming.** An instrument module is named after the name on the front
//!   panel, in snake case, without the maker: `prophet_rev2`, `prophet_08`.
//! - **Dependencies.** Generic code never names an instrument. An instrument
//!   may use generic code and, when its module documentation says so, another
//!   instrument. [`midi::program`] is the one place above the instruments
//!   that names several of them.
//!
//! The split is the result of moving files, not of a redesign, so some parts
//! that are generic in spirit still live in [`prophet_rev2`]: the voice pool
//! and note allocation, the sequencers, and the voice wrappers around the
//! filter, amplifier, envelopes and LFOs. There is no instrument trait and no
//! cargo feature that selects an instrument.
//!
//! Sixteen voices are rendered in blocks of [`VOICES_PER_BLOCK`] voices (eight,
//! or four or one on the Micro builds) held in SIMD registers, so each
//! [`VoiceBlock`](prophet_rev2::VoiceBlock) processes several notes in parallel
//! whatever the register width.
//!
//! DSP algorithms are based on *Designing Software Synthesizer Plugins in C++*
//! by Will C. Pirkle, adapted to the Prophet Rev2 architecture and ported to
//! Rust with SIMD voice rendering.
//!
//! # Architecture of the Rev2 engine
//!
//! ```text
//! ControlMessage ──► SynthEngine ──► LayerEngine(s) ──► VoicePool ──► stereo sum
//!                         │                │                 │
//!                         │                │                 └── [VoiceBlock; VOICE_PACKS]
//!                         │                └── allocation / patch / effects state
//!                         └── layer targeting / note routing / topology
//! ```
//!
//! Host applications send [`ControlMessage`](prophet_rev2::ControlMessage)
//! values (note events, MIDI controllers, and [`ParamId`](prophet_rev2::ParamId)
//! parameter updates). [`SynthEngine`](prophet_rev2::SynthEngine) drains those
//! messages and fills an output buffer each audio callback.
//!
//! # Quick start
//!
//! ```
//! use synth_core::{VOICE_PACKS, prophet_rev2::SynthEngine};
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
//! Generic:
//!
//! - [`math`] — scalar and SIMD maths, logical vectors over SIMD registers
//! - [`dsp`] — signal processing (oscillators, filter, envelopes, LFOs)
//! - [`effects`] — post-voice effects (one at a time) and their settings
//! - [`tempo`] — clock divisions and the default tempo
//! - [`voice`] — voice-block layout and per-lane note state
//! - [`midi`] — MIDI clock, and import of instrument program dumps
//! - [`control_clock`], [`profiling`] — control-rate clock and render context
//! - [`tuning`], [`fixed_index_list`] — small helpers
//!
//! Instruments:
//!
//! - [`prophet_rev2`] — the Prophet Rev2: parameters, patch, MIDI mapping,
//!   sequencers, voice chain, layers and the top-level engine
//! - [`prophet_08`] — Prophet '08 program import into a Rev2 patch; depends on
//!   [`prophet_rev2`]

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
pub mod fixed_index_list;
pub mod math;
pub mod midi;
pub(crate) mod pressed_keys;
pub mod profiling;
pub mod prophet_08;
pub mod prophet_rev2;
mod rate_adapter;
pub(crate) mod step_clock;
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
pub use pressed_keys::KeyMode;
pub use profiling::{RenderProfiler, RenderStage};
pub use tempo::{ClockDivision, DEFAULT_TEMPO_BPM};
pub use voice::{BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32};

/// Total polyphonic voice count.
pub const VOICE_COUNT: usize = 16;
/// Number of voice blocks (`VOICE_COUNT / VOICES_PER_BLOCK`).
pub const VOICE_PACKS: usize = VOICE_COUNT / VOICES_PER_BLOCK;
const _: () = assert!(VOICE_COUNT.is_multiple_of(VOICES_PER_BLOCK));

/// Default sample rate used when constructing DSP objects (44.1 kHz).
pub const DEFAULT_SAMPLE_RATE: f32 = 44100.0;
