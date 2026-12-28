//! How many threads render the audio, and where they run.
//!
//! The *conductor* is the audio thread: it applies the control messages, plans
//! the period, renders jobs of its own and writes to the sound card, on the
//! audio core (see [`crate::realtime`]). The other rendering threads are
//! `noctum-parallel` workers at the same priority, each on a core of its own:
//! first the cores that are neither the conductor's nor the I/O core, and the
//! I/O core last, so that it renders only when every core is asked for.
//!
//! `NOCTUM_AUDIO_THREADS` says how many threads render; 1 renders on the
//! conductor alone.

use noctum_parallel::{PoolConfig, Setup, WorkerPool};

use crate::realtime;

/// Rendering threads when `NOCTUM_AUDIO_THREADS` does not say. Only the
/// Orange Pi Zero 2W build has been measured with more than one.
pub const DEFAULT_THREADS: usize = if cfg!(feature = "perf-opizero2w") {
    3
} else {
    1
};

/// The thread count `text` asks for, or the default.
pub fn parse_threads(text: Option<&str>) -> usize {
    match text.map(str::trim) {
        None | Some("") => DEFAULT_THREADS,
        Some(text) => match text.parse() {
            Ok(threads @ 1..) => threads,
            _ => {
                eprintln!(
                    "noctum: {text} is not a number of audio threads; using {DEFAULT_THREADS}"
                );
                DEFAULT_THREADS
            }
        },
    }
}

pub fn threads_from_env() -> usize {
    parse_threads(std::env::var("NOCTUM_AUDIO_THREADS").ok().as_deref())
}

/// The cores of the workers, worker 0 first.
pub fn worker_cpus(
    conductor: usize,
    io: Option<usize>,
    cores: usize,
    threads: usize,
) -> Vec<usize> {
    let others = (0..cores).filter(|&cpu| cpu != conductor && Some(cpu) != io);
    let last = io.filter(|&cpu| cpu != conductor && cpu < cores);
    others.chain(last).take(threads.saturating_sub(1)).collect()
}

/// Puts the calling thread on the audio core with its real-time priority and
/// returns the pool that renders with it. Call it from the conductor.
pub fn enter_conductor(threads: usize) -> PoolConfig {
    let audio = realtime::cpu_from_env("NOCTUM_AUDIO_CPU", realtime::DEFAULT_AUDIO_CPU);
    let io = realtime::cpu_from_env("NOCTUM_IO_CPU", realtime::DEFAULT_IO_CPU);
    realtime::pin_current_thread(audio, "audio thread");
    realtime::make_audio_thread_realtime();
    let cores = realtime::cores();
    // A worker without a core of its own would wait behind the conductor, so
    // there are only as many as there are cores to give them.
    let worker_cpus = match audio {
        Some(audio) if audio < cores => worker_cpus(audio, io, cores, threads),
        _ => Vec::new(),
    };
    if worker_cpus.len() + 1 < threads {
        eprintln!(
            "noctum: {} audio threads instead of {threads}: no core for the others",
            worker_cpus.len() + 1
        );
    }
    PoolConfig {
        threads: worker_cpus.len() + 1,
        worker_cpus,
        realtime_priority: Some(realtime::AUDIO_PRIORITY),
        ..PoolConfig::default()
    }
}

/// Says in the log what became of the workers.
pub fn report(pool: &WorkerPool) {
    eprintln!("noctum: {} audio threads", pool.threads());
    for worker in pool.reports() {
        for (what, refused) in [
            ("core", describe(&worker.cpu)),
            ("priority", describe(&worker.realtime_priority)),
        ] {
            eprintln!("noctum: audio worker {} {what} {refused}", worker.index);
        }
    }
}

fn describe<T: std::fmt::Display>(setup: &Setup<T>) -> String {
    match setup {
        Setup::NotRequested => "not set".into(),
        Setup::Applied(value) => value.to_string(),
        Setup::Refused(value, error) => format!("{value} refused: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_io_core_renders_only_when_every_core_is_asked_for() {
        assert!(worker_cpus(1, Some(0), 4, 1).is_empty());
        assert_eq!(worker_cpus(1, Some(0), 4, 2), [2]);
        assert_eq!(worker_cpus(1, Some(0), 4, 3), [2, 3]);
        assert_eq!(worker_cpus(1, Some(0), 4, 4), [2, 3, 0]);
        assert_eq!(worker_cpus(1, Some(0), 4, 9), [2, 3, 0]);
        assert_eq!(worker_cpus(1, Some(0), 2, 4), [0]);
        assert_eq!(worker_cpus(1, None, 4, 3), [0, 2]);
    }

    #[test]
    fn the_variable_says_how_many_threads_render() {
        assert_eq!(parse_threads(None), DEFAULT_THREADS);
        assert_eq!(parse_threads(Some(" 4 ")), 4);
        assert_eq!(parse_threads(Some("0")), DEFAULT_THREADS);
        assert_eq!(parse_threads(Some("many")), DEFAULT_THREADS);
    }
}
