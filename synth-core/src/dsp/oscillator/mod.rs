//! Reusable analog, BLEP, and measured wavetable oscillator DSP.

pub mod analog_oscillator;
pub mod analog_sub_oscillator;
pub mod blep;
#[cfg(feature = "osc-wavetable")]
pub mod wavetable;
#[cfg(feature = "osc-wavetable")]
pub(crate) mod wavetable_bank;

pub use analog_oscillator::{AnalogOscillator, Waveform};
pub use blep::BandlimitingMethod;
#[cfg(feature = "osc-wavetable")]
pub use wavetable_bank::{
    WAVETABLE_MAX_HARMONIC, WAVETABLE_MIP_COUNT, WAVETABLE_MIP_HARMONIC_LIMITS,
    WAVETABLE_WAVEFORMS, WavetableBank, WavetableBankError, WavetableBankReport, WavetableProfile,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WavetableSupportStatus {
    Measured,
    TransitionToFallback,
    AboveCapturedRange,
    UnsupportedPlaybackRate,
    InvalidFrequency,
    FundamentalAboveNyquistGuard,
}

impl WavetableSupportStatus {
    pub const fn uses_measured(self) -> bool {
        matches!(self, Self::Measured | Self::TransitionToFallback)
    }

    pub const fn is_warning(self) -> bool {
        !matches!(self, Self::Measured)
    }
}
