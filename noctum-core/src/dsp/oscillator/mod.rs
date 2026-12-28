//! Reusable oscillator DSP: the analog (BLEP) oscillator and the measured oscillator.

pub mod analog_oscillator;
pub mod analog_sub_oscillator;
pub mod blep;
#[cfg(feature = "fast-analog-oscillator")]
pub mod fast_analog_oscillator;
pub mod measured;

pub use analog_oscillator::{AnalogOscillator, Waveform};
pub use blep::{BandlimitingMethod, DEFAULT_BANDLIMITING_METHOD};
#[cfg(feature = "fast-analog-oscillator")]
pub use fast_analog_oscillator::{FastAnalogOscillator, FastSubOscillator};
#[cfg(feature = "measured-oscillator")]
pub use measured::{
    MEASURED_MAX_HARMONIC, MEASURED_MIP_COUNT, MEASURED_MIP_HARMONIC_LIMITS, MEASURED_WAVEFORMS,
    MONOLOGUE_MEASURED_PROFILE, MeasuredBank, MeasuredBankError, MeasuredBankReport,
    MeasuredOscillator, MeasuredProfile, PROPHET5_MEASURED_PROFILE,
};
pub use measured::{MeasuredBankId, MeasuredSupportStatus};
