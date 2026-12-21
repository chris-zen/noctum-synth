//! The pool under random load: random job counts and job times, spinning and
//! parking workers, more threads than cores. Every job must run exactly once
//! per slice, and the conductor must see every write when `run_jobs` returns.
//!
//! `NOCTUM_STRESS_ROUNDS` sets the slices per configuration (default 2000).
//! The ThreadSanitizer run in the Linux container uses this test.

use std::{
    hint::black_box,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

use synth_core::{jobs::JobRunner, profiling::RenderContext};
use synth_parallel::{PoolConfig, WorkerPool};

const MAX_JOBS_PER_SLICE: usize = 24;

#[test]
fn every_job_runs_once_under_random_load() {
    let rounds = rounds();
    for threads in [2, 3, 4, 6] {
        for spin in [
            Duration::ZERO,
            Duration::from_micros(5),
            Duration::from_micros(50),
        ] {
            let config = PoolConfig {
                spin,
                ..PoolConfig::with_threads(threads)
            };
            let mut pool = WorkerPool::new(&config).unwrap();
            let mut random = Random(0x9e37_79b9_7f4a_7c15 ^ (threads as u64) << 8);
            let mut jobs: Vec<Job> = (0..MAX_JOBS_PER_SLICE).map(|_| Job::default()).collect();
            let mut ctx = RenderContext::unprofiled();
            for round in 1..=rounds {
                let len = random.below(MAX_JOBS_PER_SLICE as u64 + 1) as usize;
                for job in &mut jobs[..len] {
                    job.work_ns = random.job_time();
                    job.token = random.next();
                    job.expected_runs += 1;
                }
                pool.run_jobs(&mut jobs[..len], Job::run, &mut ctx);
                for (index, job) in jobs.iter().enumerate() {
                    let context = format!(
                        "threads {threads}, spin {spin:?}, round {round}: job {index} of {len}"
                    );
                    assert_eq!(job.runs, job.expected_runs, "{context}");
                    assert_eq!(job.seen_token, job.token, "{context}");
                }
                // Now and then the conductor pauses, as between two periods,
                // so that spinning workers give up and park.
                if random.below(64) == 0 {
                    thread::sleep(Duration::from_micros(random.below(300)));
                }
            }
        }
    }
}

/// Many pools at once, so that the threads outnumber the cores and workers
/// are preempted in the middle of a slice.
#[test]
fn pools_on_busy_cores_still_finish_every_slice() {
    static TOTAL: AtomicU32 = AtomicU32::new(0);
    let cores = thread::available_parallelism().map_or(2, |n| n.get());
    let pools = cores.max(2);
    let rounds = rounds() / 4;
    thread::scope(|scope| {
        for seed in 0..pools {
            scope.spawn(move || {
                let mut pool = WorkerPool::new(&PoolConfig::with_threads(3)).unwrap();
                let mut random = Random(seed as u64 + 1);
                let mut counts = vec![0u32; MAX_JOBS_PER_SLICE];
                let mut ctx = RenderContext::unprofiled();
                for round in 1..=rounds {
                    pool.run_jobs(&mut counts, count_job, &mut ctx);
                    assert!(counts.iter().all(|&count| count == round));
                    if random.below(16) == 0 {
                        thread::yield_now();
                    }
                }
                TOTAL.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    assert_eq!(TOTAL.load(Ordering::Relaxed) as usize, pools);
}

#[derive(Default)]
struct Job {
    /// Busy time of the job, set by the conductor.
    work_ns: u64,
    /// Set by the conductor before the slice; the job copies it, so a job
    /// that sees stale data, or whose write the conductor does not see,
    /// fails the check.
    token: u64,
    seen_token: u64,
    runs: u32,
    expected_runs: u32,
}

impl Job {
    fn run(&mut self, _: &mut RenderContext<'_>) {
        self.runs += 1;
        self.seen_token = self.token;
        let start = Instant::now();
        while (start.elapsed().as_nanos() as u64) < self.work_ns {
            black_box(());
        }
    }
}

fn count_job(count: &mut u32, _: &mut RenderContext<'_>) {
    *count += 1;
}

fn rounds() -> u32 {
    std::env::var("NOCTUM_STRESS_ROUNDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(2000)
}

/// xorshift64*: enough randomness for job times, no dependency.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    /// Mostly short jobs, some long ones: 0 to 2 µs, or up to 60 µs.
    fn job_time(&mut self) -> u64 {
        if self.below(8) == 0 {
            self.below(60_000)
        } else {
            self.below(2_000)
        }
    }
}
