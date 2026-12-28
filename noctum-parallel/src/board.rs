//! The job board: where the conductor posts a slice of jobs and every thread,
//! the conductor included, claims them one at a time.
//!
//! This is the only place in the crate where threads share memory, and the
//! only synchronisation the pool has. It is model-checked with loom (the tests
//! at the end).
//!
//! # State word
//!
//! One `u64` holds everything a claim or a wait decides on, so that every
//! decision is a single read-modify-write on one location and needs no
//! `SeqCst` reasoning:
//!
//! | Bits | Field |
//! | --- | --- |
//! | 32..64 | epoch: even while a slice is open, odd while the conductor writes the next one |
//! | 16..32 | next: the index of the next unclaimed job of the open slice |
//! | 0..16 | sleepers: workers that are parked or about to park |
//!
//! # Round
//!
//! 1. **Close** (conductor): epoch to odd, next to 0. No claim can succeed on
//!    a closed board, so the descriptor (`data`, `len`, `call`, `run`) can be
//!    rewritten while slow workers still read the old one.
//! 2. **Write** the descriptor and `remaining` (relaxed: the open publishes
//!    them).
//! 3. **Open** (conductor): epoch to even, with release. If any worker
//!    sleeps, unpark every worker.
//! 4. **Claim** (every thread): read the state, read the descriptor, and take
//!    job `next` with a compare-exchange that also checks the epoch. A claim
//!    that succeeds proves the descriptor it read belongs to its epoch: the
//!    next close comes after it in the state's modification order, and the
//!    claim's release and the close's acquire order the reads before the
//!    rewrite.
//! 5. **Complete**: `remaining` minus one, with release, after the job ran.
//! 6. **Wait done** (conductor): until `remaining` is 0, with acquire: every
//!    job's writes are then visible to it.
//!
//! A worker that finds no job waits for the next open epoch: it spins for the
//! configured time, then adds itself to `sleepers` (a compare-exchange that
//! fails if the board opened meanwhile) and parks. The open reads `sleepers`
//! in the same read-modify-write that opens the board, so either the worker
//! sees the new epoch or the conductor sees the sleeper and unparks it: a
//! wake-up cannot be lost. `unpark` before `park` leaves a token, so the
//! window between registering and parking is covered too.

use std::time::{Duration, Instant};

use crate::sync::{
    AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering, Thread, park, spin_hint, yield_now,
};

/// Jobs one slice can hold: the width of the `next` field.
pub(crate) const MAX_JOBS: usize = 0xffff;

const EPOCH_SHIFT: u32 = 32;
const EPOCH_ONE: u64 = 1 << EPOCH_SHIFT;
const NEXT_SHIFT: u32 = 16;
const NEXT_ONE: u64 = 1 << NEXT_SHIFT;
const NEXT_MASK: u64 = 0xffff << NEXT_SHIFT;
const SLEEPER_MASK: u64 = 0xffff;
/// Spin turns between two looks at the clock.
const TURNS_PER_CLOCK_READ: u32 = 64;

/// A published slice of jobs, type-erased: `call(data, index, run, ctx)` runs
/// job `index` of the `len` jobs at `data` with the job function `run`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawTask {
    pub data: *mut (),
    pub len: usize,
    pub call: *mut (),
    pub run: *mut (),
}

impl RawTask {
    pub(crate) const EMPTY: Self = Self {
        data: core::ptr::null_mut(),
        len: 0,
        call: core::ptr::null_mut(),
        run: core::ptr::null_mut(),
    };
}

/// Job `index` of `task`, claimed by the calling thread alone.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Claim {
    pub task: RawTask,
    pub index: usize,
}

/// Keeps a value on a cache line of its own (128 bytes covers the adjacent
/// line prefetch of x86 and the lines of Apple cores).
#[repr(align(128))]
pub(crate) struct Padded<T>(pub(crate) T);

pub(crate) struct JobBoard {
    state: Padded<AtomicU64>,
    remaining: Padded<AtomicUsize>,
    data: AtomicPtr<()>,
    len: AtomicUsize,
    call: AtomicPtr<()>,
    run: AtomicPtr<()>,
    shutdown: AtomicBool,
    job_panicked: AtomicBool,
}

// SAFETY: the raw pointers in the descriptor are only data the conductor
// publishes; the pool that posts them guarantees the jobs may be used from
// any thread (`J: Send`) until `wait_done` returns.
unsafe impl Send for JobBoard {}
// SAFETY: as above; every field is an atomic.
unsafe impl Sync for JobBoard {}

impl JobBoard {
    pub(crate) fn new() -> Self {
        Self {
            state: Padded(AtomicU64::new(0)),
            remaining: Padded(AtomicUsize::new(0)),
            data: AtomicPtr::new(core::ptr::null_mut()),
            len: AtomicUsize::new(0),
            call: AtomicPtr::new(core::ptr::null_mut()),
            run: AtomicPtr::new(core::ptr::null_mut()),
            shutdown: AtomicBool::new(false),
            job_panicked: AtomicBool::new(false),
        }
    }

