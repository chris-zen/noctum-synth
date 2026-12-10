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
/// and hold in between. Chosen as the smallest divisor that leaves at least
/// 25 % of the block budget on the worst factory program (profiling build,
/// bench/2026-12-09-micro-review): Micro 4 peaks at 105 % at 2, 83 % at 4 and
/// 72 % at 8; Micro 1 at 81 % at 2.
/// Micro 4: 24 kHz DSP, so a 3 kHz control rate.
#[cfg(feature = "downsampling")]
pub const CONTROL_DIVISOR: u32 = 8;
/// Micro 4 at 32 kHz DSP (3:2 to 48 kHz), fast oscillator: 1 kHz control.
/// The smallest divisor under 75 % on the worst factory program: 79 % at 16,
/// 75.6 % at 24, 74 % at 32 (bench/2026-12-09-micro-4-32k/RESULTS.md).
#[cfg(feature = "downsampling-3-2")]
pub const CONTROL_DIVISOR: u32 = 32;
/// Micro 4 at 36 kHz DSP (4:3 to 48 kHz): no divisor fits the budget (80 % at
/// 32 and 64 on the fast oscillator); kept for comparison only.
#[cfg(feature = "downsampling-4-3")]
pub const CONTROL_DIVISOR: u32 = 32;
/// Micro 1: 48 kHz DSP, so a 24 kHz control rate.
#[cfg(not(any(
    feature = "downsampling",
    feature = "downsampling-3-2",
    feature = "downsampling-4-3"
)))]
pub const CONTROL_DIVISOR: u32 = 2;
