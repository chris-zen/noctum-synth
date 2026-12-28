//! Times Selkie's render with every voice sounding, on as many threads as
//! `--threads` says, set up as the synth sets them up.
//!
//! ```text
//! bench-selkie [--threads N]      (default: NOCTUM_AUDIO_THREADS)
//! ```
//!
//! For each factory patch: the mean and the worst time of a period, in percent
//! of the time the period lasts, and a check sum of the output, which is the
//! same with any number of threads.

use std::{env, time::Instant};

use noctum::audio_threads;
use noctum_core::{jobs::PhasedEngine, sequencer::PatternBank};
use noctum_parallel::WorkerPool;
use noctum_selkie::{FACTORY_PATCHES, ParamId, SynthEngine, VOICES, delay_memory_len};

const SAMPLE_RATE: f32 = 48_000.0;
const FRAMES: usize = 512;
const PERIODS: usize = 400;

fn main() {
    let mut args = env::args().skip(1);
    let threads = match (args.next().as_deref(), args.next()) {
        (None, _) => audio_threads::threads_from_env(),
        (Some("--threads"), count) => audio_threads::parse_threads(count.as_deref()),
        _ => {
            eprintln!("usage: bench-selkie [--threads N]");
            std::process::exit(2);
        }
    };
    let config = audio_threads::enter_conductor(threads);
    let mut pool = WorkerPool::new(&config).expect("audio worker threads start");
    audio_threads::report(&pool);

    let budget = FRAMES as f64 / f64::from(SAMPLE_RATE);
    println!("{VOICES} voices, {FRAMES} frames a period");
    println!("{:<32} {:>7} {:>7}  output", "patch", "mean %", "max %");
    let mut memory = vec![0.0; delay_memory_len(SAMPLE_RATE)];
    let mut buffer = vec![0.0; 2 * FRAMES];
    for factory in &FACTORY_PATCHES {
        let mut engine =
            SynthEngine::<_, Box<PatternBank>>::with_patterns(SAMPLE_RATE, memory.as_mut_slice())
                .expect("Selkie engine");
        let mut patch = factory.patch;
        patch.set_param(ParamId::PlayMode, 1.0);
        patch.set_param(ParamId::ArpEnabled, 0.0);
        engine.apply_patch(&patch);
        for voice in 0..VOICES as u8 {
            engine.note_on(36 + 3 * voice, 0.8);
        }
        let (mut total, mut worst, mut sum) = (0.0, 0.0_f64, 0_u64);
        for _ in 0..PERIODS {
            let start = Instant::now();
            engine.process_interleaved_with_jobs(&mut buffer, 2, &mut pool);
            let spent = start.elapsed().as_secs_f64();
            total += spent;
            worst = worst.max(spent);
            for sample in &buffer {
                sum = sum.rotate_left(1) ^ u64::from(sample.to_bits());
            }
        }
        println!(
            "{:<32} {:>7.1} {:>7.1}  {sum:016x}",
            factory.path,
            100.0 * total / PERIODS as f64 / budget,
            100.0 * worst / budget,
        );
    }
}
