//! Generic parts of a virtual-analog synthesizer, with no instrument in them.
//!
//! `noctum-core` is a `#![no_std]` library of the parts any synthesizer could
//! use: [`math`], [`dsp`] (band-limited oscillators, filter models, envelopes,
//! LFOs, effect blocks), the arpeggiator in [`arp`], [`tempo`], the voice-block
//! layout in [`voice`] and the MIDI clock in [`midi::clock`].
//!
//! Instruments live in crates of their own that depend on this one, so this
//! crate cannot name them: Cargo enforces the rule. `noctum-hesper` holds the
//! Prophet Rev2 and the Prophet '08 program importer.
//!
//! Voices are rendered in blocks of [`VOICES_PER_BLOCK`] voices (eight, or four
//! or one on the Micro builds) held in SIMD registers, so each voice block
//! processes several notes in parallel whatever the register width.
//!
//! DSP algorithms are based on *Designing Software Synthesizer Plugins in C++*
//! by Will C. Pirkle, ported to Rust with SIMD voice rendering.
//!
//! # Modules
//!
//! - [`math`]: scalar and SIMD maths, logical vectors over SIMD registers
//! - [`dsp`]: signal processing (oscillators, filter, envelopes, LFOs, effect
//!   blocks)
//! - [`arp`], [`pressed_keys`], [`step_clock`]: arpeggiator, held keys and the
//!   step clock the arpeggiator and instrument sequencers share
//! - [`sequencer`]: patterns of note rows and their playback
//! - [`tempo`]: clock divisions and the default tempo
//! - [`voice`]: voice-block layout, per-lane note state, and how layers share the keys and
//!   voices
//! - [`midi`]: MIDI channels and clock follower
//! - [`control`]: the messages a host sends any instrument
//! - [`param`]: how an instrument numbers and describes its parameters
//! - [`rate_adapter`]: full-rate or reduced-rate (1/2, 2/3, 3/4) rendering
//! - [`control_clock`], [`profiling`]: control-rate clock and render context
//! - [`jobs`]: the slices of independent jobs an engine hands to a runner,
//!   serial here or on threads in a host crate
//! - [`handover`]: large data that a host lends an engine and gets back
//! - [`tuning`], [`fixed_index_list`]: small helpers

#![no_std]
#![cfg_attr(feature = "measured-oscillator", allow(long_running_const_eval))]

#[cfg(feature = "large-patterns")]
extern crate alloc;

const _: () = assert!(
    cfg!(feature = "wide-1") as u8
        + cfg!(feature = "wide-2") as u8
        + cfg!(feature = "wide-3") as u8
        + cfg!(feature = "wide-4") as u8
        + cfg!(feature = "wide-8") as u8
        == 1,
    "exactly one `wide-*` feature must be enabled"
);

#[cfg(all(
    any(feature = "wide-2", feature = "wide-3"),
    not(feature = "fast-math")
))]
compile_error!("`wide-2` and `wide-3` need `fast-math`.");

const _: () = assert!(
    cfg!(feature = "voice-block-1") as u8
        + cfg!(feature = "voice-block-2") as u8
        + cfg!(feature = "voice-block-3") as u8
        + cfg!(feature = "voice-block-4") as u8
        <= 1,
    "at most one voice-block feature may be enabled"
);

pub mod arp;
pub mod control;
pub mod control_clock;
pub mod dsp;
pub mod fixed_index_list;
pub mod handover;
pub mod jobs;
pub mod math;
pub mod midi;
pub mod param;
pub mod pressed_keys;
pub mod profiling;
pub mod rate_adapter;
pub mod sequencer;
pub mod step_clock;
pub mod tempo;
pub mod tuning;
pub mod voice;

pub use arp::{ArpMode, ArpParams, ArpSustainMode};
pub use control::ControlMessage;
pub use control_clock::{ControlClock, MAX_CONTROL_DIVISOR};
#[cfg(feature = "measured-oscillator")]
pub use dsp::{MONOLOGUE_MEASURED_PROFILE, PROPHET5_MEASURED_PROFILE};
pub use dsp::{
    MeasuredBankId, MeasuredSupportStatus, oscillator::analog_oscillator::REV2_SHAPE_MOD_CENTER,
};
pub use pressed_keys::KeyMode;
pub use profiling::{RenderProfiler, RenderStage};
pub use tempo::{ClockDivision, DEFAULT_TEMPO_BPM};
pub use voice::{BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32};

/// Number of voice blocks in the engine.
///
/// A `voice-packs-N` feature sets it. Without one there are enough blocks for
/// 16 voices, in an even number so that two layers can split them.
pub const VOICE_PACKS: usize = if cfg!(feature = "voice-packs-1") {
    1
} else if cfg!(feature = "voice-packs-2") {
    2
} else if cfg!(feature = "voice-packs-3") {
    3
} else if cfg!(feature = "voice-packs-4") {
    4
} else if cfg!(feature = "voice-packs-6") {
    6
} else if cfg!(feature = "voice-packs-8") {
    8
} else {
    16_usize.div_ceil(VOICES_PER_BLOCK).next_multiple_of(2)
};
/// Total polyphony of the build: the voices of all blocks.
pub const VOICE_COUNT: usize = VOICES_PER_BLOCK * VOICE_PACKS;
const _: () = assert!(
    cfg!(feature = "voice-packs-1") as u8
        + cfg!(feature = "voice-packs-2") as u8
        + cfg!(feature = "voice-packs-3") as u8
        + cfg!(feature = "voice-packs-4") as u8
        + cfg!(feature = "voice-packs-6") as u8
        + cfg!(feature = "voice-packs-8") as u8
        <= 1,
    "at most one voice-packs feature may be enabled"
);

/// Default sample rate used when constructing DSP objects (44.1 kHz).
pub const DEFAULT_SAMPLE_RATE: f32 = 44100.0;
