//! The chain board: how far each chain of a round has got, and who takes the
//! next step.
//!
//! The job board ([`crate::board`]) puts every thread of the pool to work on a
//! round; here they share out its steps. The board knows only numbers (chains
//! by index, their progress); the pool holds the chains themselves. It is
//! model-checked with loom (the tests at the end).
//!
//! # State
//!
//! - One word per chain: its progress, and whether a thread has taken it.
//! - One word for the round: a version that every finished step raises, and
//!   one bit per runner (thread) that sleeps.
//!
//! # Round
//!
//! 1. **Reset** (conductor): before the round is posted, when no other thread
//!    looks at the board.
//! 2. **Take**: read the version, then look at every chain. Of those that are
//!    free, unfinished and have what they need, take the one furthest behind
//!    with a compare-exchange. Acquire on the progress words makes what the
//!    finished steps wrote visible.
//! 3. **Give back**: store the new progress (release), then raise the version.
//!    If runners sleep and more chains can go on than this thread will take
//!    itself, wake one for each; after the last step, wake all.
//! 4. **Wait**: a runner that found nothing waits until the version is no
//!    longer the one it read before it looked. A worker spins, then sets its
//!    sleep bit with a compare-exchange that fails if the version has moved,
//!    and parks until its bit is cleared.
//!
//! No step is stranded: of the steps that a waiting chain needs, the one whose
//! version comes last sees all the others, and its thread looks again before
//! it waits. Nor is a wake-up lost: raising the version reads the sleep bits in
//! the same read-modify-write, so either the sleeper's compare-exchange fails
//! or the finishing thread sees its bit.

use std::time::Duration;

use noctum_core::jobs::{ChainPlan, is_ready};

use crate::{
    board::{Padded, SpinBudget},
    sync::{AtomicBool, AtomicU32, AtomicU64, Ordering, Thread, park, spin_hint, yield_now},
};

/// Chains one round can hold.
pub(crate) const MAX_CHAINS: usize = 64;
/// Threads one round can use: the width of the sleep bits.
pub(crate) const MAX_RUNNERS: usize = 16;
/// The runner that never sleeps: the thread that owns the pool.
pub(crate) const CONDUCTOR: usize = 0;

const TAKEN: u32 = 1;
const PROGRESS_SHIFT: u32 = 1;
const VERSION_ONE: u64 = 1 << MAX_RUNNERS;
const SLEEPER_MASK: u64 = VERSION_ONE - 1;

/// What a runner that looked for a step found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Take {
    /// This chain is the caller's until it gives it back.
    Chain(usize),
    /// Nothing can go on now; wait for a change since this version.
    Nothing(u64),
    /// Every chain is at the end, or the round was abandoned.
    Finished,
}

pub(crate) struct ChainBoard {
    chains: [Padded<AtomicU32>; MAX_CHAINS],
    state: Padded<AtomicU64>,
    abandoned: AtomicBool,
}

impl ChainBoard {
    pub(crate) fn new() -> Self {
        Self {
            chains: std::array::from_fn(|_| Padded(AtomicU32::new(0))),
            state: Padded(AtomicU64::new(0)),
            abandoned: AtomicBool::new(false),
        }
    }

    /// Conductor, before the round is posted: sets where each chain starts.
    /// Relaxed: posting the round publishes it.
    pub(crate) fn reset(&self, progress: impl Iterator<Item = u32>) {
        for (chain, progress) in self.chains.iter().zip(progress) {
            chain.0.store(progress << PROGRESS_SHIFT, Ordering::Relaxed);
        }
        self.abandoned.store(false, Ordering::Relaxed);
    }

    /// Takes the chain furthest behind among the `count` chains that can go
    /// on; of equals, `last`, whose state the caller's cache still holds.
    pub(crate) fn take(&self, count: usize, plan: &impl ChainPlan, last: Option<usize>) -> Take {
        loop {
            let version = self.state.0.load(Ordering::Acquire) & !SLEEPER_MASK;
            if self.abandoned.load(Ordering::Acquire) {
                return Take::Finished;
            }
            let mut best: Option<(usize, u32)> = None;
            let mut finished = true;
            for index in 0..count {
                let word = self.chains[index].0.load(Ordering::Acquire);
                let progress = word >> PROGRESS_SHIFT;
                if progress >= plan.end() {
                    continue;
                }
                finished = false;
                let better = best.is_none_or(|(_, best_word)| {
                    word < best_word || (word == best_word && Some(index) == last)
                });
                if word & TAKEN == 0 && better && self.is_ready(plan, index, progress) {
                    best = Some((index, word));
                }
            }
            if finished {
                return Take::Finished;
            }
            let Some((index, word)) = best else {
                return Take::Nothing(version);
            };
            if self.chains[index]
                .0
                .compare_exchange(word, word | TAKEN, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                return Take::Chain(index);
            }
            // Another thread was faster; look again.
        }
    }

