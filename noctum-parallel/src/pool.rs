//! The worker pool: threads that wait at the job board until the conductor (the
//! thread that owns the pool) posts a round of chains, and then share out the
//! chains' steps with it on the chain board.

use std::{
    any::Any,
    cell::{Cell, UnsafeCell},
    io, mem,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle, Thread},
    time::{Duration, Instant},
};

use noctum_core::{
    jobs::{Chain, ChainPlan, JobRunner, SerialJobs},
    profiling::RenderContext,
};

use crate::{
    board::{Claim, JobBoard, RawTask},
    chains::{CONDUCTOR, ChainBoard, MAX_CHAINS, MAX_RUNNERS, Take},
    thread_setup::{self, WorkerReport},
    workgroup::Workgroup,
};

/// How long a waiting thread spins before it parks (a worker) or yields (the
/// conductor), unless the configuration says otherwise.
pub const DEFAULT_SPIN: Duration = Duration::from_micros(50);

/// How a pool is made.
#[derive(Clone, Debug)]
pub struct PoolConfig {
    /// Threads that render, the calling thread included. 1 (or 0) runs every
    /// job on the calling thread, in order, and starts no thread.
    pub threads: usize,
    /// How long a waiting thread spins before it gives its core away. Spinning
    /// keeps a hand-over between steps to a few hundred nanoseconds;
    /// parking costs a wake-up of tens of microseconds, but frees the core and
    /// keeps it cool between periods.
    pub spin: Duration,
    /// The core of each worker, in order (worker 0 first). A worker past the
    /// end of the list is not pinned.
    pub worker_cpus: Vec<usize>,
    /// `SCHED_FIFO` priority of the workers; `None` leaves them at normal
    /// priority. Give them the conductor's: a worker that a busier thread can
    /// preempt holds up the end of every round.
    pub realtime_priority: Option<i32>,
    /// The macOS workgroup of the conductor's thread, which the workers join
    /// (see [`Workgroup`]).
    pub workgroup: Option<Workgroup>,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            threads: 1,
            spin: DEFAULT_SPIN,
            worker_cpus: Vec::new(),
            realtime_priority: None,
            workgroup: None,
        }
    }
}

impl PoolConfig {
    /// `threads` rendering threads, unpinned, at normal priority.
    pub fn with_threads(threads: usize) -> Self {
        Self {
            threads,
            ..Self::default()
        }
    }
}

/// What one rendering thread has done since the pool started. A host takes the
/// difference of two readings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadTimes {
    /// Time spent running steps.
    pub busy_ns: u64,
    /// Time of the rounds this thread did not spend running steps: waking up,
    /// or waiting for a step that can go on.
    pub wait_ns: u64,
}

thread_local! {
    /// Which runner of its pool this thread is; a pool's owner is the conductor.
    static RUNNER: Cell<usize> = const { Cell::new(CONDUCTOR) };
}

/// Runs chains on the calling thread (the conductor) and `threads - 1` workers.
///
/// [`JobRunner::run_chains`] posts one job per thread on the job board; each
/// job takes steps from the chain board until every chain is at its end. It
/// returns only when all have, even when a step panics (the panic is then
/// raised on the conductor). It allocates nothing and takes no lock: a few
/// atomic operations per step, and an `unpark` for a worker that sleeps when
/// there is a step for it.
pub struct WorkerPool {
    board: Arc<JobBoard>,
    chains: Box<ChainBoard>,
    threads: Vec<Thread>,
    handles: Vec<JoinHandle<()>>,
    reports: Vec<WorkerReport>,
    spin: Duration,
    /// Step time of each thread, the conductor first.
    busy: Box<[AtomicU64]>,
    /// Time from posting each round to its end, summed.
    round_ns: u64,
}

