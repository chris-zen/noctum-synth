//! Reusable oscillator DSP: the analog (BLEP) oscillator.

pub mod analog_oscillator;
pub mod analog_sub_oscillator;
pub mod blep;
#[cfg(feature = "fast-analog-oscillator")]
pub mod fast_analog_oscillator;

pub use analog_oscillator::{AnalogOscillator, Waveform};
pub use blep::{BandlimitingMethod, DEFAULT_BANDLIMITING_METHOD};
#[cfg(feature = "fast-analog-oscillator")]
pub use fast_analog_oscillator::{FastAnalogOscillator, FastSubOscillator};
