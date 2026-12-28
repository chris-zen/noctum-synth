//! Runs an engine's render chains on several threads (host only, `std`).
//!
//! An engine that renders a period in phases ([`noctum_core::jobs::PhasedEngine`])
//! splits its work into chains of steps and hands them to a
//! [`noctum_core::jobs::JobRunner`]. This crate's runner is a [`WorkerPool`]: the
//! thread that renders (the *conductor*) posts the round on a job board, and
//! every thread then takes steps from a chain board, the chain furthest behind
//! first, until all chains are at their end. Everything else, the sequencer
//! plan, events between segments, the master stage, stays on the conductor
//! while the workers wait, so the engine needs no lock. [`ParallelEngine`] puts
//! an engine and a pool together.
//!
//! The crate is generic, as `noctum-core` is: it names no instrument. The
//! instrument's side is its phase API (for the Rev2,
//! `noctum_hesper::instrument::engine::phases`).
//!
//! # Guarantees
//!
//! - Every step of every chain runs exactly once, after the steps it needs,
//!   before `run_chains` returns. When a step panics the round ends early and
//!   the panic is raised on the conductor once no thread is in the round, so
//!   the borrowed chains never outlive the call.
//! - The output does not depend on the thread count: a chain's steps keep their
//!   order, and a step that reads other chains names what it needs.
//! - One thread ([`PoolConfig::threads`] 1) starts no thread and runs the
//!   chains on the caller, exactly as the serial runner.
//! - No allocation and no lock after setup: a step costs a few atomic
//!   operations, plus an `unpark` when a worker sleeps and there is a step for
//!   it.
//!
//! # Waiting
//!
//! A worker without a step spins for [`PoolConfig::spin`] (50 µs by default)
//! and then parks with `std::thread::park`, within a round as between rounds:
//! a patch with work for one thread does not keep the others' cores busy. In a
//! round that keeps every thread busy the next step comes within microseconds,
//! so spinning hands it over in well under a microsecond. On Linux `std`'s
//! parker is a futex on a per-thread word that is woken only when the thread
//! is parked, which is what a hand-written futex would be; it is also
//! portable to the desktop and modelled by loom, so it needs no `unsafe`
//! system calls of our own. A thread is unparked only when a board's state says
//! it sleeps. The conductor itself never parks: it spins, then yields, while
//! workers finish their last steps.
//!
//! # Real-time setup
//!
//! [`PoolConfig::worker_cpus`] pins each worker to a core and
//! [`PoolConfig::realtime_priority`] gives it `SCHED_FIFO` (Linux; elsewhere
//! both are reported refused). [`WorkerPool::reports`] says what was applied.
//! Give workers the conductor's priority and cores of their own: a worker
//! that waits behind another thread holds up the end of every segment.
//!
//! On macOS the conductor is an audio callback, whose thread CoreAudio owns.
//! [`PoolConfig::workgroup`] puts the workers in its workgroup, without which
//! they may run on slower cores and make the render longer than on one thread,
//! and [`WorkerPool::follow_conductor`] copies its time constraint to them.

// Under loom only the two boards are built; the pool that uses the rest is not.
#![cfg_attr(loom, allow(dead_code))]

#[cfg(not(loom))]
mod engine;
#[cfg(not(loom))]
mod pool;

mod board;
mod chains;
mod sync;
pub mod thread_setup;
mod workgroup;

#[cfg(not(loom))]
pub use engine::ParallelEngine;
#[cfg(not(loom))]
pub use pool::{DEFAULT_SPIN, PoolConfig, ThreadTimes, WorkerPool};
pub use thread_setup::{Setup, WorkerReport};
pub use workgroup::Workgroup;
