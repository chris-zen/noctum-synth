//! The worker pool: threads that wait at the job board and run the jobs the
//! conductor (the thread that owns the pool) posts there.

use std::{
    any::Any,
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

use synth_core::{jobs::JobRunner, profiling::RenderContext};

use crate::{
    board::{Claim, JobBoard, MAX_JOBS, RawTask},
    thread_setup::WorkerReport,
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
    /// keeps a hand-over between segments to a few hundred nanoseconds;
    /// parking costs a wake-up of tens of microseconds, but frees the core and
    /// keeps it cool between periods.
    pub spin: Duration,
    /// The core of each worker, in order (worker 0 first). A worker past the
    /// end of the list is not pinned.
    pub worker_cpus: Vec<usize>,
    /// `SCHED_FIFO` priority of the workers; `None` leaves them at normal
    /// priority. Give them the conductor's: a worker that a busier thread can
    /// preempt holds up every segment.
    pub realtime_priority: Option<i32>,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            threads: 1,
            spin: DEFAULT_SPIN,
            worker_cpus: Vec::new(),
            realtime_priority: None,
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
    /// Time spent running jobs.
    pub busy_ns: u64,
    /// Time of the slices this thread did not spend running jobs: waiting for
    /// a job to take, or for the other threads to finish theirs.
    pub wait_ns: u64,
}

/// Runs slices of jobs on the calling thread (the conductor) and
/// `threads - 1` workers.
///
/// [`JobRunner::run_jobs`] posts the slice, takes jobs itself until none is
/// left, and waits for the workers' jobs to finish: it returns only when
/// every job has run, even when one panics (the panic is then raised on the
/// conductor). It allocates nothing and takes no lock: a few atomic
/// operations per job, and one `unpark` per worker when workers sleep.
pub struct WorkerPool {
    board: Arc<JobBoard>,
    threads: Vec<Thread>,
    handles: Vec<JoinHandle<()>>,
    reports: Vec<WorkerReport>,
    spin: Duration,
    /// Job time of each thread, the conductor first.
    busy: Arc<[AtomicU64]>,
    /// Time from posting each slice to its last job, summed.
    slice_ns: u64,
}

impl WorkerPool {
    /// Starts the workers and waits until each has applied its affinity and
    /// priority (see [`Self::reports`]).
    pub fn new(config: &PoolConfig) -> io::Result<Self> {
        let workers = config.threads.saturating_sub(1);
        let board = Arc::new(JobBoard::new());
        let busy: Arc<[AtomicU64]> = (0..=workers).map(|_| AtomicU64::new(0)).collect();
        let (report_tx, report_rx) = mpsc::channel();
        let mut handles = Vec::with_capacity(workers);
        for index in 0..workers {
            let worker_board = board.clone();
            let report_tx = report_tx.clone();
            let cpu = config.worker_cpus.get(index).copied();
            let priority = config.realtime_priority;
            let spin = config.spin;
            let worker_busy = busy.clone();
            let spawned = thread::Builder::new()
                .name(format!("synth-worker-{index}"))
                .spawn(move || {
                    let report = WorkerReport::apply(index, cpu, priority);
                    // The pool waits for every report; a pool that failed to
                    // start has dropped the receiver, and the worker leaves at
                    // the shutdown that follows.
                    let _ = report_tx.send(report);
                    work(&worker_board, spin, &worker_busy[index + 1]);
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
            threads,
            handles,
            reports,
            spin: config.spin,
            busy,
            slice_ns: 0,
        })
    }

    /// Threads that render, the conductor included.
    pub fn threads(&self) -> usize {
        self.handles.len() + 1
    }

    /// The job and waiting time of thread `thread` (0 is the conductor, then
    /// worker 0 and so on) since the pool started.
    pub fn times(&self, thread: usize) -> ThreadTimes {
        let busy_ns = self
            .busy
            .get(thread)
            .map_or(0, |b| b.load(Ordering::Relaxed));
        ThreadTimes {
            busy_ns,
            wait_ns: self.slice_ns.saturating_sub(busy_ns),
        }
    }

    /// How each worker's affinity and priority were set, worker 0 first.
    pub fn reports(&self) -> &[WorkerReport] {
        &self.reports
    }

    /// Posts `jobs` (at most [`MAX_JOBS`]), runs what the conductor can
    /// claim, and waits for the rest.
    fn run_slice<J: Send>(
        &mut self,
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
        let started = Instant::now();
        let epoch = self.board.publish(task, &self.threads);
        let mut panic: Option<Box<dyn Any + Send>> = None;
        while let Some(claim) = self.board.claim(epoch) {
            // The jobs must all finish before this frame (which borrows them)
            // unwinds, so a panic waits for the others.
            // SAFETY: the claim gives this thread job `claim.index` of the
            // slice posted above, alone.
            let job_started = Instant::now();
            let result = panic::catch_unwind(AssertUnwindSafe(|| unsafe { invoke(claim, ctx) }));
            add_elapsed(&self.busy[0], job_started);
            self.board.complete();
            if let Err(payload) = result {
                panic.get_or_insert(payload);
            }
        }
        self.board.wait_done(self.spin);
        self.slice_ns += elapsed_ns(started);
        if let Some(payload) = panic {
            panic::resume_unwind(payload);
        }
        if self.board.take_panic() {
            panic!("a job panicked on a worker thread");
        }
    }
}

impl JobRunner for WorkerPool {
    fn run_jobs<J: Send>(
        &mut self,
        jobs: &mut [J],
        run: fn(&mut J, &mut RenderContext<'_>),
        ctx: &mut RenderContext<'_>,
    ) {
        if self.handles.is_empty() || jobs.len() <= 1 {
            // Exactly the serial runner: no other thread is involved.
            let started = Instant::now();
            for job in jobs {
                run(job, ctx);
            }
            let ns = elapsed_ns(started);
            self.busy[0].fetch_add(ns, Ordering::Relaxed);
            self.slice_ns += ns;
            return;
        }
        for slice in jobs.chunks_mut(MAX_JOBS) {
            self.run_slice(slice, run, ctx);
        }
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
fn work(board: &JobBoard, spin: Duration, busy: &AtomicU64) {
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
            let started = Instant::now();
            let result =
                panic::catch_unwind(AssertUnwindSafe(|| unsafe { invoke(claim, &mut ctx) }));
            if result.is_err() {
                board.report_panic();
            }
            // Before `complete`, which publishes it to the conductor.
            add_elapsed(busy, started);
            board.complete();
        }
    }
}

fn elapsed_ns(started: Instant) -> u64 {
    started.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
}

fn add_elapsed(total: &AtomicU64, started: Instant) {
    total.fetch_add(elapsed_ns(started), Ordering::Relaxed);
}

type CallJob = unsafe fn(*mut (), usize, *mut (), &mut RenderContext<'_>);

/// Runs a claimed job through its slice's type-erased entry point.
///
/// # Safety
///
/// `claim` must come from [`JobBoard::claim`] on a slice posted by
/// [`WorkerPool::run_slice`], whose jobs are still borrowed.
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

    use synth_core::{jobs::JobRunner, profiling::RenderContext};

    use crate::pool::{PoolConfig, WorkerPool};

    #[test]
    fn one_thread_runs_every_job_on_the_caller_and_starts_none() {
        let mut pool = WorkerPool::new(&PoolConfig::with_threads(1)).unwrap();
        assert_eq!(pool.threads(), 1);
        assert!(pool.reports().is_empty());
        let mut jobs: Vec<(usize, Option<ThreadId>)> = (0..8).map(|index| (index, None)).collect();
        let mut ctx = RenderContext::unprofiled();
        pool.run_jobs(&mut jobs, record_thread, &mut ctx);
        for (_, thread) in &jobs {
            assert_eq!(*thread, Some(std::thread::current().id()));
        }
    }

    #[test]
    fn every_job_runs_once_on_several_threads() {
        for threads in 2..=4 {
            let mut pool = WorkerPool::new(&PoolConfig::with_threads(threads)).unwrap();
            assert_eq!(pool.threads(), threads);
            assert_eq!(pool.reports().len(), threads - 1);
            let mut ctx = RenderContext::unprofiled();
            for len in [0, 1, 2, 3, 7, 64] {
                let mut jobs = vec![0u32; len];
                for _ in 0..50 {
                    pool.run_jobs(&mut jobs, |job, _| *job += 1, &mut ctx);
                }
                assert!(jobs.iter().all(|&count| count == 50));
            }
        }
    }

    #[test]
    fn a_panic_in_a_job_reaches_the_caller_after_every_job_ran() {
        static RAN: AtomicUsize = AtomicUsize::new(0);
        let mut pool = WorkerPool::new(&PoolConfig::with_threads(3)).unwrap();
        let mut jobs: Vec<usize> = (0..12).collect();
        let mut ctx = RenderContext::unprofiled();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.run_jobs(
                &mut jobs,
                |job, _| {
                    RAN.fetch_add(1, Ordering::Relaxed);
                    assert_ne!(*job, 5, "job five fails");
                },
                &mut ctx,
            );
        }));
        assert!(result.is_err());
        assert_eq!(RAN.load(Ordering::Relaxed), 12);
        // The pool still works afterwards.
        let mut counts = vec![0u32; 6];
        pool.run_jobs(&mut counts, |job, _| *job += 1, &mut ctx);
        assert_eq!(counts, [1; 6]);
    }

    #[test]
    fn a_zero_spin_parks_and_still_wakes() {
        let config = PoolConfig {
            spin: std::time::Duration::ZERO,
            ..PoolConfig::with_threads(4)
        };
        let mut pool = WorkerPool::new(&config).unwrap();
        let mut ctx = RenderContext::unprofiled();
        let mut jobs = vec![0u32; 9];
        for _ in 0..500 {
            pool.run_jobs(&mut jobs, |job, _| *job += 1, &mut ctx);
        }
        assert!(jobs.iter().all(|&count| count == 500));
    }

    #[test]
    fn job_time_is_counted_for_the_thread_that_ran_the_job() {
        for threads in [1, 3] {
            let mut pool = WorkerPool::new(&PoolConfig::with_threads(threads)).unwrap();
            let mut ctx = RenderContext::unprofiled();
            let mut jobs = vec![0u32; 6];
            pool.run_jobs(
                &mut jobs,
                |_, _| std::thread::sleep(std::time::Duration::from_millis(2)),
                &mut ctx,
            );
            let times: Vec<_> = (0..threads).map(|thread| pool.times(thread)).collect();
            let busy: u64 = times.iter().map(|t| t.busy_ns).sum();
            assert!(busy >= 12_000_000, "{times:?}");
            let slice = times[0].busy_ns + times[0].wait_ns;
            assert!(
                times.iter().all(|t| t.busy_ns + t.wait_ns == slice),
                "{times:?}"
            );
        }
    }

    fn record_thread(job: &mut (usize, Option<std::thread::ThreadId>), _: &mut RenderContext<'_>) {
        job.1 = Some(std::thread::current().id());
    }
}
