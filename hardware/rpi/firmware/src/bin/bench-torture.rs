//! Times the worst-case patch (`noctum_hesper::instrument::stress`) and ranks the
//! engine's options by cost.
//!
//! ```text
//! bench-torture [--threads N] [torture|sweep|voices|pattern|all]      (default: all)
//! ```
//!
//! - `torture`: the worst case in each layer mode, at every oversampling value,
//!   with each compiled filter model, with the arpeggiator, and once at `Auto`
//!   to confirm it equals x4 at 48 kHz. Every case is run at Off, x2 and x4, so
//!   the table says what each setting costs.
//! - `sweep`: each option alone against a plain baseline, then a ranking from
//!   the costliest to the cheapest. Use it to update `FILTER_COST_RANK` and
//!   `REVERB_COST_RANK` in the stress module.
//! - `voices`: the sweep's baseline with one to sixteen held notes, to see what
//!   filling another voice block costs.
//! - `pattern`: the baseline on both layers with held notes, without a pattern
//!   and with one of six rows by 64 steps that runs in silence, and that pattern
//!   playing its notes, once and eight times per step.
//!
//! Block counts: `NOCTUM_BENCH_TORTURE_BLOCKS` (default 600, enough for one
//! patch re-application) and `NOCTUM_BENCH_TORTURE_PROFILED_BLOCKS` (200).

use std::env;

use noctum_core::dsp::{FilterOversampling, FilterType};
use noctum_hesper::instrument::stress::{
    OVERSAMPLING_MATRIX, TestSteps, Torture, TortureMode, fill_test_patterns,
    for_each_sweep_setting, sweep_baseline, sweep_notes,
};
use noctum_hesper::instrument::{
    ControlMessage, LayerId, LayerMode, LayerTarget, ProgramPatterns, TransportCommand,
};

use noctum::bench::{
    RawTiming, budget_ns, flush_stdout, init, measure_driven, new_engine, output_buffer,
    period_frames, report_case, report_raw_case, run_torture, warm_up, warmup_blocks,
};

fn blocks_from(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn oversampling_name(value: FilterOversampling) -> &'static str {
    match value {
        FilterOversampling::Off => "off",
        FilterOversampling::Auto => "auto",
        FilterOversampling::X2 => "x2",
        FilterOversampling::X4 => "x4",
    }
}

fn mode_name(mode: TortureMode) -> &'static str {
    match mode {
        TortureMode::Stack => "stack",
        TortureMode::Normal => "normal",
        TortureMode::Split => "split",
    }
}

fn main() {
    let what = init()
        .into_iter()
        .next()
        .unwrap_or_else(|| "all".to_owned());
    let period = period_frames();
    let budget = budget_ns(period);
    println!(
        "Noctum torture benchmark period_frames={period} budget_ns={budget} filter_default={}",
        FilterType::default().name()
    );
    flush_stdout();

    if matches!(what.as_str(), "torture" | "all") {
        run_torture_matrix(period, budget);
    }
    if matches!(what.as_str(), "sweep" | "all") {
        run_sweep(period, budget);
    }
    if matches!(what.as_str(), "voices" | "all") {
        run_voices(period, budget);
    }
    if matches!(what.as_str(), "pattern" | "all") {
        run_patterns(period, budget);
    }
    println!("Noctum torture benchmark complete");
}

fn run_torture_matrix(period: u32, budget: u32) {
    let base = Torture::for_build();
    println!(
        "torture build filter={} reverb={} mode_default=stack",
        base.filter.name(),
        base.reverb.name()
    );
    // The worst case in each layer mode, at every oversampling value.
    for mode in [TortureMode::Stack, TortureMode::Normal, TortureMode::Split] {
        for value in OVERSAMPLING_MATRIX {
            let torture = base.with_mode(mode).with_oversampling(value);
            let name = format!(
                "torture-{}-os-{}",
                mode_name(mode),
                oversampling_name(value)
            );
            run_torture_case(period, budget, &name, &torture, true);
        }
    }
    // Every compiled filter model, in the layout that uses most.
    for filter in FilterType::ALL {
        if !filter.is_compiled() || filter == FilterType::PassThrough || filter == base.filter {
            continue;
        }
        for value in OVERSAMPLING_MATRIX {
            let torture = base.with_filter(filter).with_oversampling(value);
            let name = format!(
                "torture-stack-filter-{}-os-{}",
                filter.name().to_ascii_lowercase().replace(' ', "-"),
                oversampling_name(value)
            );
            run_torture_case(period, budget, &name, &torture, true);
        }
    }
    // The arpeggiator and its mono voice, once, at Off.
    let arpeggiator = base.with_arpeggiator(true);
    run_torture_case(
        period,
        budget,
        "torture-stack-arp-os-off",
        &arpeggiator,
        false,
    );
    // `Auto` is x4 at 48 kHz: this case must match torture-stack-os-x4.
    let auto = base.with_oversampling(FilterOversampling::Auto);
    run_torture_case(period, budget, "torture-stack-os-auto", &auto, false);
}

/// Runs one worst-case configuration (see [`noctum::bench::run_torture`]).
fn run_torture_case(period: u32, budget: u32, name: &str, torture: &Torture, profiled: bool) {
    let measured = blocks_from("NOCTUM_BENCH_TORTURE_BLOCKS", 600);
    let profiled_blocks = if profiled {
        blocks_from("NOCTUM_BENCH_TORTURE_PROFILED_BLOCKS", 200)
    } else {
        0
    };
    println!("scenario start {name}");
    flush_stdout();
    let (raw, snapshot, voices) = run_torture(torture, period, budget, measured, profiled_blocks);
    match snapshot {
        Some(snapshot) => report_case(name, &raw, snapshot, budget),
        None => report_raw_case(name, &raw, budget),
    }
    println!("torture-case {name} voices={voices}");
    flush_stdout();
}

