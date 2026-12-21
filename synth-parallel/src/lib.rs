//! Runs an engine's render jobs on several threads (host only, `std`).
//!
//! An engine that renders a period in phases ([`synth_core::jobs::PhasedEngine`])
//! hands slices of independent jobs to a [`synth_core::jobs::JobRunner`]. This
//! crate's runner is a [`WorkerPool`]: the thread that renders (the
//! *conductor*) posts each slice on a job board, takes jobs itself, and waits
//! for the workers' jobs to finish. Everything else, the sequencer plan,
//! events between segments, the master stage, stays on the conductor while
//! the workers wait, so the engine needs no lock. [`ParallelEngine`] puts an
//! engine and a pool together.
//!
//! The crate is generic, as `synth-core` is: it names no instrument. The
//! instrument's side is its phase API (for the Rev2,
//! `synth_prophet::rev2::engine::phases`).
//!
//! # Guarantees
//!
//! - Every job of a slice runs exactly once before `run_jobs` returns, even
//!   when one panics (the panic is then raised on the conductor), so the
//!   borrowed jobs never outlive the call.
//! - The output does not depend on the thread count: the engine sums job
//!   results in a fixed order after a slice.
//! - One thread ([`PoolConfig::threads`] 1) starts no thread and runs the
//!   jobs in order on the caller, exactly as the serial runner.
//! - No allocation and no lock after setup: a slice costs a few atomic
//!   operations per job, plus one `unpark` per worker when a worker sleeps.
//!
//! # Waiting
//!
//! A worker without a job spins for [`PoolConfig::spin`] (50 µs by default)
//! and then parks with `std::thread::park`. Between the segments of a
//! period the next slice comes within microseconds, so spinning hands it
//! over in well under a microsecond; between periods (the conductor writes to
//! the sound card) the worker parks and frees its core. On Linux `std`'s
//! parker is a futex on a per-thread word that is woken only when the thread
//! is parked, which is what a hand-written futex would be; it is also
//! portable to the desktop and modelled by loom, so it needs no `unsafe`
//! system calls of our own. The conductor unparks only when the board's
//! state says a worker sleeps. The conductor itself never parks: it spins,
//! then yields, while workers finish their last jobs.
//!
//! # Real-time setup
//!
//! [`PoolConfig::worker_cpus`] pins each worker to a core and
//! [`PoolConfig::realtime_priority`] gives it `SCHED_FIFO` (Linux; elsewhere
//! both are reported refused). [`WorkerPool::reports`] says what was applied.
//! Give workers the conductor's priority and cores of their own: a worker
//! that waits behind another thread holds up every segment.

// Under loom only the job board is built; the pool that uses the rest is not.
#![cfg_attr(loom, allow(dead_code))]

#[cfg(not(loom))]
mod engine;
#[cfg(not(loom))]
mod pool;

mod board;
mod sync;
pub mod thread_setup;

#[cfg(not(loom))]
pub use engine::ParallelEngine;
#[cfg(not(loom))]
pub use pool::{DEFAULT_SPIN, PoolConfig, ThreadTimes, WorkerPool};
pub use thread_setup::{Setup, WorkerReport};
