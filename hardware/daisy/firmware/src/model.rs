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
