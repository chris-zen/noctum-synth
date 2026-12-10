//! Generic post-voice effect blocks.
//!
//! Each block processes one stereo frame at a time and takes its settings as
//! plain values on every call: delay lengths in samples or milliseconds, rates
//! in hertz, gains and filter coefficients. How a front panel's knobs map to
//! those values, and which blocks an instrument offers, belong to the
//! instrument.
//!
//! Blocks that need delay memory borrow it on every call, so one memory pool
//! can be shared by whichever block is active. [`DelayLineState`] tracks how
//! much of that memory the current block has written, which makes older
//! samples read as silence without clearing the memory on the audio thread.

mod delay;
mod delay_line;
mod high_pass;
mod phaser;
mod reverb;
mod ring_mod;
mod saturator;
mod swept_delay;

pub use delay::{MonoFeedbackDelay, StereoFeedbackDelay, StereoFeedbackDelaySettings};
pub use delay_line::{
    DelayLine, DelayLineState, DelayTimeCrossfade, MIN_BUFFER_SAMPLES, MIN_DELAY_SAMPLES,
    split_stereo,
};
pub use high_pass::StereoHighPass;
pub use phaser::{StereoPhaser, StereoPhaserSettings};
pub use reverb::{Reverb, ReverbSettings};
pub use ring_mod::RingModulator;
pub use saturator::Saturator;
pub use swept_delay::{SweptDelay, SweptDelaySettings};

use crate::math::{F32, TAU};

/// Blends `dry` toward `wet`: 0 is dry only, 1 is wet only.
#[inline]
pub fn crossfade(dry: f32, wet: f32, amount: f32) -> f32 {
    dry + (wet - dry) * amount.clamp(0.0, 1.0)
}

fn advance_phase(phase: f32, frequency: f32, sample_rate: f32) -> f32 {
    wrap01(phase + frequency.max(0.0) / sample_rate.max(1.0))
}

fn wrap01(value: f32) -> f32 {
    value - F32(value).floor().as_f32()
}

fn sine(phase: f32) -> f32 {
    F32(TAU * phase).sin().as_f32()
}

fn smoothstep(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

fn soft_clip(input: f32, gain: f32) -> f32 {
    F32(input * gain).tanh().as_f32()
}
