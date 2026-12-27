//! Sources that set a [resonator](crate::dsp::resonator) in motion.
//!
//! A source renders a steady signal, and an [`ExciterEnvelope`] shapes it into
//! an [`Excitation`]: from a short burst (a pluck, a strike) to a held sound (a
//! bow, a breath). A [`MalletExciter`] shapes its blows itself. Settings are in
//! hertz and seconds and sound alike at every sample rate.

mod additive;
mod envelope;
mod fm;
mod mallet;
mod noise;
mod saw;
mod scrape;
mod tone;
mod wavetable;

pub use additive::{AdditiveExciter, AdditiveExciterSettings};
pub use envelope::{ExciterEnvelope, ExciterEnvelopeSettings};
pub use fm::{FmExciter, FmExciterSettings};
pub use mallet::{MalletExciter, MalletExciterSettings};
pub use noise::{NoiseExciter, NoiseExciterSettings};
pub use saw::{SawExciter, SawExciterSettings};
pub use scrape::ScrapedSignal;
pub use tone::ToneSettings;
pub use wavetable::{WavetableExciter, WavetableExciterSettings};

use core::ops::Add;

/// The sample rate at which the exciters and resonators have unit gain. Noise
/// spreads its power up to half the sample rate and a resonator adds up more
/// samples of a burst at a higher one, so their gains depend on the rate.
pub(super) const REFERENCE_SAMPLE_RATE: f32 = 48_000.0;

/// What a resonator is fed for one sample.
///
/// The parts are apart because each builds up differently in a resonator that
/// rings for a long time, so the resonator weighs them. Excitations of several
/// sources add up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Excitation {
    /// A periodic signal at the pitch of the note.
    pub tonal: Drive,
    pub noise: Drive,
}

impl Excitation {
    /// `signal`, periodic at the pitch of the note, shaped by `envelope`.
    #[inline]
    pub fn tonal(signal: f32, envelope: Drive) -> Self {
        Self {
            tonal: envelope.scaled(signal),
            noise: Drive::default(),
        }
    }

    /// `signal`, without a pitch, shaped by `envelope`.
    #[inline]
    pub fn noise(signal: f32, envelope: Drive) -> Self {
        Self {
            tonal: Drive::default(),
            noise: envelope.scaled(signal),
        }
    }

    #[inline]
    pub fn scaled(self, gain: f32) -> Self {
        Self {
            tonal: self.tonal.scaled(gain),
            noise: self.noise.scaled(gain),
        }
    }

    /// All parts together: the exciter without a resonator.
    #[inline]
    pub fn sum(self) -> f32 {
        self.tonal.burst + self.tonal.held + self.noise.burst + self.noise.held
    }
}

impl Add for Excitation {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        Self {
            tonal: self.tonal + other.tonal,
            noise: self.noise + other.noise,
        }
    }
}

/// A signal, or the gains for one, split by how long it lasts.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drive {
    /// Over soon: the resonator rings on alone.
    pub burst: f32,
    /// Goes on while the key is held, so it builds up in a resonator.
    pub held: f32,
}

impl Drive {
    #[inline]
    pub fn scaled(self, gain: f32) -> Self {
        Self {
            burst: self.burst * gain,
            held: self.held * gain,
        }
    }
}

impl Add for Drive {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        Self {
            burst: self.burst + other.burst,
            held: self.held + other.held,
        }
    }
}
