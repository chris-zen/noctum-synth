use std::env;
use std::hint::black_box;
use std::io::{self, Write};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use noctum_core::dsp::FilterOversampling;
use noctum_core::{VOICE_PACKS, profiling::RenderStage};
use noctum_hesper::instrument::{SynthEngineWithMemory, stress::Torture};
use noctum_parallel::{ParallelEngine, PoolConfig, ThreadTimes};

use crate::{
    audio_threads,
    profiling::{AudioProfiler, Snapshot},
};

pub const SAMPLE_RATE_HZ: f32 = 48_000.0;
pub const DEFAULT_PERIOD_FRAMES: u32 = 512;
pub const EFFECTS_SAMPLES: usize = 48_000 * 4;

pub const RPI_VOICE_PACKS: usize = VOICE_PACKS;
pub const RPI_LAYERS: usize = 2;

/// Daisy bench uses 32-frame blocks; keep roughly the same rendered-sample budget.
const REFERENCE_BLOCK_FRAMES: u32 = 32;
const REFERENCE_WARMUP_BLOCKS: usize = 128;
const REFERENCE_MEASURED_BLOCKS: usize = 512;
const REFERENCE_PROFILED_BLOCKS: usize = 256;

pub type BenchCore = SynthEngineWithMemory<Vec<f32>, RPI_VOICE_PACKS, RPI_LAYERS>;
/// The engine as the audio loop renders it, on the threads [`init`] set up.
/// Its profiled render stays on the calling thread: stage times are the work
/// of the whole engine, not the time of a period.
pub type BenchEngine = ParallelEngine<BenchCore>;

static POOL: OnceLock<PoolConfig> = OnceLock::new();

/// Pause after every rendered block, in place of the audio loop's wait for the
/// sound card: the workers go to sleep and are woken again, and a core that
/// renders in real time is not held for the whole run. Not timed.
const DEFAULT_GAP_US: u64 = 1_000;

fn idle_gap() {
    static GAP: OnceLock<Duration> = OnceLock::new();
    let gap = *GAP.get_or_init(|| {
        Duration::from_micros(
            env::var("NOCTUM_BENCH_GAP_US")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(DEFAULT_GAP_US),
        )
    });
    thread::sleep(gap);
}

/// Sets the calling thread up as the audio thread and takes `--threads N` (or
/// `NOCTUM_AUDIO_THREADS`) out of the arguments, which are returned without
/// the program's name. Call it first.
pub fn init() -> Vec<String> {
    let mut arguments = Vec::new();
    let mut threads = None;
    let mut given = env::args().skip(1);
    while let Some(argument) = given.next() {
        if argument == "--threads" {
            threads = Some(given.next().expect("--threads needs a number"));
        } else if let Some(value) = argument.strip_prefix("--threads=") {
            threads = Some(value.to_owned());
        } else {
            arguments.push(argument);
        }
    }
    let threads = threads.map_or_else(audio_threads::threads_from_env, |text| {
        audio_threads::parse_threads(Some(&text))
    });
    let pool = audio_threads::enter_conductor(threads);
    println!(
        "audio threads={} worker_cpus={:?}",
        pool.threads, pool.worker_cpus
    );
    POOL.set(pool).expect("init is called once");
    arguments
}