/// Holds a growing number of notes, so that voice blocks fill one by one.
fn run_voices(period: u32, budget: u32) {
    let measured = blocks_from("NOCTUM_BENCH_TORTURE_BLOCKS", 600);
    for count in [1, 2, 3, 4, 5, 6, 8, 12, 16] {
        let mut engine = new_engine();
        let mut output = output_buffer(period);
        engine.apply_patch_owned(sweep_baseline());
        warm_up(&mut engine, &mut output, 8);
        engine.set_filter_oversampling(FilterOversampling::Off);
        for note in &sweep_notes()[..count] {
            engine.note_on(*note, 0.8);
        }
        warm_up(&mut engine, &mut output, warmup_blocks(period));
        let raw = measure_driven(&mut engine, &mut output, measured, budget, |_| {});
        report_raw_case(&format!("voices-{count}"), &raw, budget);
        flush_stdout();
    }
}

fn run_patterns(period: u32, budget: u32) {
    let measured = blocks_from("NOCTUM_BENCH_TORTURE_BLOCKS", 600);
    for (name, steps) in [
        ("pattern-none-held-notes", None),
        ("pattern-silent-held-notes", Some(TestSteps::Silent)),
        ("pattern-6x64-playing", Some(TestSteps::Notes)),
        ("pattern-6x64-repeats", Some(TestSteps::Repeats)),
        ("pattern-6x64-glides", Some(TestSteps::Glides)),
    ] {
        let mut engine = new_engine();
        let mut output = output_buffer(period);
        let mut patch = sweep_baseline();
        patch.layer_b = patch.layer_a.clone();
        patch.mode = LayerMode::Stack;
        match steps {
            Some(steps) => {
                let mut patterns = Box::new(ProgramPatterns::default());
                fill_test_patterns(&mut patterns, steps);
                engine.apply_patch_with_patterns(patch, Box::leak(patterns));
                for layer in [LayerId::A, LayerId::B] {
                    engine.handle_control(ControlMessage::RunSequencer {
                        target: LayerTarget::Explicit(layer.into()),
                        command: TransportCommand::Start,
                    });
                }
            }
            None => engine.apply_patch_owned(patch),
        }
        warm_up(&mut engine, &mut output, 8);
        engine.set_filter_oversampling(FilterOversampling::Off);
        if !steps.is_some_and(TestSteps::play_notes) {
            for note in &sweep_notes()[..8] {
                engine.note_on(*note, 0.8);
            }
        }
        warm_up(&mut engine, &mut output, warmup_blocks(period));
        let raw = measure_driven(&mut engine, &mut output, measured, budget, |_| {});
        report_raw_case(name, &raw, budget);
        flush_stdout();
    }
}

struct SweepResult {
    group: &'static str,
    name: &'static str,
    average: u32,
    maximum: u32,
}

fn run_sweep(period: u32, budget: u32) {
    let measured = blocks_from("NOCTUM_BENCH_TORTURE_BLOCKS", 600);
    let mut results: Vec<SweepResult> = Vec::new();
    println!("sweep baseline: one layer, 16 voices, two saws, four poles, no effect, os off");
    // The reference row: the baseline as it is.
    results.push(run_sweep_case(
        period,
        budget,
        measured,
        "baseline",
        "baseline",
        |_, _| {},
    ));
    for_each_sweep_setting(|setting| {
        let name = setting.name();
        let group = setting.group();
        results.push(run_sweep_case(
            period,
            budget,
            measured,
            group,
            name,
            |patch, send| setting.apply(patch, send),
        ));
    });
    let baseline = results[0].average.max(1);
    let mut ranked: Vec<&SweepResult> = results.iter().collect();
    ranked.sort_by_key(|result| std::cmp::Reverse(result.average));
    println!("sweep ranking, costliest first (avg_ns, max_ns, avg relative to baseline):");
    for result in ranked {
        println!(
            "rank {:<14} {:<28} avg={:>9} max={:>9} rel_permille={}",
            result.group,
            result.name,
            result.average,
            result.maximum,
            u64::from(result.average) * 1_000 / u64::from(baseline)
        );
    }
    flush_stdout();
}

fn run_sweep_case(
    period: u32,
    budget: u32,
    measured: usize,
    group: &'static str,
    name: &'static str,
    apply: impl FnOnce(&mut noctum_hesper::instrument::Patch, &mut dyn FnMut(ControlMessage)),
) -> SweepResult {
    println!("scenario start sweep-{group}-{name}");
    flush_stdout();
    let mut engine = new_engine();
    let mut output = output_buffer(period);
    let mut patch = sweep_baseline();
    let mut messages = Vec::new();
    apply(&mut patch, &mut |message| messages.push(message));
    engine.apply_patch_owned(patch);
    warm_up(&mut engine, &mut output, 8);
    // The baseline plays without oversampling; a setting under test may change it.
    engine.set_filter_oversampling(FilterOversampling::Off);
    for message in messages {
        engine.handle_control(message);
    }
    for note in sweep_notes() {
        engine.note_on(*note, 0.8);
    }
    warm_up(&mut engine, &mut output, warmup_blocks(period));
    let raw: RawTiming = measure_driven(&mut engine, &mut output, measured, budget, |_| {});
    report_raw_case(&format!("sweep-{group}-{name}"), &raw, budget);
    SweepResult {
        group,
        name,
        average: raw.average(),
        maximum: raw.maximum(),
    }
}
