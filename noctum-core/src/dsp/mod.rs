//! Generic, reusable signal-processing building blocks.
//!
//! Nothing in this module imports patch parameters, modulation destinations, or
//! voice allocation — those live in the instrument modules.

pub mod dc_blocker;
pub mod effects;
pub mod envelope;
pub mod exciter;
pub mod filter;
pub mod lfo;
pub mod linear_ramp;
pub mod lookahead_limiter;
pub mod master_output;
pub mod noise;
pub mod oscillator;
pub mod parameter_smoother;
#[cfg(any(test, feature = "downsampling-3-2", feature = "downsampling-4-3"))]
pub(crate) mod rational_upsampler;
pub mod resonator;
pub(crate) mod rng;
pub mod soft_limit;
#[cfg(any(test, feature = "downsampling"))]
pub(crate) mod upsampler;

pub use filter::{Filter, FilterOversampling, FilterType};
pub use filter::{FilterBank, FilterBankModulation, FilterBankTerms, FilterSettings};
pub use lfo::{LfoWaveform, MAX_LFO_RATE_HZ, MIN_LFO_RATE_HZ};
pub use linear_ramp::LinearRamp;
pub use noise::WhiteNoise;
pub use oscillator::{
    AnalogOscillator, BandlimitingMethod, DEFAULT_BANDLIMITING_METHOD, MeasuredBankId,
    MeasuredSupportStatus, Waveform,
};
#[cfg(feature = "measured-oscillator")]
pub use oscillator::{
    MEASURED_MAX_HARMONIC, MEASURED_MIP_COUNT, MEASURED_MIP_HARMONIC_LIMITS, MEASURED_WAVEFORMS,
    MONOLOGUE_MEASURED_PROFILE, MeasuredBank, MeasuredBankError, MeasuredBankReport,
    MeasuredOscillator, MeasuredProfile, PROPHET5_MEASURED_PROFILE,
};
pub use parameter_smoother::DEFAULT_PARAMETER_SMOOTHING_SECONDS;
pub use soft_limit::{SOFT_LIMIT_CEILING, soft_limit};
