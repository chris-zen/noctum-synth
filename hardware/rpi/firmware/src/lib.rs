//! Shared helpers for Noctum Mini userspace (profiling + benches).

pub mod audio_threads;
pub mod bench;
pub mod devices;
pub mod instrument;
pub mod output;
pub mod oversampling;
pub mod panel;
pub mod profiling;
pub mod programs;
pub mod realtime;
pub mod remote;
pub mod screen;
pub mod selkie;
pub mod settings;

pub use bench::{
    RawTiming, budget_ns, budget_permille, flush_stdout, measured_blocks, period_frames,
    profiled_blocks, report_profile_snapshot, report_raw_case, warmup_blocks,
};
pub use profiling::{AudioProfiler, Snapshot};
