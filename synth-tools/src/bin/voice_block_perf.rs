use std::hint::black_box;
use std::time::{Duration, Instant};

use synth_core::{
    ControlClock,
    prophet_rev2::{
        LayerPatch, ModDestination, OscParam, OscSlot, ParamId, PerformanceModulation, Rev2Param,
        SourceEngineKind, VoiceBlock, voice::PatchModulation,
    },
};

const SAMPLE_RATE: f32 = 44_100.0;
const ITERATIONS: usize = 200_000;
const BUFFER_FRAMES: usize = 512;
const VOICE_BLOCKS_FOR_16_VOICES: usize = 4;

struct BenchVoice {
    block: VoiceBlock,
    modulation: PatchModulation,
}

fn main() {
    const _: () = assert!(
        !synth_core::profiling::PROFILING_ENABLED,
        "voice_block_perf requires core profiling compiled out for production timing"
    );
    let divisor = std::env::args()
        .nth(1)
        .and_then(|argument| argument.parse::<u32>().ok())
        .unwrap_or(1);
    let divisor = synth_core::ControlClock::new(divisor).divisor();
    eprintln!(
        "VoiceBlock perf: build=production profiling_hooks=false scope=voice_block engine={} voices={} warmup=4096 {ITERATIONS} iterations, {SAMPLE_RATE:.0}Hz, control divisor {divisor}, {BUFFER_FRAMES}-frame estimate",
        std::env::args()
            .nth(2)
            .unwrap_or_else(|| "analog-rev2".to_owned()),
        synth_core::VOICES_PER_BLOCK
    );

    print_case("neutral_filter", time_case(configured_block, divisor));
    print_case("active_filter", time_case(active_filter_block, divisor));
    print_case(
        "modulation_heavy",
        time_case(modulation_heavy_block, divisor),
    );
    print_case(
        "self_oscillation",
        time_case(self_oscillation_block, divisor),
    );
}

fn print_case(label: &str, elapsed: Duration) {
    let ns = elapsed.as_nanos() as f64 / ITERATIONS as f64;
    eprintln!(
        "{label:<24} {:>9.2} ns/sample-block  {:>8.3} ms/512f/1block  {:>8.3} ms/512f/4blocks ({elapsed:?})",
        ns,
        ms_per_buffer(ns, 1),
        ms_per_buffer(ns, VOICE_BLOCKS_FOR_16_VOICES),
    );
}

fn ms_per_buffer(ns_per_sample_block: f64, voice_blocks: usize) -> f64 {
    ns_per_sample_block * BUFFER_FRAMES as f64 * voice_blocks as f64 / 1_000_000.0
}

fn time_case(make_block: fn() -> BenchVoice, divisor: u32) -> Duration {
    let mut bench = make_block();
    let mut clock = ControlClock::new(divisor);
    bench
        .block
        .set_control_rate(SAMPLE_RATE / clock.divisor() as f32);
    let engine = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "analog-rev2".to_owned());
    bench.block.set_source_engine(
        SourceEngineKind::from_id(&engine).expect("analog-rev2 or measured-rev2"),
    );
    let mut warmup = synth_core::create_render_context!();
    for _ in 0..4096 {
        warmup.set_control_clock(clock);
        black_box(bench.block.next(
            PerformanceModulation::default(),
            &bench.modulation,
            &mut warmup,
        ));
        clock.advance();
    }
    let start = Instant::now();
    let mut ctx = synth_core::create_render_context!();
    for _ in 0..ITERATIONS {
        ctx.set_control_clock(clock);
        black_box(bench.block.next(
            PerformanceModulation::default(),
            &bench.modulation,
            &mut ctx,
        ));
        clock.advance();
    }
    start.elapsed()
}

fn configured_block() -> BenchVoice {
    let patch = LayerPatch::default();
    let modulation = PatchModulation::new(&patch);
    let mut block = VoiceBlock::new(SAMPLE_RATE);
    patch.for_each_param(|id, value| block.set_param(id, value));
    for (lane, note) in [48, 55, 60, 67].into_iter().enumerate() {
        block.note_on(lane, note, 1.0, false);
    }
    BenchVoice { block, modulation }
}

fn active_filter_block() -> BenchVoice {
    let mut bench = configured_block();
    bench.block.set_filter_cutoff(1_200.0);
    bench.block.set_filter_resonance(0.65);
    bench
}

fn modulation_heavy_block() -> BenchVoice {
    let mut bench = active_filter_block();
    bench.block.set_filter_key_track(0.5);
    bench.block.set_filter_env_amount(0.5);
    bench.block.set_filter_velocity(0.5);
    bench.block.set_filter_audio_mod(0.35);
    bench
        .block
        .set_param(ParamId::rev2_osc(OscSlot::Osc2, OscParam::Enabled), 1.0);
    bench
        .block
        .set_param(ParamId::rev2(Rev2Param::NoiseLevel), 0.15);
    bench
        .block
        .set_param(ParamId::rev2(Rev2Param::SubLevel), 0.2);
    bench.block.set_pan_spread(1.0);
    bench.block.set_lfo_rate_hz(0, 0.9);
    bench.block.set_lfo_depth(0, 0.7);
    bench
        .block
        .set_lfo_destination(0, ModDestination::FilterCutoff);
    bench.modulation.set_lfo_depth(0, 0.7);
    bench
        .modulation
        .set_lfo_destination(0, ModDestination::FilterCutoff);
    bench.block.set_lfo_rate_hz(1, 1.3);
    bench.block.set_lfo_depth(1, 0.4);
    bench.block.set_lfo_destination(1, ModDestination::Pan);
    bench.modulation.set_lfo_depth(1, 0.4);
    bench.modulation.set_lfo_destination(1, ModDestination::Pan);
    bench.block.set_lfo_rate_hz(2, 2.1);
    bench.block.set_lfo_depth(2, 0.3);
    bench.block.set_lfo_destination(2, ModDestination::Vca);
    bench.modulation.set_lfo_depth(2, 0.3);
    bench.modulation.set_lfo_destination(2, ModDestination::Vca);
    bench.block.set_lfo_rate_hz(3, 0.5);
    bench.block.set_lfo_depth(3, 0.25);
    bench
        .block
        .set_lfo_destination(3, ModDestination::OscAllFrequency);
    bench.modulation.set_lfo_depth(3, 0.25);
    bench
        .modulation
        .set_lfo_destination(3, ModDestination::OscAllFrequency);
    bench
}

fn self_oscillation_block() -> BenchVoice {
    let mut bench = active_filter_block();
    bench.block.set_filter_cutoff(440.0);
    bench.block.set_filter_resonance(1.0);
    bench
}
