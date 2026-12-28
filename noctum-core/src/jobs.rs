//! Work an engine hands to a runner, so that a host can spread one period's
//! render over threads while the engine itself stays `no_std` and owns none.
//!
//! An engine that renders a period in phases ([`PhasedEngine`]) splits its work
//! into [`Chain`]s: a chain is a run of steps that must happen in order (a
//! voice block over consecutive stretches of time), and chains run side by
//! side. A step may need other chains to have got far enough (a layer's
//! effects need the stretch its voices have rendered), which the [`ChainPlan`]
//! says. [`SerialJobs`] runs the steps on the calling thread; a host crate
//! with threads (`noctum-parallel`) implements [`JobRunner`] with a worker pool.
//! Neither side names the other: the engine knows only this trait, the runner
//! only the chain type it is handed.
//!
//! Steps, rather than whole chains, are what threads share out: four equal
//! chains keep three threads busy, because a thread that finishes a step takes
//! the chain that is furthest behind.

use core::ops::Range;

use crate::profiling::RenderContext;

/// Steps that run one after the other, on any thread.
pub trait Chain: Send {
    /// How far the chain has got, from 0 to [`ChainPlan::end`].
    fn progress(&self) -> u32;

    /// Runs the next step. It must raise [`Self::progress`], by one or more.
    ///
    /// `ctx` belongs to the thread that runs the step and may be unprofiled;
    /// the step sets the control clock itself.
    fn step(&mut self, ctx: &mut RenderContext<'_>);
}

/// What the next step of a chain waits for: every chain of `chains` has
/// reached `progress`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    pub chains: Range<usize>,
    pub progress: u32,
}

/// The order between the steps of different chains.
///
/// Progress is a position in time common to all chains, and a runner takes the
/// chain that is furthest behind first. A plan must always leave some chain
/// that can go on until every chain is at the end.
pub trait ChainPlan: Sync {
    /// The progress at which every chain is finished.
    fn end(&self) -> u32;

    /// What chain `chain` waits for before the step it takes at `progress`,
    /// or `None` when it can always go on.
    fn needs(&self, chain: usize, progress: u32) -> Option<Needs>;
}

/// Runs chains to their end.
///
/// # Safety
///
/// Chains may share memory and leave it to the plan to keep them apart. So an
/// implementation must run each step after what [`ChainPlan::needs`] says, with
/// everything those steps wrote visible to it, never two steps of a chain at
/// once, and none after `run_chains` has returned or unwound.
pub unsafe trait JobRunner {
    /// Runs every step of every chain, each after what it needs, and returns
    /// when all chains are at the end.
    ///
    /// What a step wrote is visible to every step that needs it, and to the
    /// caller afterwards. `ctx` belongs to the calling thread; a step run on
    /// another thread gets that thread's own unprofiled context.
    fn run_chains<C: Chain>(
        &mut self,
        chains: &mut [C],
        plan: &impl ChainPlan,
        ctx: &mut RenderContext<'_>,
    );
}

// SAFETY: the runner behind the reference keeps the contract.
unsafe impl<R: JobRunner + ?Sized> JobRunner for &mut R {
    #[inline(always)]
    fn run_chains<C: Chain>(
        &mut self,
        chains: &mut [C],
        plan: &impl ChainPlan,
        ctx: &mut RenderContext<'_>,
    ) {
        (**self).run_chains(chains, plan, ctx);
    }
}

/// Runs every step on the calling thread, one of each chain in turn.
#[derive(Clone, Copy, Debug, Default)]
pub struct SerialJobs;

// SAFETY: one thread runs a step at a time, and only when `is_ready` says so.
unsafe impl JobRunner for SerialJobs {
    #[inline(always)]
    fn run_chains<C: Chain>(
        &mut self,
        chains: &mut [C],
        plan: &impl ChainPlan,
        ctx: &mut RenderContext<'_>,
    ) {
        loop {
            let mut stepped = false;
            for index in 0..chains.len() {
                let progress = chains[index].progress();
                if progress < plan.end()
                    && is_ready(plan, index, progress, |chain| chains[chain].progress())
                {
                    chains[index].step(ctx);
                    debug_assert!(chains[index].progress() > progress, "a step must advance");
                    stepped = true;
                }
            }
            if !stepped {
                debug_assert!(
                    chains.iter().all(|chain| chain.progress() >= plan.end()),
                    "a plan must leave a chain that can go on"
                );
                return;
            }
        }
    }
}

/// Whether chain `chain`, at `progress`, can take its next step, when the
/// other chains are at `progress_of`. For runners.
#[inline(always)]
pub fn is_ready(
    plan: &impl ChainPlan,
    chain: usize,
    progress: u32,
    mut progress_of: impl FnMut(usize) -> u32,
) -> bool {
    plan.needs(chain, progress).is_none_or(|mut needs| {
        needs
            .chains
            .all(|other| progress_of(other) >= needs.progress)
    })
}

/// An engine whose render hands its expensive work to a [`JobRunner`].
///
/// The output must not depend on the runner: rendering with [`SerialJobs`]
/// and with any other runner gives the same samples, bit for bit.
pub trait PhasedEngine {
    /// Renders interleaved audio with `channels` samples per frame, as the
    /// engine's own `process_interleaved` does, with the chains run by
    /// `runner`.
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
        jobs::{Chain, ChainPlan, JobRunner, Needs, SerialJobs},
        profiling::RenderContext,
    };

    /// Counts its steps; the last chain follows the others by one step.
    struct Counter(u32);

    impl Chain for Counter {
        fn progress(&self) -> u32 {
            self.0
        }

        fn step(&mut self, _: &mut RenderContext<'_>) {
            self.0 += 1;
        }
    }

    struct FollowTheRest {
        last: usize,
        end: u32,
    }

    impl ChainPlan for FollowTheRest {
        fn end(&self) -> u32 {
            self.end
        }

        fn needs(&self, chain: usize, progress: u32) -> Option<Needs> {
            (chain == self.last).then_some(Needs {
                chains: 0..self.last,
                progress: progress + 1,
            })
        }
    }

    #[test]
    fn serial_jobs_take_every_chain_to_its_end() {
        let mut ctx = RenderContext::unprofiled();
        let mut chains = [const { Counter(0) }; 4];
        let plan = FollowTheRest { last: 3, end: 5 };
        run_with(&mut SerialJobs, &mut chains, &plan, &mut ctx);
        assert!(chains.iter().all(|chain| chain.0 == 5));
        // Finished chains are left alone.
        SerialJobs.run_chains(&mut chains, &plan, &mut ctx);
        assert!(chains.iter().all(|chain| chain.0 == 5));
    }

    fn run_with(
        mut runner: impl JobRunner,
        chains: &mut [Counter],
        plan: &impl ChainPlan,
        ctx: &mut RenderContext<'_>,
    ) {
        runner.run_chains(chains, plan, ctx);
    }
}