impl WorkerPool {
    /// Starts the workers and waits until each has applied its affinity and
    /// priority (see [`Self::reports`]).
    pub fn new(config: &PoolConfig) -> io::Result<Self> {
        let workers = config.threads.saturating_sub(1).min(MAX_RUNNERS - 1);
        let board = Arc::new(JobBoard::new());
        let (report_tx, report_rx) = mpsc::channel();
        let mut handles = Vec::with_capacity(workers);
        for index in 0..workers {
            let worker_board = board.clone();
            let report_tx = report_tx.clone();
            let cpu = config.worker_cpus.get(index).copied();
            let priority = config.realtime_priority;
            let workgroup = config.workgroup.clone();
            let spin = config.spin;
            let spawned = thread::Builder::new()
                .name(format!("synth-worker-{index}"))
                .spawn(move || {
                    // The worker leaves the workgroup when it ends.
                    let (report, _membership) =
                        WorkerReport::apply(index, cpu, priority, workgroup);
                    // The pool waits for every report; a pool that failed to
                    // start has dropped the receiver, and the worker leaves at
                    // the shutdown that follows.
                    let _ = report_tx.send(report);
                    RUNNER.set(index + 1);
                    work(&worker_board, spin);
                });
            match spawned {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    let threads: Vec<_> = handles.iter().map(|h| h.thread().clone()).collect();
                    board.shutdown(&threads);
                    for handle in handles {
                        let _ = handle.join();
                    }
                    return Err(error);
                }
            }
        }
        drop(report_tx);
        let mut reports: Vec<WorkerReport> = report_rx.iter().take(workers).collect();
        reports.sort_by_key(|report| report.index);
        let threads = handles
            .iter()
            .map(|handle| handle.thread().clone())
            .collect();
        Ok(Self {
            board,
            chains: Box::new(ChainBoard::new()),
            threads,
            handles,
            reports,
            spin: config.spin,
            busy: (0..=workers).map(|_| AtomicU64::new(0)).collect(),
            round_ns: 0,
        })
    }

    /// Threads that render, the conductor included.
    pub fn threads(&self) -> usize {
        self.handles.len() + 1
    }

    /// The step and waiting time of thread `thread` (0 is the conductor, then
    /// worker 0 and so on) since the pool started.
    pub fn times(&self, thread: usize) -> ThreadTimes {
        let busy_ns = self
            .busy
            .get(thread)
            .map_or(0, |b| b.load(Ordering::Relaxed));
        ThreadTimes {
            busy_ns,
            wait_ns: self.round_ns.saturating_sub(busy_ns),
        }
    }

    /// Gives every worker the real-time constraint of the calling thread, for a
    /// conductor whose thread the host did not make (an audio callback).
    ///
    /// On macOS a callback thread has a time constraint sized to the device's
    /// period, which is known only once it runs: call this from the first
    /// callback, and again when the period changes. It makes a system call per
    /// worker and allocates nothing. Returns whether the workers were changed;
    /// `false` when the caller is an ordinary thread, or on another system,
    /// where the workers keep what [`PoolConfig`] gave them.
    pub fn follow_conductor(&self) -> io::Result<bool> {
        thread_setup::follow_current_thread(&self.handles)
    }

    /// How each worker's affinity and priority were set, worker 0 first.
    pub fn reports(&self) -> &[WorkerReport] {
        &self.reports
    }
}

// SAFETY: the chain board gives a chain to one thread at a time, and only when
// what it needs is there, with acquire and release between the threads; the
// job board returns once no thread is in the round.
unsafe impl JobRunner for WorkerPool {
    /// # Panics
    ///
    /// If there are more than 64 chains, or a step panics.
    fn run_chains<C: Chain>(
        &mut self,
        chains: &mut [C],
        plan: &impl ChainPlan,
        ctx: &mut RenderContext<'_>,
    ) {
        let started = Instant::now();
        if self.handles.is_empty() || chains.len() <= 1 {
            // Exactly the serial runner: no other thread is involved.
            SerialJobs.run_chains(chains, plan, ctx);
            let ns = elapsed_ns(started);
            self.busy[CONDUCTOR].fetch_add(ns, Ordering::Relaxed);
            self.round_ns += ns;
            return;
        }
        assert!(chains.len() <= MAX_CHAINS, "too many chains");
        self.chains
            .reset(chains.iter().map(|chain| chain.progress()));
        let round = Round {
            chains: share_out(chains),
            plan,
            board: &self.chains,
            threads: &self.threads,
            busy: &self.busy,
            spin: self.spin,
        };
        // One job per thread. A thread that comes late finds its job taken by
        // the conductor, after the end of the round, or nothing left to do.
        let mut jobs: [&Round<'_, C, _>; MAX_RUNNERS] = [&round; MAX_RUNNERS];
        run_slice(
            &self.board,
            &self.threads,
            self.spin,
            &mut jobs[..=self.handles.len()],
            |round, ctx| round.run(RUNNER.get(), ctx),
            ctx,
        );
        self.round_ns += elapsed_ns(started);
    }
}

/// The chains of one `run_chains` call, shared by the threads that run them.
struct Round<'a, C, P> {
    chains: &'a [UnsafeCell<C>],
    plan: &'a P,
    board: &'a ChainBoard,
    threads: &'a [Thread],
    busy: &'a [AtomicU64],
    spin: Duration,
}

// SAFETY: a chain is only touched by the thread that took it from the board,
// one at a time, with the board's acquire and release between two threads, and
// `Chain` is `Send`. The plan is `Sync`, and so is everything else.
unsafe impl<C: Chain, P: ChainPlan> Sync for Round<'_, C, P> {}