    /// Gives chain `index` back at its new `progress`, and wakes the sleeping
    /// workers there is work for. `threads` are the workers, runner 1 first.
    pub(crate) fn give_back(
        &self,
        index: usize,
        progress: u32,
        count: usize,
        plan: &impl ChainPlan,
        threads: &[Thread],
    ) {
        self.chains[index]
            .0
            .store(progress << PROGRESS_SHIFT, Ordering::Release);
        if self.raise_version() == 0 {
            return;
        }
        let mut finished = true;
        let mut ready = 0;
        for chain in 0..count {
            let word = self.chains[chain].0.load(Ordering::Acquire);
            let progress = word >> PROGRESS_SHIFT;
            if progress < plan.end() {
                finished = false;
                ready += usize::from(word & TAKEN == 0 && self.is_ready(plan, chain, progress));
            }
        }
        // This thread takes one of the ready chains itself.
        let wanted = if finished {
            usize::MAX
        } else {
            ready.saturating_sub(1)
        };
        self.wake(wanted, threads);
    }

    /// Ends the round early: a step panicked, and its chain never finishes.
    pub(crate) fn abandon(&self, threads: &[Thread]) {
        self.abandoned.store(true, Ordering::Release);
        self.raise_version();
        self.wake(usize::MAX, threads);
    }

    /// Waits until a step has finished since `version`, which
    /// [`Take::Nothing`] gave. A worker that has spun for `spin` sleeps until
    /// there is work for it; the conductor only yields.
    pub(crate) fn wait(&self, version: u64, runner: usize, spin: Duration) {
        let mut budget = SpinBudget::new(spin);
        while self.version() == version {
            if !budget.exhausted() {
                spin_hint();
            } else if runner == CONDUCTOR {
                yield_now();
            } else {
                self.sleep(version, runner);
                return;
            }
        }
    }

    fn sleep(&self, version: u64, runner: usize) {
        let bit = 1 << runner;
        let mut state = self.state.0.load(Ordering::Acquire);
        loop {
            if state & !SLEEPER_MASK != version {
                return;
            }
            match self.state.0.compare_exchange_weak(
                state,
                state | bit,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(changed) => state = changed,
            }
        }
        while self.state.0.load(Ordering::Acquire) & bit != 0 {
            park();
        }
    }

    fn wake(&self, mut wanted: usize, threads: &[Thread]) {
        let sleepers = self.state.0.load(Ordering::Acquire) & SLEEPER_MASK;
        for (index, thread) in threads.iter().enumerate() {
            if wanted == 0 {
                return;
            }
            let bit = 1 << (index + 1);
            // Only the thread that clears the bit unparks.
            if sleepers & bit != 0 && self.state.0.fetch_and(!bit, Ordering::AcqRel) & bit != 0 {
                thread.unpark();
                wanted -= 1;
            }
        }
    }

    /// Returns the sleep bits at that moment.
    fn raise_version(&self) -> u64 {
        self.state.0.fetch_add(VERSION_ONE, Ordering::AcqRel) & SLEEPER_MASK
    }

    fn version(&self) -> u64 {
        self.state.0.load(Ordering::Acquire) & !SLEEPER_MASK
    }

    fn is_ready(&self, plan: &impl ChainPlan, chain: usize, progress: u32) -> bool {
        is_ready(plan, chain, progress, |other| {
            self.chains[other].0.load(Ordering::Acquire) >> PROGRESS_SHIFT
        })
    }
}

#[cfg(all(test, loom))]
mod loom_tests {
    use std::time::Duration;

    use loom::{
        cell::UnsafeCell,
        sync::{Arc, Mutex},
        thread,
    };
    use noctum_core::jobs::{ChainPlan, Needs};

    use crate::chains::{CONDUCTOR, ChainBoard, Take};

    /// Chain 0 goes on alone; chain 1 needs what each step of chain 0 wrote.
    #[test]
    fn a_follower_sees_the_step_it_needs() {
        model(2, 2, 2, 1);
    }

    /// Two independent chains and a follower of both.
    #[test]
    fn two_threads_share_two_chains_and_their_follower() {
        model(3, 3, 1, 1);
    }

