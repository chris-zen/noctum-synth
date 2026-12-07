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
pub(crate) use filter::{FilterBank, FilterBankModulation, FilterBankTerms, FilterSettings};
pub use lfo::{LfoWaveform, MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ};
pub use noise::WhiteNoise;
pub use oscillator::{
    AnalogOscillator, BandlimitingMethod, MeasuredBankId, MeasuredSupportStatus, Waveform,
};
#[cfg(feature = "engine-measured-rev2")]
pub use oscillator::{
    MEASURED_MAX_HARMONIC, MEASURED_MIP_COUNT, MEASURED_MIP_HARMONIC_LIMITS, MEASURED_WAVEFORMS,
    MONOLOGUE_MEASURED_PROFILE, MeasuredBank, MeasuredBankError, MeasuredBankReport,
    MeasuredOscillator, MeasuredProfile, PROPHET5_MEASURED_PROFILE,
};
pub use parameter_smoother::DEFAULT_PARAMETER_SMOOTHING_SECONDS;