    /// Conductor: posts `task` and wakes the sleeping `workers`. Returns the
    /// epoch to claim in. The previous slice must be done (`wait_done`).
    pub(crate) fn publish(&self, task: RawTask, workers: &[Thread]) -> u32 {
        debug_assert!(task.len <= MAX_JOBS);
        debug_assert_eq!(self.remaining.0.load(Ordering::Relaxed), 0);
        // Close: odd epoch, next back to 0, sleepers kept.
        let mut current = self.state.0.load(Ordering::Relaxed);
        loop {
            let closed = (current & SLEEPER_MASK)
                | (u64::from(epoch_of(current).wrapping_add(1)) << EPOCH_SHIFT);
            match self.state.0.compare_exchange_weak(
                current,
                closed,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
        self.data.store(task.data, Ordering::Relaxed);
        self.len.store(task.len, Ordering::Relaxed);
        self.call.store(task.call, Ordering::Relaxed);
        self.run.store(task.run, Ordering::Relaxed);
        self.remaining.0.store(task.len, Ordering::Relaxed);
        // Open: even epoch. `fetch_add` wraps the epoch at 2^32 without
        // touching the other fields.
        let before = self.state.0.fetch_add(EPOCH_ONE, Ordering::AcqRel);
        if before & SLEEPER_MASK != 0 {
            for worker in workers {
                worker.unpark();
            }
        }
        epoch_of(before.wrapping_add(EPOCH_ONE))
    }

    /// Any thread: takes the next job of the slice open at `epoch`, or `None`
    /// when every job is taken or the board has moved on.
    pub(crate) fn claim(&self, epoch: u32) -> Option<Claim> {
        let mut state = self.state.0.load(Ordering::Acquire);
        loop {
            if epoch_of(state) != epoch {
                return None;
            }
            let index = next_of(state);
            let len = self.len.load(Ordering::Relaxed);
            if index >= len {
                return None;
            }
            let task = RawTask {
                data: self.data.load(Ordering::Relaxed),
                len,
                call: self.call.load(Ordering::Relaxed),
                run: self.run.load(Ordering::Relaxed),
            };
            match self.state.0.compare_exchange_weak(
                state,
                state + NEXT_ONE,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Claim { task, index }),
                Err(actual) => state = actual,
            }
        }
    }

    /// Any thread: a claimed job has run.
    pub(crate) fn complete(&self) {
        self.remaining.0.fetch_sub(1, Ordering::Release);
    }

    /// Conductor: returns once every job of the open slice has completed;
    /// their writes are then visible. Spins for `spin`, then yields between
    /// looks (it never parks: no worker would wake it).
    pub(crate) fn wait_done(&self, spin: Duration) {
        let mut budget = SpinBudget::new(spin);
        while self.remaining.0.load(Ordering::Acquire) != 0 {
            if budget.exhausted() {
                yield_now();
            } else {
                spin_hint();
            }
        }
    }

    /// Worker: waits for an open epoch other than `seen` and returns it.
    /// Spins for `spin`, then parks until the conductor opens the board.
    pub(crate) fn wait_for_work(&self, seen: u32, spin: Duration) -> u32 {
        let ready = |state: u64| {
            let epoch = epoch_of(state);
            epoch != seen && epoch.is_multiple_of(2)
        };
        let mut budget = SpinBudget::new(spin);
        while !budget.exhausted() {
            let state = self.state.0.load(Ordering::Acquire);
            if ready(state) {
                return epoch_of(state);
            }
            spin_hint();
        }
        // Register as a sleeper, unless the board opened meanwhile.
        let mut state = self.state.0.load(Ordering::Acquire);
        loop {
            if ready(state) {
                return epoch_of(state);
            }
            debug_assert!(state & SLEEPER_MASK < SLEEPER_MASK);
            match self.state.0.compare_exchange_weak(
                state,
                state + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => state = actual,
            }
        }
        loop {
            park();
            let state = self.state.0.load(Ordering::Acquire);
            if ready(state) {
                self.state.0.fetch_sub(1, Ordering::AcqRel);
                return epoch_of(state);
            }
        }
    }

    /// Conductor: tells every worker to leave, and wakes them all.
    pub(crate) fn shutdown(&self, workers: &[Thread]) {
        self.shutdown.store(true, Ordering::Release);
        self.publish(RawTask::EMPTY, workers);
        for worker in workers {
            worker.unpark();
        }
    }

    /// Worker, after `wait_for_work`: whether the pool is closing.
    pub(crate) fn is_shut_down(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    /// Worker: a job it ran panicked.
    pub(crate) fn report_panic(&self) {
        self.job_panicked.store(true, Ordering::Relaxed);
    }

    /// Conductor, after `wait_done`: whether a worker's job panicked since
    /// the last call.
    pub(crate) fn take_panic(&self) -> bool {
        self.job_panicked.swap(false, Ordering::Relaxed)
    }
}

const fn epoch_of(state: u64) -> u32 {
    (state >> EPOCH_SHIFT) as u32
}

const fn next_of(state: u64) -> usize {
    ((state & NEXT_MASK) >> NEXT_SHIFT) as usize
}

/// How long a wait may spin before it gives the core away.
pub(crate) struct SpinBudget {
    start: Option<Instant>,
    limit: Duration,
    turns: u32,
    exhausted: bool,
}

impl SpinBudget {
    pub(crate) fn new(limit: Duration) -> Self {
        Self {
            start: None,
            limit,
            turns: 0,
            // Under loom every wait takes its slow path, which is the one
            // worth checking; spinning would only grow the model.
            exhausted: cfg!(loom) || limit.is_zero(),
        }
    }

    pub(crate) fn exhausted(&mut self) -> bool {
        if self.exhausted {
            return true;
        }
        self.turns += 1;
        if self.turns.is_multiple_of(TURNS_PER_CLOCK_READ) {
            let start = *self.start.get_or_insert_with(Instant::now);
            self.exhausted = start.elapsed() >= self.limit;
        }
        self.exhausted
    }
}

#[cfg(all(test, loom))]
mod loom_tests {
    use std::time::Duration;

    use loom::{cell::UnsafeCell, sync::Arc, thread};

    use crate::board::{JobBoard, RawTask};

    /// One worker, a round of one job then one of two: the worker can lag a round
    /// behind, park and wake, so a lost wake-up, a claim on a stale
    /// descriptor or a job run twice would show. Every job's write must be
    /// seen by the conductor, and two threads never touch one job (loom's
    /// `UnsafeCell` fails the model on a concurrent access).
    #[test]
    fn one_worker_two_rounds() {
        model(3, &[1, 2], 1);
    }

    /// Two workers and the conductor claim the jobs of one round at once,
    /// then shut down.
    #[test]
    fn two_workers_share_a_round() {
        model(2, &[2], 2);
    }

    /// Rounds shorter than the threads, an empty round, and a round after it.
    #[test]
    fn empty_and_short_rounds() {
        model(2, &[1, 0, 1], 1);
    }

    /// Runs `lengths` rounds on `workers` workers under loom, with at most
    /// `preemptions` preemptions unless `LOOM_MAX_PREEMPTIONS` says otherwise.
    fn model(preemptions: usize, lengths: &'static [usize], workers: usize) {
        let mut builder = loom::model::Builder::new();
        if std::env::var_os("LOOM_MAX_PREEMPTIONS").is_none() {
            builder.preemption_bound = Some(preemptions);
        }
        builder.check(move || run_rounds_with(lengths, workers));
    }

    fn run_rounds_with(lengths: &[usize], workers: usize) {
        let board = Arc::new(JobBoard::new());
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let board = board.clone();
                thread::spawn(move || {
                    let mut seen = 0;
                    loop {
                        seen = board.wait_for_work(seen, Duration::ZERO);
                        if board.is_shut_down() {
                            return;
                        }
                        while let Some(claim) = board.claim(seen) {
                            run(claim.task, claim.index);
                            board.complete();
                        }
                    }
                })
            })
            .collect();
        let threads: Vec<_> = handles
            .iter()
            .map(|handle| handle.thread().clone())
            .collect();
        let most = lengths.iter().copied().max().unwrap_or(0);
        let cells: Vec<UnsafeCell<usize>> = (0..most).map(|_| UnsafeCell::new(0)).collect();
        for (round, &len) in lengths.iter().enumerate() {
            let task = RawTask {
                data: cells.as_ptr().cast_mut().cast(),
                len,
                call: core::ptr::null_mut(),
                run: core::ptr::null_mut(),
            };
            let epoch = board.publish(task, &threads);
            while let Some(claim) = board.claim(epoch) {
                run(claim.task, claim.index);
                board.complete();
            }
            board.wait_done(Duration::ZERO);
            // Each job has run once in every round so far that had it, and
            // the conductor sees every write.
            for (index, cell) in cells.iter().enumerate() {
                let expected = lengths[..=round].iter().filter(|&&len| index < len).count();
                // SAFETY: `wait_done` returned: no job runs now.
                assert_eq!(cell.with(|value| unsafe { *value }), expected);
            }
        }
        board.shutdown(&threads);
        for handle in handles {
            handle.join().unwrap();
        }
    }

    fn run(task: RawTask, index: usize) {
        assert!(index < task.len);
        let cells = task.data.cast::<UnsafeCell<usize>>();
        // SAFETY: the claim gives this thread job `index` alone.
        let cell = unsafe { &*cells.add(index) };
        cell.with_mut(|value| unsafe { *value += 1 });
    }
}
