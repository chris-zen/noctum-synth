//! Jobs an engine hands to a runner, so that a host can spread one period's
//! work over threads while the engine itself stays `no_std` and owns none.
//!
//! An engine that renders a period in phases ([`PhasedEngine`]) cuts its work
//! into slices of independent jobs and gives each slice to a [`JobRunner`].
//! [`SerialJobs`] runs them in order on the calling thread; a host crate with
//! threads (`synth-parallel`) implements the same trait with a worker pool.
//! Neither side names the other: the engine knows only this trait, the runner
//! only the job type it is handed.

use crate::profiling::RenderContext;

/// Runs a slice of independent jobs.
pub trait JobRunner {
    /// Calls `run` exactly once on every job of `jobs` and returns when all
    /// have run.
    ///
    /// The jobs of one call touch disjoint state, so they may run in any order
    /// and on any thread. `ctx` belongs to the calling thread; a job run on
    /// another thread gets that thread's own unprofiled context. A job sets the
    /// context's control clock itself.
    fn run_jobs<J: Send>(
        &mut self,
        jobs: &mut [J],
        run: fn(&mut J, &mut RenderContext<'_>),
        ctx: &mut RenderContext<'_>,
    );
}

impl<R: JobRunner + ?Sized> JobRunner for &mut R {
    #[inline(always)]
    fn run_jobs<J: Send>(
        &mut self,
        jobs: &mut [J],
        run: fn(&mut J, &mut RenderContext<'_>),
        ctx: &mut RenderContext<'_>,
    ) {
        (**self).run_jobs(jobs, run, ctx);
    }
}

/// Runs every job in order on the calling thread.
#[derive(Clone, Copy, Debug, Default)]
pub struct SerialJobs;

impl JobRunner for SerialJobs {
    #[inline(always)]
    fn run_jobs<J: Send>(
        &mut self,
        jobs: &mut [J],
        run: fn(&mut J, &mut RenderContext<'_>),
        ctx: &mut RenderContext<'_>,
    ) {
        for job in jobs {
            run(job, ctx);
        }
    }
}

/// An engine whose render hands its expensive work to a [`JobRunner`].
///
/// The output must not depend on the runner: rendering with [`SerialJobs`]
/// and with any other runner gives the same samples, bit for bit.
pub trait PhasedEngine {
    /// Renders interleaved audio with `channels` samples per frame, as the
    /// engine's own `process_interleaved` does, with the jobs run by `runner`.
    fn process_interleaved_with_jobs(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        runner: &mut impl JobRunner,
    );
}

impl<E: PhasedEngine + ?Sized> PhasedEngine for &mut E {
    #[inline(always)]
    fn process_interleaved_with_jobs(
        &mut self,
        buffer: &mut [f32],
        channels: usize,
        runner: &mut impl JobRunner,
    ) {
        (**self).process_interleaved_with_jobs(buffer, channels, runner);
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        jobs::{JobRunner, SerialJobs},
        profiling::RenderContext,
    };

    #[test]
    fn serial_jobs_run_every_job_once() {
        let mut jobs = [0u32; 5];
        let mut ctx = RenderContext::unprofiled();
        SerialJobs.run_jobs(&mut jobs, |job, _| *job += 1, &mut ctx);
        increment_with(&mut SerialJobs, &mut jobs, &mut ctx);
        assert_eq!(jobs, [2; 5]);
    }

    fn increment_with(mut runner: impl JobRunner, jobs: &mut [u32], ctx: &mut RenderContext<'_>) {
        runner.run_jobs(jobs, |job, _| *job += 1, ctx);
    }
}
