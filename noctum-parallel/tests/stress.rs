//! The pool under random load: random numbers of chains, steps and step times,
//! spinning and parking workers, more threads than cores. Every step must run
//! exactly once, after the steps it needs and seeing what they wrote, and the
//! conductor must see every write when `run_chains` returns.
//!
//! `NOCTUM_STRESS_ROUNDS` sets the rounds per configuration (default 2000).
//! The ThreadSanitizer run in the Linux container uses this test.

use std::{
    cell::UnsafeCell,
    hint::black_box,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

use noctum_core::{
    jobs::{Chain, ChainPlan, JobRunner, Needs},
    profiling::RenderContext,
};
use noctum_parallel::{PoolConfig, WorkerPool};

const MAX_CHAINS_PER_ROUND: usize = 12;
const MAX_STEPS: u32 = 6;

#[test]
fn every_step_runs_once_and_in_order_under_random_load() {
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
            for round in 1..=rounds {
                run_random_round(&mut pool, &mut random, true).unwrap_or_else(|error| {
                    panic!("threads {threads}, spin {spin:?}, round {round}: {error}")
                });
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
/// are preempted in the middle of a round.
#[test]
fn pools_on_busy_cores_still_finish_every_round() {
    static TOTAL: AtomicU32 = AtomicU32::new(0);
    let cores = thread::available_parallelism().map_or(2, |n| n.get());
    let pools = cores.max(2);
    let rounds = rounds() / 4;
    thread::scope(|scope| {
        for seed in 0..pools {
            scope.spawn(move || {
                let mut pool = WorkerPool::new(&PoolConfig::with_threads(3)).unwrap();
                let mut random = Random(seed as u64 + 1);
                for round in 1..=rounds {
                    run_random_round(&mut pool, &mut random, false)
                        .unwrap_or_else(|error| panic!("pool {seed}, round {round}: {error}"));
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

/// Runs voices and one follower of them all, with random work.
fn run_random_round(pool: &mut WorkerPool, random: &mut Random, work: bool) -> Result<(), String> {
    let voices = random.below(MAX_CHAINS_PER_ROUND as u64) as usize;
    let steps = 1 + random.below(u64::from(MAX_STEPS)) as u32;
    let token = random.next();
    let written: Vec<[Shared; MAX_STEPS as usize]> = (0..voices)
        .map(|_| std::array::from_fn(|_| Shared::default()))
        .collect();
    let mut chains: Vec<Steps<'_>> = (0..=voices)
        .map(|index| Steps {
            index,
            token,
            written: &written,
            work_ns: std::array::from_fn(|_| if work { random.step_time() } else { 0 }),
            progress: 0,
            seen: [0; MAX_STEPS as usize],
        })
        .collect();
    let plan = FollowTheVoices { voices, steps };
    pool.run_chains(&mut chains, &plan, &mut RenderContext::unprofiled());
    for (index, chain) in chains.iter().enumerate() {
        if chain.progress != steps {
            return Err(format!("chain {index} ends at {}/{steps}", chain.progress));
        }
    }
    // The follower saw every voice's write of each step.
    let expected = (0..voices as u64).fold(0u64, |sum, v| sum.wrapping_add(token ^ v));
    for (step, seen) in chains[voices].seen[..steps as usize].iter().enumerate() {
        if *seen != expected {
            return Err(format!("the follower missed a write of step {step}"));
        }
    }
    Ok(())
}

/// Plain memory one chain writes and another reads: only the order of the
/// steps keeps them apart, so ThreadSanitizer sees a missing one.
#[derive(Default)]
struct Shared(UnsafeCell<u64>);

// SAFETY: `FollowTheVoices` orders the write before the read.
unsafe impl Sync for Shared {}

struct Steps<'a> {
    index: usize,
    token: u64,
    written: &'a [[Shared; MAX_STEPS as usize]],
    /// Busy time of each step.
    work_ns: [u64; MAX_STEPS as usize],
    progress: u32,
    /// What the follower read at each step.
    seen: [u64; MAX_STEPS as usize],
}

impl Chain for Steps<'_> {
    fn progress(&self) -> u32 {
        self.progress
    }

    fn step(&mut self, _: &mut RenderContext<'_>) {
        let step = self.progress as usize;
        let start = Instant::now();
        while (start.elapsed().as_nanos() as u64) < self.work_ns[step] {
            black_box(());
        }
        if let Some(written) = self.written.get(self.index) {
            // SAFETY: only this step writes the cell, and its reader waits.
            unsafe { *written[step].0.get() = self.token ^ self.index as u64 };
        } else {
            self.seen[step] = self
                .written
                .iter()
                // SAFETY: every voice has finished this step.
                .fold(0, |sum, voice| {
                    sum.wrapping_add(unsafe { *voice[step].0.get() })
                });
        }
        self.progress += 1;
    }
}

struct FollowTheVoices {
    voices: usize,
    steps: u32,
}

impl ChainPlan for FollowTheVoices {
    fn end(&self) -> u32 {
        self.steps
    }

    fn needs(&self, chain: usize, progress: u32) -> Option<Needs> {
        (chain == self.voices).then_some(Needs {
            chains: 0..self.voices,
            progress: progress + 1,
        })
    }
}

fn rounds() -> u32 {
    std::env::var("NOCTUM_STRESS_ROUNDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(2000)
}

/// xorshift64*: enough randomness for step times, no dependency.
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

    /// Mostly short steps, some long ones: 0 to 2 µs, or up to 60 µs.
    fn step_time(&mut self) -> u64 {
        if self.below(8) == 0 {
            self.below(60_000)
        } else {
            self.below(2_000)
        }
    }
}