/// The chains as cells, for threads that each touch some of them.
fn share_out<C>(chains: &mut [C]) -> &[UnsafeCell<C>] {
    // SAFETY: `UnsafeCell<C>` has the layout of `C`, and the exclusive borrow
    // is given up for as long as the cells live.
    unsafe { &*(core::ptr::from_mut(chains) as *const [UnsafeCell<C>]) }
}

impl<C: Chain, P: ChainPlan> Round<'_, C, P> {
    /// Runs steps on this thread, runner `runner`, until the round is over.
    fn run(&self, runner: usize, ctx: &mut RenderContext<'_>) {
        let count = self.chains.len();
        let mut last = None;
        loop {
            match self.board.take(count, self.plan, last) {
                Take::Finished => return,
                Take::Nothing(version) => self.board.wait(version, runner, self.spin),
                Take::Chain(index) => {
                    let started = Instant::now();
                    // SAFETY: the board gave this thread the chain, alone,
                    // until `give_back`.
                    let chain = unsafe { &mut *self.chains[index].get() };
                    let stepped = panic::catch_unwind(AssertUnwindSafe(|| {
                        chain.step(ctx);
                        chain.progress()
                    }));
                    self.busy[runner].fetch_add(elapsed_ns(started), Ordering::Relaxed);
                    match stepped {
                        Ok(progress) => {
                            self.board
                                .give_back(index, progress, count, self.plan, self.threads);
                        }
                        Err(payload) => {
                            self.board.abandon(self.threads);
                            panic::resume_unwind(payload);
                        }
                    }
                    last = Some(index);
                }
            }
        }
    }
}

