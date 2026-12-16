//! Shared helpers for Noctum Mini userspace (profiling + benches).

pub mod bench;
pub mod output;
pub mod profiling;

pub use bench::{
	RawTiming, budget_ns, budget_permille, flush_stdout, measured_blocks, period_frames,
	profiled_blocks, report_profile_snapshot, report_raw_case, warmup_blocks,
};
pub use profiling::{AudioProfiler, Snapshot};
