//! Stereo reverbs, from cheap and coloured to dense and costly.
//!
//! | Block | Structure | Character |
//! | --- | --- | --- |
//! | [`SchroederReverb`] | parallel combs, series all-passes | sparse, ringing, vintage |
//! | [`FdnReverb`] | 4, 8 or 16 lines through a Hadamard matrix | dense, neutral room |
//! | [`PlateReverb`] | Dattorro's all-pass tank | smooth, bright, instant onset |
//! | [`HallReverb`] | ring of modulated all-pass sections | large, slow build, moving |
//! | [`SpringReverb`] | dispersive all-pass delay loops | chirping spring tank |
//! | [`ConvolutionReverb`] | partitioned convolution | whatever its response is |
//!
//! All sum the input to mono, return only the wet signal and borrow their
//! delay memory on each call. [`SelectableReverb`] holds any one of them
//! behind a [`ReverbAlgorithm`] chosen at run time.

mod convolution;
mod delay_ring;
mod fdn;
mod fft;
mod hall;
mod plate;
mod schroeder;
mod selectable;
mod spring;

pub use convolution::{ConvolutionReverb, ImpulseResponse, NoiseImpulse};
pub use fdn::FdnReverb;
pub use hall::HallReverb;
pub use plate::PlateReverb;
pub use schroeder::{SchroederReverb, SchroederSettings};
pub use selectable::{ReverbAlgorithm, SelectableReverb};
pub use spring::SpringReverb;

use crate::math::F32;

/// Natural logarithm of the 60 dB that a decay time is measured over.
const LN_60_DB: f32 = 6.907_755;
const MIN_DECAY_SECONDS: f32 = 0.05;

/// Settings of a reverb for one frame. [`SchroederReverb`] takes
/// [`SchroederSettings`] instead.
#[derive(Clone, Copy, Debug)]
pub struct ReverbSettings {
    /// Time for the tail to fall by 60 dB at low frequencies.
    pub decay_seconds: f32,
    /// Corner of the low-pass that darkens the tail, in hertz.
    pub damping_hz: f32,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            decay_seconds: 1.5,
            damping_hz: 4_000.0,
        }
    }
}

/// What a reverb's delay layout depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LayoutKey {
    buffer_len: usize,
    sample_rate_bits: u32,
}

impl LayoutKey {
    fn new(buffer_len: usize, sample_rate: f32) -> Self {
        Self {
            buffer_len,
            sample_rate_bits: sample_rate.to_bits(),
        }
    }
}

/// The gain that makes a loop of `delay_samples` fall 60 dB in
/// `decay_seconds`. Always below one, so a tank cannot grow.
fn decay_gain(delay_samples: f32, decay_seconds: f32, sample_rate: f32) -> f32 {
    let decay_samples = decay_seconds.max(MIN_DECAY_SECONDS) * sample_rate;
    F32(-LN_60_DB * delay_samples / decay_samples)
        .exp()
        .as_f32()
        .min(0.998)
}
