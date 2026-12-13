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

#[cfg(any(
    all(feature = "voice-packs-2", feature = "voice-packs-3"),
    all(feature = "voice-packs-2", feature = "voice-packs-6"),
    all(feature = "voice-packs-3", feature = "voice-packs-6")
))]
compile_error!(
    "enable at most one voice-packs feature: voice-packs-2, voice-packs-3 or voice-packs-6"
);

/// Voice blocks in the engine (`SynthEngineWithMemory`'s `PACKS`). With
/// `voice-block-1` each block is one voice, so this is the polyphony.
/// `voice-packs-6` is the Micro 6 study (plans/micro-6/RESULTS.md).
#[cfg(feature = "voice-packs-6")]
pub const VOICE_PACKS: usize = 6;
#[cfg(feature = "voice-packs-3")]
pub const VOICE_PACKS: usize = 3;
#[cfg(feature = "voice-packs-2")]
pub const VOICE_PACKS: usize = 2;
#[cfg(not(any(
    feature = "voice-packs-2",
    feature = "voice-packs-3",
    feature = "voice-packs-6"
)))]
pub const VOICE_PACKS: usize = 1;

/// The instrument this build is, named after its voice count.
pub const NAME: &str = match synth_core::VOICES_PER_BLOCK * VOICE_PACKS {
    1 => "Noctum Micro 1",
    3 => "Noctum Micro 3",
    4 => "Noctum Micro 4",
    6 => "Noctum Micro 6",
    _ => "Noctum Micro",
};

/// Whether a live topology change takes two silent blocks. With six packs the
/// pool reset and the program no longer fit one block together
/// (plans/micro-6/RESULTS.md).
pub const STAGED_TOPOLOGY_COMMIT: bool = cfg!(feature = "voice-packs-6");

#[cfg(all(
    feature = "layers-2",
    not(any(feature = "voice-packs-6", feature = "voice-packs-2"))
))]
compile_error!("`layers-2` needs an even number of voice packs");

/// Layer engines. Two (`layers-2`) play Stack and Split programs with half the
/// packs and an effect each, so it needs an even number of packs (Micro 6).
pub const LAYERS: usize = if cfg!(feature = "layers-2") { 2 } else { 1 };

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
/// Micro 4: 24 kHz DSP, so a 3 kHz control rate.
#[cfg(all(feature = "downsampling", not(feature = "voice-packs-6")))]
pub const CONTROL_DIVISOR: u32 = 8;
/// Micro 6 study: six scalar voices at 24 kHz DSP on the fast oscillator, a
/// 1.5 kHz control rate (plans/micro-6/RESULTS.md).
#[cfg(all(feature = "downsampling", feature = "voice-packs-6"))]
pub const CONTROL_DIVISOR: u32 = 16;
/// Micro 3: 32 kHz DSP (3:2 to 48 kHz), fast oscillator, so a 2.67 kHz
/// control rate. The smallest divisor under 75 % on the worst factory program:
/// 95 % at 4, 79 % at 8, 77 % at 10, 71 % at 12 and 16
/// (plans/micro-3/RESULTS.md).
#[cfg(all(feature = "downsampling-3-2", feature = "voice-packs-3"))]
pub const CONTROL_DIVISOR: u32 = 12;
/// Micro 4 at 32 kHz DSP (3:2 to 48 kHz), fast oscillator: 1 kHz control.
/// The smallest divisor under 75 % on the worst factory program: 79 % at 16,
/// 75.6 % at 24, 74 % at 32 (bench/2026-12-09-micro-4-32k/RESULTS.md).
#[cfg(all(feature = "downsampling-3-2", not(feature = "voice-packs-3")))]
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

/// Notes the benches hold: the chord of the model's voice count.
#[cfg(feature = "voice-packs-6")]
pub const BENCH_NOTES: [u8; 6] = [60, 64, 67, 72, 76, 79];
#[cfg(not(feature = "voice-packs-6"))]
pub const BENCH_NOTES: [u8; 4] = [60, 64, 67, 72];
