//! Build-selected model defaults for Noctum Micro firmware and benches.
//!
//! Filter / voice / rate choices come from Cargo features (see Makefile).
//! Call sites should read these constants only.

use synth_core::dsp::{FilterOversampling, FilterType};
use synth_prophet::rev2::ReverbAlgorithm;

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

/// Voice blocks in the engine (`SynthEngineWithMemory`'s `PACKS`) and the
/// polyphony, both set by the `voice-block-*` and `voice-packs-*` features.
pub use synth_core::{VOICE_COUNT, VOICE_PACKS};

/// The instrument this build is, named after its voice count.
pub const NAME: &str = match VOICE_COUNT {
    1 => "Micro 1",
    3 => "Micro 3",
    4 => "Micro 4",
    6 => "Micro 6",
    _ => "Micro",
};

/// Whether a live topology change takes two silent blocks. With six packs the
/// pool reset and the program no longer fit one block together
/// (plans/micro-6/RESULTS.md).
pub const STAGED_TOPOLOGY_COMMIT: bool = VOICE_COUNT == 6;

/// Layer engines. Two (`layers-2`) play Stack and Split programs with half the
/// blocks and an effect each, so it needs an even number of blocks.
pub const LAYERS: usize = if cfg!(feature = "layers-2") { 2 } else { 1 };
const _: () = assert!(
    LAYERS == 1 || VOICE_PACKS.is_multiple_of(2),
    "`layers-2` needs an even number of voice blocks"
);

pub const FILTER_OVERSAMPLING: FilterOversampling = FilterOversampling::Off;

const _: () = assert!(
    cfg!(feature = "reverb-fdn4") as u8
        + cfg!(feature = "reverb-fdn8") as u8
        + cfg!(feature = "reverb-fdn16") as u8
        + cfg!(feature = "reverb-plate") as u8
        + cfg!(feature = "reverb-hall") as u8
        + cfg!(feature = "reverb-spring") as u8
        + cfg!(feature = "reverb-convolution") as u8
        <= 1,
    "enable at most one reverb feature: reverb-fdn4, reverb-fdn8, reverb-fdn16, reverb-plate, \
     reverb-hall, reverb-spring or reverb-convolution"
);

/// The reverb a program's Reverb effect runs.
pub const REVERB: ReverbAlgorithm = if cfg!(feature = "reverb-fdn4") {
    ReverbAlgorithm::Fdn4
} else if cfg!(feature = "reverb-fdn8") {
    ReverbAlgorithm::Fdn8
} else if cfg!(feature = "reverb-fdn16") {
    ReverbAlgorithm::Fdn16
} else if cfg!(feature = "reverb-plate") {
    ReverbAlgorithm::Plate
} else if cfg!(feature = "reverb-hall") {
    ReverbAlgorithm::Hall
} else if cfg!(feature = "reverb-spring") {
    ReverbAlgorithm::Spring
} else if cfg!(feature = "reverb-convolution") {
    ReverbAlgorithm::Convolution
} else {
    ReverbAlgorithm::Schroeder
};

/// Control-rate divisor: envelopes, LFOs, the modulation matrix and resolved
/// filter/VCA controls update on every `CONTROL_DIVISOR`th internal DSP sample
/// and hold in between. Chosen as the smallest divisor that leaves at least
/// 25 % of the block budget on the worst factory program (profiling build,
/// bench/2026-12-09-micro-review): Micro 4 peaks at 105 % at 2, 83 % at 4 and
/// 72 % at 8; Micro 1 at 81 % at 2.
/// Micro 4: 24 kHz DSP, so a 3 kHz control rate. Micro 6 study: six voices at
/// 24 kHz DSP on the fast oscillator, a 1.5 kHz control rate
/// (plans/micro-6/RESULTS.md).
#[cfg(feature = "downsampling")]
pub const CONTROL_DIVISOR: u32 = if VOICE_COUNT == 6 { 16 } else { 8 };
/// At 32 kHz DSP (3:2 to 48 kHz) on the fast oscillator, the smallest divisor
/// under 75 % on the worst factory program. Micro 3: a 2.67 kHz control rate
/// (95 % at 4, 79 % at 8, 77 % at 10, 71 % at 12 and 16,
/// plans/micro-3/RESULTS.md). Micro 4: 1 kHz (79 % at 16, 75.6 % at 24, 74 % at
/// 32, bench/2026-12-09-micro-4-32k/RESULTS.md).
#[cfg(feature = "downsampling-3-2")]
pub const CONTROL_DIVISOR: u32 = if VOICE_COUNT == 3 { 12 } else { 32 };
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

/// Notes the benches hold: six on Micro 6, four on the others.
pub const BENCH_NOTES: [u8; if VOICE_COUNT == 6 { 6 } else { 4 }] = {
    let chord = [60, 64, 67, 72, 76, 79];
    let mut notes = [0; if VOICE_COUNT == 6 { 6 } else { 4 }];
    let mut index = 0;
    while index < notes.len() {
        notes[index] = chord[index];
        index += 1;
    }
    notes
};
