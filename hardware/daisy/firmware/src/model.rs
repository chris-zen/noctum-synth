//! Build-selected model defaults for Noctum Micro firmware and benches.
//!
//! Filter / voice / rate choices come from Cargo features (see Makefile).
//! Call sites should read these constants only.

use synth_core::dsp::{FilterOversampling, FilterType};

#[cfg(not(any(
    feature = "filter-cascaded-svf",
    feature = "filter-ota-cascade",
    feature = "filter-ota-lite",
    feature = "filter-transistor-ladder",
    feature = "filter-state-variable",
    feature = "filter-pass-through",
)))]
compile_error!(
    "enable exactly one filter feature: filter-cascaded-svf, filter-ota-cascade, \
     filter-ota-lite, filter-transistor-ladder, filter-state-variable, or \
     filter-pass-through"
);

#[cfg(feature = "filter-cascaded-svf")]
pub const FILTER_TYPE: FilterType = FilterType::CascadedTptSvf;
#[cfg(feature = "filter-ota-cascade")]
pub const FILTER_TYPE: FilterType = FilterType::OtaCascade;
#[cfg(feature = "filter-ota-lite")]
pub const FILTER_TYPE: FilterType = FilterType::OtaLite;
#[cfg(feature = "filter-transistor-ladder")]
pub const FILTER_TYPE: FilterType = FilterType::TransistorLadder;
#[cfg(feature = "filter-state-variable")]
pub const FILTER_TYPE: FilterType = FilterType::StateVariable;
#[cfg(feature = "filter-pass-through")]
pub const FILTER_TYPE: FilterType = FilterType::PassThrough;

pub const FILTER_OVERSAMPLING: FilterOversampling = FilterOversampling::Off;

/// Control-rate divisor: envelopes, LFOs, the modulation matrix and resolved
/// filter/VCA controls update on every `CONTROL_DIVISOR`th internal DSP sample
/// and hold in between. 1 (every sample) does not fit the block budget: on the
/// Daisy, Micro 4 renders the U1-001 factory patch with four notes at 108 % of
/// the budget at 1 and 74 % at 2 (bench/2026-12-09-micro-review).
/// Micro 4: 24 kHz DSP, so a 12 kHz control rate.
#[cfg(feature = "downsampling")]
pub const CONTROL_DIVISOR: u32 = 2;
/// Micro 1: 48 kHz DSP, so a 24 kHz control rate.
#[cfg(not(feature = "downsampling"))]
pub const CONTROL_DIVISOR: u32 = 2;