pub fn period_frames() -> u32 {
    env::var("NOCTUM_PERIOD_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_PERIOD_FRAMES)
        .max(1)
}

pub fn budget_ns(period_frames: u32) -> u32 {
    ((u64::from(period_frames) * 1_000_000_000) / 48_000).min(u64::from(u32::MAX)) as u32
}

pub fn budget_permille(ns: u32, budget_ns: u32) -> u32 {
    ((u64::from(ns) * 1_000) / u64::from(budget_ns.max(1))) as u32
}

fn scaled_blocks(reference: usize, period_frames: u32, floor: usize) -> usize {
    let scaled = (reference as u64 * u64::from(REFERENCE_BLOCK_FRAMES)
        / u64::from(period_frames.max(1))) as usize;
    scaled.max(floor)
}

pub fn warmup_blocks(period_frames: u32) -> usize {
    env::var("NOCTUM_BENCH_WARMUP_BLOCKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| scaled_blocks(REFERENCE_WARMUP_BLOCKS, period_frames, 4))
}

pub fn measured_blocks(period_frames: u32) -> usize {
    env::var("NOCTUM_BENCH_MEASURED_BLOCKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| scaled_blocks(REFERENCE_MEASURED_BLOCKS, period_frames, 8))
}

pub fn profiled_blocks(period_frames: u32) -> usize {
    env::var("NOCTUM_BENCH_PROFILED_BLOCKS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| scaled_blocks(REFERENCE_PROFILED_BLOCKS, period_frames, 8))
}

pub fn new_engine() -> BenchEngine {
    let effects_memory = vec![0.0f32; EFFECTS_SAMPLES];
    let mut engine = BenchCore::new_with_effects_memory(SAMPLE_RATE_HZ, effects_memory)
        .expect("benchmark effects-memory layout is valid");
    if let Some(frames) = slice_frames_from_env() {
        engine.set_slice_frames(frames);
    }
    let pool = POOL.get().cloned().unwrap_or_default();
    ParallelEngine::new(engine, &pool).expect("audio worker threads start")
}

/// `NOCTUM_BENCH_SLICE_FRAMES`: the slice cap of the parallel render, to compare
/// with the engine's default.
fn slice_frames_from_env() -> Option<usize> {
    env::var("NOCTUM_BENCH_SLICE_FRAMES").ok()?.parse().ok()
}

pub fn output_buffer(period_frames: u32) -> Vec<f32> {
    vec![0.0f32; period_frames as usize * 2]
}

#[derive(Clone)]
pub struct RawTiming {
    samples: Vec<u32>,
    total: u64,
    maximum: u32,
    overruns: u32,
    budget_ns: u32,
    threads: Vec<ThreadLoad>,
}

/// What one rendering thread did per block, the conductor first.
#[derive(Clone, Copy, Default)]
pub struct ThreadLoad {
    busy: u64,
    busy_max: u64,
    wait: u64,
    blocks: u64,
}

impl RawTiming {
    pub fn new(budget_ns: u32) -> Self {
        Self {
            samples: Vec::new(),
            total: 0,
            maximum: 0,
            overruns: 0,
            budget_ns,
            threads: Vec::new(),
        }
    }

    /// Times a render of `engine` into `output`, with `drive` before it counted
    /// in the time, and adds what each thread did to the per-thread figures.
    pub fn render(
        &mut self,
        engine: &mut BenchEngine,
        output: &mut [f32],
        drive: impl FnOnce(&mut BenchEngine),
    ) {
        let count = engine.pool().threads();
        self.threads.resize(count, ThreadLoad::default());
        let before: [ThreadTimes; 8] = std::array::from_fn(|i| engine.pool().times(i));
        let started = Instant::now();
        drive(engine);
        engine.process_interleaved(output, 2);
        self.observe(elapsed_ns(started));
        black_box(output[0]);
        for (index, load) in self.threads.iter_mut().enumerate().take(before.len()) {
            let after = engine.pool().times(index);
            let busy = after.busy_ns - before[index].busy_ns;
            load.busy += busy;
            load.busy_max = load.busy_max.max(busy);
            load.wait += after.wait_ns - before[index].wait_ns;
            load.blocks += 1;
        }
        idle_gap();
    }

    pub fn observe(&mut self, ns: u32) {
        self.samples.push(ns);
        self.total += u64::from(ns);
        self.maximum = self.maximum.max(ns);
        self.overruns += u32::from(ns > self.budget_ns);
    }

    pub fn average(&self) -> u32 {
        (self.total / u64::from(self.samples.len().max(1) as u32)) as u32
    }

    pub fn maximum(&self) -> u32 {
        self.maximum
    }

    pub fn overruns(&self) -> u32 {
        self.overruns
    }

    pub fn blocks(&self) -> u32 {
        self.samples.len() as u32
    }

    pub fn quantile(&self, percentile: u32) -> u32 {
        if self.samples.is_empty() {
            return 0;
        }
        let mut sorted = self.samples.clone();
        sorted.sort_unstable();
        let rank = ((u64::from(percentile) * sorted.len() as u64 + 99) / 100)
            .saturating_sub(1)
            .min(sorted.len() as u64 - 1) as usize;
        sorted[rank]
    }
}

pub fn elapsed_ns(started: Instant) -> u32 {
    started.elapsed().as_nanos().min(u128::from(u32::MAX)) as u32
}

pub fn measure_uninstrumented(
    engine: &mut BenchEngine,
    output: &mut [f32],
    blocks: usize,
    budget_ns: u32,
) -> RawTiming {
    measure_driven(engine, output, blocks, budget_ns, |_| {})
}

pub fn measure_profiled(
    engine: &mut BenchEngine,
    output: &mut [f32],
    blocks: usize,
    budget_ns: u32,
) -> Snapshot {
    measure_profiled_driven(engine, output, blocks, budget_ns, |_| {})
}

/// Like [`measure_uninstrumented`], with `drive` run before every block and
/// counted in its time, as the control traffic of the real audio loop is.
pub fn measure_driven(
    engine: &mut BenchEngine,
    output: &mut [f32],
    blocks: usize,
    budget_ns: u32,
    mut drive: impl FnMut(&mut BenchEngine),
) -> RawTiming {
    let mut timing = RawTiming::new(budget_ns);
    for _ in 0..blocks {
        timing.render(engine, output, &mut drive);
    }
    timing
}

/// Like [`measure_profiled`], with `drive` before every block (not in the
/// stage times, but in the block's).
pub fn measure_profiled_driven(
    engine: &mut BenchEngine,
    output: &mut [f32],
    blocks: usize,
    budget_ns: u32,
    mut drive: impl FnMut(&mut BenchEngine),
) -> Snapshot {
    let mut profiler = AudioProfiler::new(budget_ns);
    for _ in 0..blocks {
        profiler.begin_block();
        drive(engine);
        engine.process_interleaved_profiled(output, 2, &mut profiler);
        profiler.end_block();
        black_box(output[0]);
        idle_gap();
    }
    profiler.take_snapshot()
}

/// The stages a comparison between two renders is made on.
pub const COMPARED_STAGES: [(&str, RenderStage); 6] = [
    ("env_mod", RenderStage::EnvelopesAndModulation),
    ("osc", RenderStage::Oscillators),
    ("filter", RenderStage::Filter),
    ("amp_pan", RenderStage::AmplifierAndPan),
    ("effects", RenderStage::Effects),
    ("output", RenderStage::MasterOutput),
];

/// The oversampling the benches use: `NOCTUM_BENCH_OVERSAMPLING` is `off`
/// (the default, as on the Mini), `x2`, `x4` or `auto`.
pub fn oversampling_from_env() -> FilterOversampling {
    match env::var("NOCTUM_BENCH_OVERSAMPLING")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "x2" | "2" => FilterOversampling::X2,
        "x4" | "4" => FilterOversampling::X4,
        "auto" => FilterOversampling::Auto,
        _ => FilterOversampling::Off,
    }
}

/// Plays the worst-case patch the way the audio loop would: the patch is
/// applied, the held notes sent, every block gets its controller traffic and
/// the patch is applied again every few seconds. Returns the raw timing and,
/// if `profiled_blocks` is not zero, a stage profile of a second pass.
pub fn run_torture(
    torture: &Torture,
    period: u32,
    budget_ns: u32,
    measured_blocks: usize,
    profiled_blocks: usize,
) -> (RawTiming, Option<Snapshot>, usize) {
    let mut engine = new_engine();
    let mut output = output_buffer(period);
    engine.apply_patch_owned(torture.patch());
    // The topology change fades in over a few blocks.
    warm_up(&mut engine, &mut output, 8);
    torture.setup(|message| engine.handle_control(message));
    let mut block = 0u32;
    let mut drive = |engine: &mut BenchEngine| {
        if block != 0 && block % Torture::REAPPLY_PERIODS == 0 {
            engine.apply_patch_owned(torture.patch());
        }
        torture.motion(block, |message| engine.handle_control(message));
        block = block.wrapping_add(1);
    };
    for _ in 0..warmup_blocks(period) {
        drive(&mut engine);
        engine.process_interleaved(&mut output, 2);
        black_box(output[0]);
        idle_gap();
    }
    let raw = measure_driven(
        &mut engine,
        &mut output,
        measured_blocks,
        budget_ns,
        &mut drive,
    );
    let snapshot = (profiled_blocks > 0).then(|| {
        measure_profiled_driven(
            &mut engine,
            &mut output,
            profiled_blocks,
            budget_ns,
            &mut drive,
        )
    });
    (raw, snapshot, engine.active_voice_count())
}

pub fn warm_up(engine: &mut BenchEngine, output: &mut [f32], blocks: usize) {
    for _ in 0..blocks {
        engine.process_interleaved(output, 2);
        black_box(output[0]);
        idle_gap();
    }
}

pub fn report_raw_case(name: &str, raw: &RawTiming, budget_ns: u32) {
    println!(
        "benchmark {name} raw_avg={} raw_p95={} raw_p99={} raw_max={} raw_max_permille={} headroom={} raw_overruns={} budget_ns={budget_ns}",
        raw.average(),
        raw.quantile(95),
        raw.quantile(99),
        raw.maximum(),
        budget_permille(raw.maximum(), budget_ns),
        budget_ns.saturating_sub(raw.maximum()),
        raw.overruns(),
    );
    for (thread, load) in raw.threads.iter().enumerate() {
        let blocks = load.blocks.max(1);
        println!(
            "threads {name} thread={thread} busy_avg={} busy_max={} wait_avg={}",
            load.busy / blocks,
            load.busy_max,
            load.wait / blocks,
        );
    }
}

pub fn report_profile_snapshot(name: &str, snapshot: &Snapshot, budget_ns: u32) {
    let average = snapshot.stage_average;
    let worst = snapshot.stage_worst_block;
    println!(
        "profiled {name} avg={} max={} avg_budget_permille={} max_budget_permille={} overruns={}",
        snapshot.block_average,
        snapshot.block_max,
        budget_permille(snapshot.block_average, budget_ns),
        budget_permille(snapshot.block_max, budget_ns),
        snapshot.overruns
    );
    println!(
        "stage avg env_mod={} osc={} filter={} amp_pan={} effects={} output={}",
        average[RenderStage::EnvelopesAndModulation.index()],
        average[RenderStage::Oscillators.index()],
        average[RenderStage::Filter.index()],
        average[RenderStage::AmplifierAndPan.index()],
        average[RenderStage::Effects.index()],
        average[RenderStage::MasterOutput.index()]
    );
    println!(
        "modulation avg envelopes={} lfo_control={} lfo_generation={} audio_routes={}",
        average[RenderStage::EnvelopeAdvance.index()],
        average[RenderStage::LfoControlRouting.index()],
        average[RenderStage::LfoGeneration.index()],
        average[RenderStage::AudioModulationRouting.index()]
    );
    println!(
        "oscillator avg control={} waveform={} mix={}",
        average[RenderStage::OscillatorControl.index()],
        average[RenderStage::OscillatorWaveform.index()],
        average[RenderStage::OscillatorMix.index()]
    );
    println!(
        "stage worst env_mod={} osc={} filter={} amp_pan={} effects={} output={}",
        worst[RenderStage::EnvelopesAndModulation.index()],
        worst[RenderStage::Oscillators.index()],
        worst[RenderStage::Filter.index()],
        worst[RenderStage::AmplifierAndPan.index()],
        worst[RenderStage::Effects.index()],
        worst[RenderStage::MasterOutput.index()]
    );
    println!(
        "modulation worst envelopes={} lfo_control={} lfo_generation={} audio_routes={}",
        worst[RenderStage::EnvelopeAdvance.index()],
        worst[RenderStage::LfoControlRouting.index()],
        worst[RenderStage::LfoGeneration.index()],
        worst[RenderStage::AudioModulationRouting.index()]
    );
    println!(
        "oscillator worst control={} waveform={} mix={}",
        worst[RenderStage::OscillatorControl.index()],
        worst[RenderStage::OscillatorWaveform.index()],
        worst[RenderStage::OscillatorMix.index()]
    );
    println!(
        "effects avg prepare={} combs={} allpasses={} mix={}",
        average[RenderStage::EffectsPreparation.index()],
        average[RenderStage::ReverbCombs.index()],
        average[RenderStage::ReverbAllpasses.index()],
        average[RenderStage::EffectsMix.index()]
    );
    println!(
        "effects worst prepare={} combs={} allpasses={} mix={}",
        worst[RenderStage::EffectsPreparation.index()],
        worst[RenderStage::ReverbCombs.index()],
        worst[RenderStage::ReverbAllpasses.index()],
        worst[RenderStage::EffectsMix.index()]
    );
}

pub fn report_case(name: &str, raw: &RawTiming, snapshot: Snapshot, budget_ns: u32) {
    report_raw_case(name, raw, budget_ns);
    report_profile_snapshot(name, &snapshot, budget_ns);
}

pub fn flush_stdout() {
    let _ = io::stdout().flush();
}
