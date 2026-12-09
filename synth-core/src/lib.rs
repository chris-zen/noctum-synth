//! Generic parts of a virtual-analog synthesizer, with no instrument in them.
//!
//! `synth-core` is a `#![no_std]` library of the parts any synthesizer could
//! use: [`math`], [`dsp`] (band-limited oscillators, filter models, envelopes,
//! LFOs), [`effects`], the arpeggiator in [`arp`], [`tempo`], the voice-block
//! layout in [`voice`] and the MIDI clock in [`midi::clock`].
//!
//! Instruments live in crates of their own that depend on this one, so this
//! crate cannot name them: Cargo enforces the rule. `synth-prophet` holds the
//! Prophet Rev2 and the Prophet '08 program importer.
//!
//! Sixteen voices are rendered in blocks of [`VOICES_PER_BLOCK`] voices (eight,
//! or four or one on the Micro builds) held in SIMD registers, so each voice
//! block processes several notes in parallel whatever the register width.
//!
//! DSP algorithms are based on *Designing Software Synthesizer Plugins in C++*
//! by Will C. Pirkle, adapted to the Prophet Rev2 architecture and ported to
//! Rust with SIMD voice rendering.
//!
//! # Modules
//!
//! - [`math`]: scalar and SIMD maths, logical vectors over SIMD registers
//! - [`dsp`]: signal processing (oscillators, filter, envelopes, LFOs)
//! - [`effects`]: post-voice effects (one at a time) and their settings
//! - [`arp`], [`pressed_keys`], [`step_clock`]: arpeggiator, held keys and the
//!   step clock the arpeggiator and instrument sequencers share
//! - [`tempo`]: clock divisions and the default tempo
//! - [`voice`]: voice-block layout and per-lane note state
//! - [`midi`]: MIDI clock follower
//! - [`rate_adapter`]: full-rate or reduced-rate (1/2, 2/3, 3/4) rendering
//! - [`control_clock`], [`profiling`]: control-rate clock and render context
//! - [`tuning`], [`fixed_index_list`]: small helpers

#![no_std]
#![cfg_attr(feature = "measured-oscillator", allow(long_running_const_eval))]

#[cfg(not(any(
    all(feature = "wide-8", not(feature = "wide-4"), not(feature = "wide-1")),
    all(feature = "wide-4", not(feature = "wide-8"), not(feature = "wide-1")),
    all(feature = "wide-1", not(feature = "wide-8"), not(feature = "wide-4")),
)))]
compile_error!("Exactly one of the `wide-8`, `wide-4`, or `wide-1` features must be enabled.");

#[cfg(all(feature = "voice-block-1", feature = "voice-block-4"))]
compile_error!("At most one of the `voice-block-1` and `voice-block-4` features may be enabled.");

pub mod arp;
pub mod control_clock;
pub mod dsp;
pub mod effects;
pub mod fixed_index_list;
pub mod math;
pub mod midi;
pub mod pressed_keys;
pub mod profiling;
pub mod rate_adapter;
pub mod step_clock;
pub mod tempo;
pub mod tuning;
pub mod voice;

pub use arp::{ArpMode, ArpParams, ArpSustainMode};
pub use control_clock::{ControlClock, MAX_CONTROL_DIVISOR};
#[cfg(feature = "measured-oscillator")]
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
