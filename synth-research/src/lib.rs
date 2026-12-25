//! Oscillator experiments and offline comparison infrastructure.
//!
//! Dependencies point from research to production: `synth-core` never depends
//! on this crate. Production DSP is reused through its normal public API.

#![no_std]

pub mod chimera;
mod gray_box_oscillator;
mod gray_box_profile;
pub mod ideal_wavetable;
mod lp_blit_oscillator;
mod nonlinear_phase_oscillator;
mod registry;
mod target_conditioned_oscillator;
mod target_conditioned_profile;
mod target_conditioned_profile_v2;

pub use ideal_wavetable::{
    IdealWavetableBank, IdealWavetableOscillator, WAVETABLE_BANK_SAMPLES,
    generate_ideal_wavetable_bank,
};
pub use registry::{
    OscillatorResearchModel, RegisteredResearchModel, ResearchComparisonMetrics,
    ResearchDiagnosticFrame, ResearchError, ResearchEvent, ResearchModelCapabilities,
    ResearchModelDescriptor, ResearchModelFamily, ResearchModelId, ResearchParameterDescriptor,
    ResearchParameterScale, ResearchRegistry, ResearchRenderCase, ResearchRenderSummary,
    ResearchSignalMetrics, render_research_case,
};
