//! The measured oscillator: single-cycle waveforms captured from real
//! synthesizers, played back with the same waveforms and shape control as the
//! analog oscillator.
//!
//! - [`oscillator`]: the oscillator itself, vectorised over the lanes of a block.
//! - `bank`: one captured instrument as mip-mapped tables, with its validation.
//! - `profiles`: the banks compiled into the build and their generated metadata.
//!
//! The bank identifier and the support status are available in every build, so
//! control code does not depend on the engine being compiled in.

#[cfg(feature = "engine-measured-rev2")]
pub(crate) mod bank;
#[cfg(feature = "engine-measured-rev2")]
pub mod oscillator;
#[cfg(feature = "engine-measured-rev2")]
mod profiles;

#[cfg(feature = "engine-measured-rev2")]
pub use bank::{
    MEASURED_MAX_HARMONIC, MEASURED_MIP_COUNT, MEASURED_MIP_HARMONIC_LIMITS, MEASURED_WAVEFORMS,
    MeasuredBank, MeasuredBankError, MeasuredBankReport, MeasuredProfile,
};
#[cfg(feature = "engine-measured-rev2")]
pub use oscillator::MeasuredOscillator;
#[cfg(feature = "engine-measured-rev2")]
pub use profiles::{MONOLOGUE_MEASURED_PROFILE, PROPHET5_MEASURED_PROFILE};

/// A captured instrument whose waveforms the measured oscillator can play.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeasuredBankId {
    Monologue,
    Prophet5,
}

impl MeasuredBankId {
    pub const ALL: &'static [(&'static str, Self)] =
        &[("monologue", Self::Monologue), ("prophet5", Self::Prophet5)];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Monologue => "monologue",
            Self::Prophet5 => "prophet5",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find_map(|&(candidate_id, bank)| (candidate_id == id).then_some(bank))
    }

    #[cfg(feature = "engine-measured-rev2")]
    pub fn compiled_bank(self) -> MeasuredBank {
        profiles::bank(self)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Monologue => "Monologue",
            Self::Prophet5 => "Prophet-5 V",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeasuredSupportStatus {
    Measured,
    TransitionToFallback,
    AboveCapturedRange,
    UnsupportedPlaybackRate,
    InvalidFrequency,
    FundamentalAboveNyquistGuard,
}

impl MeasuredSupportStatus {
    pub const fn uses_measured(self) -> bool {
        matches!(self, Self::Measured | Self::TransitionToFallback)
    }

    pub const fn is_warning(self) -> bool {
        !matches!(self, Self::Measured)
    }
}
