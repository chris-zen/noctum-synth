//! Times the worst-case patch (`rev2::stress`) rendered by one thread and by
//! a `synth-parallel` pool of several, period by period, and checks that
//! every thread count renders the same samples.
//!
//! The serial row is the engine's own `process_interleaved`; the others go
//! through `ParallelEngine`. Timings on a shared or virtual machine are only
//! relative to each other.

use std::{
    hint::black_box,
    ops::DerefMut,
    time::{Duration, Instant},
};

use clap::Parser;

use synth_core::{
    VOICE_PACKS,
    dsp::{FilterOversampling, FilterType, effects::ReverbAlgorithm},
};
use synth_parallel::{ParallelEngine, PoolConfig};
use synth_prophet::rev2::{
    SynthEngineWithMemory,
    stress::{Torture, TortureMode},
};

type Engine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 2>;

const SAMPLE_RATE: f32 = 48_000.0;
const WARM_UP_PERIODS: u32 = 40;

#[derive(Parser)]
#[command(about = "Torture patch timing: serial against a worker pool of each thread count")]
struct Args {
    /// Thread counts to time besides the serial render (the caller included).
    #[arg(long, value_delimiter = ',', default_value = "1,2,3,4")]
    threads: Vec<usize>,
    /// Segment cap in frames.
    #[arg(long, default_value_t = 128)]
    segment: usize,
    /// Frames per period.
    #[arg(long, default_value_t = 512)]
    period: usize,
    /// Timed periods per case.
    #[arg(long, default_value_t = 600)]
    periods: u32,
    /// Layer modes: stack, normal, split.
    #[arg(long, value_delimiter = ',', default_value = "stack,normal,split")]
    modes: Vec<String>,
    /// Filter oversampling values: off, x2, x4.
    #[arg(long, value_delimiter = ',', default_value = "off,x2,x4")]
    oversampling: Vec<String>,
    /// Microseconds a waiting thread spins before it parks.
    #[arg(long, default_value_t = 50)]
    spin_us: u64,
    /// Filter model by name, as `FilterType::name` spells it with dashes
    /// (`analog-ota-lite`); the build's costliest by default.
    #[arg(long)]
    filter: Option<String>,
    /// Reverb algorithm by name (`schroeder`); the build's costliest by
    /// default.
    #[arg(long)]
    reverb: Option<String>,
    /// Pin worker i to core `first_worker_cpu + i` (Linux).
    #[arg(long)]
    first_worker_cpu: Option<usize>,
}

fn main() {
    let args = Args::parse();
    let budget = Duration::from_secs_f64(args.period as f64 / f64::from(SAMPLE_RATE));
    let mut torture = Torture::for_build();
    if let Some(name) = &args.filter {
        torture = torture.with_filter(
            FilterType::ALL
                .into_iter()
                .find(|filter| dashed(filter.name()) == *name)
                .unwrap_or_else(|| panic!("unknown filter {name}")),
        );
    }
    if let Some(name) = &args.reverb {
        torture.reverb = ReverbAlgorithm::ALL
            .into_iter()
            .find(|reverb| dashed(reverb.name()) == *name)
            .unwrap_or_else(|| panic!("unknown reverb {name}"));
    }
    println!(
        "parallel_torture filter={} reverb={} voice_packs={VOICE_PACKS} period={} budget_us={:.0} segment={} periods={} cores={}",
        torture.filter.name(),
        torture.reverb.name(),
        args.period,
        budget.as_secs_f64() * 1e6,
        args.segment,
        args.periods,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
    );
    for mode in &args.modes {
        for oversampling in &args.oversampling {
            let case = torture
                .with_mode(parse_mode(mode))
                .with_oversampling(parse_oversampling(oversampling));
            let serial = run(&args, &case, None);
            report(
                &format!("{mode}-os-{oversampling}"),
                "serial",
                &serial,
                &serial,
                budget,
            );
            for &threads in &args.threads {
                let parallel = run(&args, &case, Some(threads));
                report(
                    &format!("{mode}-os-{oversampling}"),
                    &format!("threads={threads}"),
                    &parallel,
                    &serial,
                    budget,
                );
            }
        }
    }
}

