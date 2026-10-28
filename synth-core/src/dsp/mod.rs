//! Generic, reusable signal-processing building blocks.
//!
//! Nothing in this module imports patch parameters, modulation destinations, or
//! voice allocation — those live in [`crate::voice`] / [`crate::patch`].

pub mod dc_blocker;
pub mod envelope;
pub mod filter;
pub mod lfo;
pub(crate) mod lookahead_limiter;
pub mod noise;
pub mod oscillator;
pub mod parameter_smoother;
pub(crate) mod rng;
#[cfg(any(test, feature = "downsampling"))]
pub(crate) mod upsampler;

pub use filter::{Filter, FilterOversampling, FilterType};
pub(crate) use filter::{FilterBank, FilterBankDrive, FilterBankModulation, FilterSettings};
pub use lfo::{LfoWaveform, MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ};
pub use noise::WhiteNoise;
pub use oscillator::{AnalogOscillator, BandlimitingMethod, Waveform, WavetableSupportStatus};
#[cfg(feature = "osc-wavetable")]
pub use oscillator::{
    WAVETABLE_MAX_HARMONIC, WAVETABLE_MIP_COUNT, WAVETABLE_MIP_HARMONIC_LIMITS,
    WAVETABLE_WAVEFORMS, WavetableBank, WavetableBankError, WavetableBankReport, WavetableProfile,
};
pub use parameter_smoother::DEFAULT_PARAMETER_SMOOTHING_SECONDS;