/// Posts `jobs`, runs what the conductor can claim, and waits for the rest.
fn run_slice<J: Send>(
    board: &JobBoard,
    threads: &[Thread],
    spin: Duration,
    jobs: &mut [J],
    run: fn(&mut J, &mut RenderContext<'_>),
    ctx: &mut RenderContext<'_>,
) {
    let task = RawTask {
        data: jobs.as_mut_ptr().cast(),
        len: jobs.len(),
        call: call_job::<J> as CallJob as *mut (),
        run: run as *mut (),
    };
    let epoch = board.publish(task, threads);
    let mut panic: Option<Box<dyn Any + Send>> = None;
    while let Some(claim) = board.claim(epoch) {
        // The jobs must all finish before this frame (which borrows them)
        // unwinds, so a panic waits for the others.
        // SAFETY: the claim gives this thread job `claim.index` of the slice
        // posted above, alone.
        let result = panic::catch_unwind(AssertUnwindSafe(|| unsafe { invoke(claim, ctx) }));
        board.complete();
        if let Err(payload) = result {
            panic.get_or_insert(payload);
        }
    }
    board.wait_done(spin);
    // Taken first, so that it does not outlive the round when both threw.
    let worker_panicked = board.take_panic();
    if let Some(payload) = panic {
        panic::resume_unwind(payload);
    }
    if worker_panicked {
        panic!("a job panicked on a worker thread");
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        self.board.shutdown(&self.threads);
        for handle in mem::take(&mut self.handles) {
            // A worker catches its jobs' panics, so it ends cleanly.
            let _ = handle.join();
        }
    }
}

/// A worker's life: wait for a slice, run what it can claim, again.
fn work(board: &JobBoard, spin: Duration) {
    let mut ctx = RenderContext::unprofiled();
    let mut seen = 0;
    loop {
        seen = board.wait_for_work(seen, spin);
        if board.is_shut_down() {
            return;
        }
        while let Some(claim) = board.claim(seen) {
            // SAFETY: the claim gives this thread job `claim.index` alone,
            // and the conductor waits for `complete` before the slice goes.
            let result =
                panic::catch_unwind(AssertUnwindSafe(|| unsafe { invoke(claim, &mut ctx) }));
            if result.is_err() {
                board.report_panic();
            }
            board.complete();
        }
    }
}

fn elapsed_ns(started: Instant) -> u64 {
    started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
}

type CallJob = unsafe fn(*mut (), usize, *mut (), &mut RenderContext<'_>);

/// Runs a claimed job through its slice's type-erased entry point.
///
/// # Safety
///
/// `claim` must come from [`JobBoard::claim`] on a slice posted by
/// [`run_slice`], whose jobs are still borrowed.
unsafe fn invoke(claim: Claim, ctx: &mut RenderContext<'_>) {
    // SAFETY: `call` was made from a `CallJob` in `run_slice`.
    let call: CallJob = unsafe { mem::transmute::<*mut (), CallJob>(claim.task.call) };
    // SAFETY: the caller's contract, passed on.
    unsafe { call(claim.task.data, claim.index, claim.task.run, ctx) }
}

/// Runs job `index` of the `J`s at `data` with `run`.
///
/// # Safety
///
/// `data` must point to a live slice of `J` longer than `index` that no other
/// thread touches at `index`, and `run` must be a `fn(&mut J, &mut
/// RenderContext)` cast to a pointer.
unsafe fn call_job<J>(data: *mut (), index: usize, run: *mut (), ctx: &mut RenderContext<'_>) {
    // SAFETY: the caller's contract.
    unsafe {
        let run = mem::transmute::<*mut (), fn(&mut J, &mut RenderContext<'_>)>(run);
        run(&mut *data.cast::<J>().add(index), ctx);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        thread::ThreadId,
    };

    use noctum_core::{
        jobs::{Chain, ChainPlan, JobRunner, Needs},
        profiling::RenderContext,
    };

    use crate::pool::{PoolConfig, WorkerPool};

    /// Calls `step` with its index once per step.
    struct Calls<F> {
        index: usize,
        progress: u32,
        threads: Vec<ThreadId>,
        step: F,
    }

    impl<F: FnMut(usize) + Send> Chain for Calls<F> {
        fn progress(&self) -> u32 {
            self.progress
        }

        fn step(&mut self, _: &mut RenderContext<'_>) {
            (self.step)(self.index);
            self.threads.push(std::thread::current().id());
            self.progress += 1;
        }
    }

    fn calls<F: FnMut(usize) + Send + Clone>(count: usize, step: F) -> Vec<Calls<F>> {
        (0..count)
            .map(|index| Calls {
                index,
                progress: 0,
                threads: Vec::new(),
                step: step.clone(),
            })
            .collect()
    }

    /// Independent chains of `0` steps each.
    struct Independent(u32);

    impl ChainPlan for Independent {
        fn end(&self) -> u32 {
            self.0
        }

        fn needs(&self, _: usize, _: u32) -> Option<Needs> {
            None
        }
    }

    #[test]
    fn one_thread_runs_every_step_on_the_caller_and_starts_none() {
        let mut pool = WorkerPool::new(&PoolConfig::with_threads(1)).unwrap();
        assert_eq!(pool.threads(), 1);
        assert!(pool.reports().is_empty());
        let mut chains = calls(8, |_| {});
        pool.run_chains(
            &mut chains,
            &Independent(3),
            &mut RenderContext::unprofiled(),
        );
        for chain in &chains {
            assert_eq!(chain.threads, [std::thread::current().id(); 3]);
        }
    }

    #[test]
    fn every_step_runs_once_on_several_threads() {
        for threads in 2..=4 {
            let mut pool = WorkerPool::new(&PoolConfig::with_threads(threads)).unwrap();
            assert_eq!(pool.threads(), threads);
            assert_eq!(pool.reports().len(), threads - 1);
            let mut ctx = RenderContext::unprofiled();
            for len in [0, 1, 2, 3, 7, 64] {
                for _ in 0..50 {
                    let mut chains = calls(len, |_| {});
                    pool.run_chains(&mut chains, &Independent(5), &mut ctx);
                    assert!(chains.iter().all(|chain| chain.threads.len() == 5));
                }
            }
        }
    }

    #[test]
    fn a_panic_in_a_step_reaches_the_caller_and_the_pool_still_works() {
        static RAN: AtomicUsize = AtomicUsize::new(0);
        let mut pool = WorkerPool::new(&PoolConfig::with_threads(3)).unwrap();
        let mut ctx = RenderContext::unprofiled();
        for _ in 0..50 {
            let mut chains = calls(12, |index| assert_ne!(index, 5, "chain five fails"));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pool.run_chains(&mut chains, &Independent(4), &mut ctx);
            }));
            assert!(result.is_err());
            RAN.store(0, Ordering::Relaxed);
            let mut chains = calls(6, |_| {
                RAN.fetch_add(1, Ordering::Relaxed);
            });
            pool.run_chains(&mut chains, &Independent(4), &mut ctx);
            assert_eq!(RAN.load(Ordering::Relaxed), 24);
        }
    }

    #[test]
    fn step_time_is_counted_for_the_thread_that_ran_the_step() {
        for threads in [1, 3] {
            let mut pool = WorkerPool::new(&PoolConfig::with_threads(threads)).unwrap();
            let mut chains = calls(6, |_| {
                std::thread::sleep(std::time::Duration::from_millis(2));
            });
            pool.run_chains(
                &mut chains,
                &Independent(1),
                &mut RenderContext::unprofiled(),
            );
            let times: Vec<_> = (0..threads).map(|thread| pool.times(thread)).collect();
            let busy: u64 = times.iter().map(|t| t.busy_ns).sum();
            assert!(busy >= 12_000_000, "{times:?}");
            let round = times[0].busy_ns + times[0].wait_ns;
            assert!(
                times.iter().all(|t| t.busy_ns + t.wait_ns == round),
                "{times:?}"
            );
        }
    }
}