struct Timing {
    /// Nanoseconds of each timed period.
    periods: Vec<u64>,
    /// Hash of every rendered sample, warm-up included.
    hash: u64,
}

impl Timing {
    fn average(&self) -> u64 {
        self.periods.iter().sum::<u64>() / self.periods.len().max(1) as u64
    }

    fn quantile(&self, percent: usize) -> u64 {
        let mut sorted = self.periods.clone();
        sorted.sort_unstable();
        sorted
            .get((sorted.len().saturating_sub(1)) * percent / 100)
            .copied()
            .unwrap_or(0)
    }
}

/// Renders the case with the engine alone (`None`) or a pool of `threads`.
fn run(args: &Args, torture: &Torture, threads: Option<usize>) -> Timing {
    let mut engine = Engine::new_with_effects_memory(SAMPLE_RATE, vec![0.0; 48_000 * 4]).unwrap();
    engine.set_segment_frames(args.segment);
    let config = PoolConfig {
        threads: threads.unwrap_or(1),
        spin: Duration::from_micros(args.spin_us),
        worker_cpus: args
            .first_worker_cpu
            .map(|first| (0..8).map(|index| first + index).collect())
            .unwrap_or_default(),
        realtime_priority: None,
    };
    let mut engine = ParallelEngine::new(engine, &config).expect("start the worker pool");
    // The serial row calls the engine itself, through the deref.
    let render = |engine: &mut ParallelEngine<Engine>, output: &mut [f32]| match threads {
        None => engine.deref_mut().process_interleaved(output, 2),
        Some(_) => engine.process_interleaved(output, 2),
    };
    let mut output = vec![0.0f32; args.period * 2];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |output: &[f32]| {
        for sample in output {
            hash = (hash ^ u64::from(sample.to_bits())).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    engine.apply_patch_owned(torture.patch());
    for _ in 0..8 {
        render(&mut engine, &mut output);
        add(&output);
    }
    torture.setup(|message| engine.handle_control(message));
    let mut periods = Vec::with_capacity(args.periods as usize);
    for period in 0..WARM_UP_PERIODS + args.periods {
        if period != 0 && period % Torture::REAPPLY_PERIODS == 0 {
            engine.apply_patch_owned(torture.patch());
        }
        torture.motion(period, |message| engine.handle_control(message));
        let start = Instant::now();
        render(&mut engine, &mut output);
        let elapsed = start.elapsed();
        black_box(output[0]);
        add(&output);
        if period >= WARM_UP_PERIODS {
            periods.push(elapsed.as_nanos() as u64);
        }
    }
    Timing { periods, hash }
}

fn report(case: &str, label: &str, timing: &Timing, serial: &Timing, budget: Duration) {
    let average = timing.average();
    println!(
        "case={case} {label} avg_us={:.0} p95_us={:.0} max_us={:.0} budget_permille={} speedup={:.2} identical={}",
        average as f64 / 1e3,
        timing.quantile(95) as f64 / 1e3,
        timing.quantile(100) as f64 / 1e3,
        average * 1000 / budget.as_nanos() as u64,
        serial.average() as f64 / average.max(1) as f64,
        timing.hash == serial.hash,
    );
}

fn dashed(name: &str) -> String {
    name.to_ascii_lowercase().replace(' ', "-")
}

fn parse_mode(text: &str) -> TortureMode {
    match text {
        "stack" => TortureMode::Stack,
        "normal" => TortureMode::Normal,
        "split" => TortureMode::Split,
        other => panic!("unknown layer mode {other}: stack, normal or split"),
    }
}

fn parse_oversampling(text: &str) -> FilterOversampling {
    match text {
        "off" => FilterOversampling::Off,
        "x2" => FilterOversampling::X2,
        "x4" => FilterOversampling::X4,
        other => panic!("unknown oversampling {other}: off, x2 or x4"),
    }
}