    /// More threads than steps that can go on, so that two workers sleep.
    #[test]
    fn three_threads_share_a_chain_and_its_follower() {
        model(1, 2, 1, 2);
    }

    /// A step that panics ends the round for a worker that sleeps.
    #[test]
    fn an_abandoned_round_wakes_the_sleepers() {
        let mut builder = loom::model::Builder::new();
        builder.preemption_bound = Some(3);
        builder.check(|| {
            let board = Arc::new(ChainBoard::new());
            board.reset([0, 0].into_iter());
            let plan = Follow { last: 1, end: 1 };
            let Take::Chain(0) = board.take(2, &plan, None) else {
                panic!("chain 0 can go on");
            };
            let worker = {
                let board = board.clone();
                thread::spawn(move || {
                    while let Take::Nothing(version) = board.take(2, &plan, None) {
                        board.wait(version, 1, Duration::ZERO);
                    }
                })
            };
            board.abandon(&[worker.thread().clone()]);
            worker.join().unwrap();
        });
    }

    #[derive(Clone, Copy)]
    struct Follow {
        last: usize,
        end: u32,
    }

    impl ChainPlan for Follow {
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

    /// Every chain counts its steps in a cell of its own; the last one reads
    /// the others' cells of the step it needs. Loom fails the model on a
    /// concurrent access, a stale read or a thread that never wakes.
    fn model(preemptions: usize, chains: usize, steps: u32, workers: usize) {
        let mut builder = loom::model::Builder::new();
        if std::env::var_os("LOOM_MAX_PREEMPTIONS").is_none() {
            builder.preemption_bound = Some(preemptions);
        }
        builder.check(move || {
            let board = Arc::new(ChainBoard::new());
            board.reset((0..chains).map(|_| 0));
            let plan = Follow {
                last: chains - 1,
                end: steps,
            };
            // One cell per chain and step.
            let cells: Arc<Vec<UnsafeCell<u32>>> = Arc::new(
                (0..chains * steps as usize)
                    .map(|_| UnsafeCell::new(0))
                    .collect(),
            );
            // Every thread may have to wake any worker, so two workers wait for
            // the list of both. One worker has nobody else to wake.
            let shared = Arc::new(Mutex::new(Vec::new()));
            let handles: Vec<_> = (1..=workers)
                .map(|runner| {
                    let (board, cells, shared) = (board.clone(), cells.clone(), shared.clone());
                    thread::spawn(move || {
                        let threads = if workers == 1 {
                            Vec::new()
                        } else {
                            thread::park();
                            shared.lock().unwrap().clone()
                        };
                        run(&board, &plan, &cells, chains, runner, &threads);
                    })
                })
                .collect();
            let threads: Vec<_> = handles.iter().map(|h| h.thread().clone()).collect();
            if workers > 1 {
                shared.lock().unwrap().clone_from(&threads);
                threads.iter().for_each(loom::thread::Thread::unpark);
            }
            run(&board, &plan, &cells, chains, CONDUCTOR, &threads);
            for handle in handles {
                handle.join().unwrap();
            }
            for cell in cells.iter() {
                // SAFETY: every thread has left the round.
                assert_eq!(cell.with(|value| unsafe { *value }), 1);
            }
        });
    }

    fn run(
        board: &ChainBoard,
        plan: &Follow,
        cells: &[UnsafeCell<u32>],
        chains: usize,
        runner: usize,
        threads: &[loom::thread::Thread],
    ) {
        loop {
            match board.take(chains, plan, None) {
                Take::Finished => return,
                Take::Nothing(version) => board.wait(version, runner, Duration::ZERO),
                Take::Chain(index) => {
                    let step = board.progress(index);
                    if index == plan.last {
                        for other in 0..index {
                            let cell = &cells[other * plan.end as usize + step as usize];
                            // SAFETY: the plan says that step has finished.
                            assert_eq!(cell.with(|value| unsafe { *value }), 1);
                        }
                    }
                    let cell = &cells[index * plan.end as usize + step as usize];
                    // SAFETY: this thread took the chain, alone.
                    cell.with_mut(|value| unsafe { *value += 1 });
                    board.give_back(index, step + 1, chains, plan, threads);
                }
            }
        }
    }

    impl ChainBoard {
        fn progress(&self, chain: usize) -> u32 {
            self.chains[chain]
                .0
                .load(loom::sync::atomic::Ordering::Acquire)
                >> super::PROGRESS_SHIFT
        }
    }
}
