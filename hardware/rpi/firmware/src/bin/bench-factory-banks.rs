use std::env;
use std::fs;
use std::path::PathBuf;

use noctum_core::{dsp::FilterType, profiling::RenderStage};
use noctum_hesper::instrument::{
    ControlMessage, EffectParam, FilterParam, GlobalParam, LayerId, LayerMode, OscParam, OscSlot,
    ParamId,
    midi::{PROGRAM_DATA_SYSEX_LEN, decode},
};

use noctum::bench::{
    BenchEngine, COMPARED_STAGES, RawTiming, SAMPLE_RATE_HZ, budget_ns, budget_permille,
    flush_stdout, init, measure_profiled, measure_uninstrumented, measured_blocks, new_engine,
    output_buffer, oversampling_from_env, period_frames, profiled_blocks, run_torture, warm_up,
    warmup_blocks,
};
use noctum::profiling::Snapshot;
use noctum_hesper::instrument::stress::Torture;

const PROGRAMS: usize = 512;
const SCENARIO_COUNT: usize = 8;
const TRANSITION_BLOCKS: usize = 8;
const NOTES: [u8; 4] = [60, 64, 67, 72];

fn main() {
    let source = parse_source(init());
    let bytes = fs::read(&source)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", source.display()));
    assert_eq!(
        bytes.len(),
        PROGRAMS * PROGRAM_DATA_SYSEX_LEN,
        "factory corpus must contain exactly 512 complete Rev2 programs"
    );

    let frames = period_frames();
    let block_budget_ns = budget_ns(frames);
    let warmup = warmup_blocks(frames);
    let measured = measured_blocks(frames);
    let profiled = profiled_blocks(frames);
    let attack = measured.max(8) / 2;
    let control_stress = measured.max(8) / 2;
    let mut summary = Summary::new(block_budget_ns);
    println!(
        "FACTORY config source={} programs={} sample_rate_hz={} period_frames={} budget_ns={} warmup_blocks={warmup} measured_blocks={measured} profiled_blocks={profiled}",
        source.display(),
        PROGRAMS,
        SAMPLE_RATE_HZ,
        frames,
        block_budget_ns
    );
    flush_stdout();

    for (index, message) in bytes.chunks_exact(PROGRAM_DATA_SYSEX_LEN).enumerate() {
        let decoded = decode::program_data(message)
            .unwrap_or_else(|error| panic!("program {} failed decode: {error:?}", index + 1));
        assert_eq!(
            usize::from(decoded.bank) * 128 + usize::from(decoded.program),
            index,
            "program metadata does not match corpus position"
        );

        let patch = decoded.stored.patch;
        if index % 16 == 0 {
            println!("FACTORY progress program={}/{}", index + 1, PROGRAMS);
            flush_stdout();
        }
        let mut engine = configured_engine();
        let mut output = output_buffer(frames);
        let transition =
            measure_patch_transition(&mut engine, &patch, &mut output, block_budget_ns);
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::PatchTransition,
            &transition,
        );

        engine.all_notes_off();
        note_on_chord(&mut engine);
        let attack_a = measure_uninstrumented(&mut engine, &mut output, attack, block_budget_ns);
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::LayerAAttack,
            &attack_a,
        );

        warm_up(&mut engine, &mut output, warmup);
        let steady_a = measure_uninstrumented(&mut engine, &mut output, measured, block_budget_ns);
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::LayerASteady,
            &steady_a,
        );
        summary.observe_features(&patch.layer_a, &steady_a);
        summary.observe_heaviest(&patch, decoded.bank, decoded.program, &steady_a);

        let controls_a = measure_control_stress(
            &mut engine,
            &patch.layer_a,
            &mut output,
            block_budget_ns,
            control_stress,
        );
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::LayerAControls,
            &controls_a,
        );

        let edit_transition = measure_edit_transition(&mut engine, &mut output, block_budget_ns);
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::EditTransition,
            &edit_transition,
        );

        engine.all_notes_off();
        note_on_chord(&mut engine);
        warm_up(&mut engine, &mut output, warmup);
        let steady_b = measure_uninstrumented(&mut engine, &mut output, measured, block_budget_ns);
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::LayerBSteady,
            &steady_b,
        );
        summary.observe_features(&patch.layer_b, &steady_b);
        summary.observe_heaviest(&patch, decoded.bank, decoded.program, &steady_b);

        let controls_b = measure_control_stress(
            &mut engine,
            &patch.layer_b,
            &mut output,
            block_budget_ns,
            control_stress,
        );
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::LayerBControls,
            &controls_b,
        );

        let mode_transition = measure_mode_transitions(&mut engine, &mut output, block_budget_ns);
        observe_and_report(
            &mut summary,
            decoded.bank,
            decoded.program,
            Scenario::ModeTransition,
            &mode_transition,
        );

        let cases = [
            (Scenario::PatchTransition, &transition),
            (Scenario::LayerAAttack, &attack_a),
            (Scenario::LayerASteady, &steady_a),
            (Scenario::LayerAControls, &controls_a),
            (Scenario::EditTransition, &edit_transition),
            (Scenario::LayerBSteady, &steady_b),
            (Scenario::LayerBControls, &controls_b),
            (Scenario::ModeTransition, &mode_transition),
        ];
        if let Some((scenario, _)) = cases
            .into_iter()
            .max_by_key(|(_, timing)| timing.maximum())
            .filter(|(_, timing)| timing.maximum() >= block_budget_ns.saturating_mul(9) / 10)
        {
            let snapshot = profile_patch(&patch, frames, block_budget_ns, warmup, profiled);
            report_profile(
                decoded.bank,
                decoded.program,
                scenario,
                &snapshot,
                block_budget_ns,
            );
        }
    }

    summary.report();
    torture_check(&summary, frames, block_budget_ns, warmup, profiled);
}

fn parse_source(arguments: Vec<String>) -> PathBuf {
    let [source] = arguments.as_slice() else {
        panic!("usage: bench-factory-banks [--threads N] <path-to.syx>");
    };
    PathBuf::from(source)
}

fn configured_engine() -> BenchEngine {
    let mut engine = new_engine();
    engine.set_filter_type(FilterType::default());
    engine.set_filter_oversampling(oversampling_from_env());
    engine
}

/// Four notes, or sixteen (one per voice) with `NOCTUM_FACTORY_NOTES=16`.
fn note_on_chord(engine: &mut BenchEngine) {
    if env::var("NOCTUM_FACTORY_NOTES").is_ok_and(|value| value == "16") {
        for note in noctum_hesper::instrument::stress::sweep_notes() {
            engine.note_on(*note, 1.0);
        }
        return;
    }
    for note in NOTES {
        engine.note_on(note, 1.0);
    }
}

fn measure_patch_transition(
    engine: &mut BenchEngine,
    patch: &noctum_hesper::instrument::Patch,
    output: &mut [f32],
    block_budget_ns: u32,
) -> RawTiming {
    let mut timing = RawTiming::new(block_budget_ns);
    for block in 0..TRANSITION_BLOCKS {
        timing.render(engine, output, |engine| {
            if block == 0 {
                engine.apply_patch(patch);
            }
        });
    }
    timing
}

fn measure_control_stress(
    engine: &mut BenchEngine,
    patch: &noctum_hesper::instrument::LayerPatch,
    output: &mut [f32],
    block_budget_ns: u32,
    blocks: usize,
) -> RawTiming {
    let mut timing = RawTiming::new(block_budget_ns);
    for index in 0..blocks {
        let direction = if index & 1 == 0 { 1.0 } else { -1.0 };
        timing.render(engine, output, |engine| {
            for (param, value) in [
                (
                    ParamId::Filter(FilterParam::Cutoff),
                    patch.filter.cutoff * (1.0 + direction * 0.001),
                ),
                (
                    ParamId::Filter(FilterParam::Resonance),
                    patch.filter.resonance + direction * 0.001,
                ),
                (
                    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
                    patch.osc1.shape_mod + direction * 0.001,
                ),
                (
                    ParamId::Effect(EffectParam::Param1),
                    patch.effects.param1 + direction * 0.001,
                ),
            ] {
                engine.handle_control(ControlMessage::edit_param(param, value));
            }
        });
    }
    timing
}

fn measure_edit_transition(
    engine: &mut BenchEngine,
    output: &mut [f32],
    block_budget_ns: u32,
) -> RawTiming {
    let mut timing = RawTiming::new(block_budget_ns);
    for block in 0..TRANSITION_BLOCKS {
        timing.render(engine, output, |engine| {
            if block == 0 {
                engine.handle_control(ControlMessage::SetEditLayer(LayerId::B.into()));
            }
        });
    }
    timing
}

fn measure_mode_transitions(
    engine: &mut BenchEngine,
    output: &mut [f32],
    block_budget_ns: u32,
) -> RawTiming {
    let mut timing = RawTiming::new(block_budget_ns);
    for mode in [LayerMode::Normal, LayerMode::Stack, LayerMode::Split] {
        timing.render(engine, output, |engine| {
            engine.handle_control(GlobalParam::LayerMode(mode));
        });
    }
    timing
}

fn profile_patch(
    patch: &noctum_hesper::instrument::Patch,
    frames: u32,
    block_budget_ns: u32,
    warmup: usize,
    profiled: usize,
) -> Snapshot {
    let mut engine = configured_engine();
    let mut output = output_buffer(frames);
    engine.apply_patch(patch);
    note_on_chord(&mut engine);
    warm_up(&mut engine, &mut output, warmup);
    measure_profiled(&mut engine, &mut output, profiled, block_budget_ns)
}

fn observe_and_report(
    summary: &mut Summary,
    bank: u8,
    program: u8,
    scenario: Scenario,
    timing: &RawTiming,
) {
    report_raw(bank, program, scenario, timing, summary.block_budget_ns);
    summary.observe(bank, program, scenario, timing);
}

fn report_raw(bank: u8, program: u8, scenario: Scenario, timing: &RawTiming, block_budget_ns: u32) {
    let maximum = timing.maximum();
    println!(
        "FACTORY raw bank={} program={} scenario={} avg={} p95={} p99={} max={} max_permille={} headroom={} overruns={} budget_ns={}",
        bank + 1,
        program + 1,
        scenario.name(),
        timing.average(),
        timing.quantile(95),
        timing.quantile(99),
        maximum,
        budget_permille(maximum, block_budget_ns),
        block_budget_ns.saturating_sub(maximum),
        timing.overruns(),
        block_budget_ns
    );
}

fn report_profile(
    bank: u8,
    program: u8,
    scenario: Scenario,
    snapshot: &Snapshot,
    block_budget_ns: u32,
) {
    let average = snapshot.stage_average;
    let worst = snapshot.stage_worst_block;
    println!(
        "FACTORY profile bank={} program={} scenario={} avg={} max={} max_permille={} overruns={} budget_ns={}",
        bank + 1,
        program + 1,
        scenario.name(),
        snapshot.block_average,
        snapshot.block_max,
        budget_permille(snapshot.block_max, block_budget_ns),
        snapshot.overruns,
        block_budget_ns
    );
    println!(
        "FACTORY profile-stages bank={} program={} scenario={} env_mod={} osc={} filter={} amp_pan={} effects={} output={}",
        bank + 1,
        program + 1,
        scenario.name(),
        average[RenderStage::EnvelopesAndModulation.index()],
        average[RenderStage::Oscillators.index()],
        average[RenderStage::Filter.index()],
        average[RenderStage::AmplifierAndPan.index()],
        average[RenderStage::Effects.index()],
        average[RenderStage::MasterOutput.index()]
    );
    println!(
        "FACTORY profile-worst bank={} program={} scenario={} env_mod={} osc={} filter={} amp_pan={} effects={} output={}",
        bank + 1,
        program + 1,
        scenario.name(),
        worst[RenderStage::EnvelopesAndModulation.index()],
        worst[RenderStage::Oscillators.index()],
        worst[RenderStage::Filter.index()],
        worst[RenderStage::AmplifierAndPan.index()],
        worst[RenderStage::Effects.index()],
        worst[RenderStage::MasterOutput.index()]
    );
}

#[derive(Clone, Copy)]
enum Scenario {
    PatchTransition,
    LayerAAttack,
    LayerASteady,
    LayerAControls,
    EditTransition,
    LayerBSteady,
    LayerBControls,
    ModeTransition,
}

impl Scenario {
    const ALL: [Self; SCENARIO_COUNT] = [
        Self::PatchTransition,
        Self::LayerAAttack,
        Self::LayerASteady,
        Self::LayerAControls,
        Self::EditTransition,
        Self::LayerBSteady,
        Self::LayerBControls,
        Self::ModeTransition,
    ];

    const fn index(self) -> usize {
        self as usize
    }

    const fn name(self) -> &'static str {
        match self {
            Self::PatchTransition => "patch-transition",
            Self::LayerAAttack => "layer-a-attack",
            Self::LayerASteady => "layer-a-steady",
            Self::LayerAControls => "layer-a-controls",
            Self::EditTransition => "edit-transition",
            Self::LayerBSteady => "layer-b-steady",
            Self::LayerBControls => "layer-b-controls",
            Self::ModeTransition => "mode-transition",
        }
    }
}

#[derive(Clone, Copy)]
struct FeatureGroup {
    programs: u16,
    overruns: u16,
    maximum: u32,
}

impl FeatureGroup {
    const EMPTY: Self = Self {
        programs: 0,
        overruns: 0,
        maximum: 0,
    };

    fn observe(&mut self, timing: &RawTiming) {
        self.programs += 1;
        self.overruns += u16::from(timing.overruns() > 0);
        self.maximum = self.maximum.max(timing.maximum());
    }
}

struct Summary {
    block_budget_ns: u32,
    over_budget: [u16; SCENARIO_COUNT],
    worst_bank: u8,
    worst_program: u8,
    worst_scenario: Scenario,
    worst_ns: u32,
    effects: [FeatureGroup; 2],
    dual_osc: [FeatureGroup; 2],
    /// The patch with the highest steady-state average, and what it cost.
    heaviest: Option<(u32, noctum_hesper::instrument::Patch, u8, u8)>,
}

impl Summary {
    fn new(block_budget_ns: u32) -> Self {
        Self {
            block_budget_ns,
            over_budget: [0; SCENARIO_COUNT],
            worst_bank: 0,
            worst_program: 0,
            worst_scenario: Scenario::PatchTransition,
            worst_ns: 0,
            effects: [FeatureGroup::EMPTY; 2],
            dual_osc: [FeatureGroup::EMPTY; 2],
            heaviest: None,
        }
    }

    fn observe_heaviest(
        &mut self,
        patch: &noctum_hesper::instrument::Patch,
        bank: u8,
        program: u8,
        timing: &RawTiming,
    ) {
        // The median: one period the scheduler delays must not make a
        // program the heaviest.
        let median = timing.quantile(50);
        if self
            .heaviest
            .as_ref()
            .is_none_or(|(best, ..)| median > *best)
        {
            self.heaviest = Some((median, patch.clone(), bank, program));
        }
    }

    fn observe(&mut self, bank: u8, program: u8, scenario: Scenario, timing: &RawTiming) {
        self.over_budget[scenario.index()] += u16::from(timing.overruns() > 0);
        if timing.maximum() > self.worst_ns {
            self.worst_bank = bank;
            self.worst_program = program;
            self.worst_scenario = scenario;
            self.worst_ns = timing.maximum();
        }
    }

    fn observe_features(
        &mut self,
        patch: &noctum_hesper::instrument::LayerPatch,
        timing: &RawTiming,
    ) {
        self.effects[usize::from(patch.effects.enabled)].observe(timing);
        self.dual_osc[usize::from(patch.osc2.enabled)].observe(timing);
    }

    fn report(&self) {
        for scenario in Scenario::ALL {
            println!(
                "FACTORY scenario-summary scenario={} programs={} over_budget={}",
                scenario.name(),
                PROGRAMS,
                self.over_budget[scenario.index()]
            );
        }
        report_features("effects", &self.effects, self.block_budget_ns);
        report_features("dual-osc", &self.dual_osc, self.block_budget_ns);
        println!(
            "FACTORY summary programs={} cases={} worst_bank={} worst_program={} worst_scenario={} worst_ns={} worst_permille={} budget_ns={}",
            PROGRAMS,
            PROGRAMS * SCENARIO_COUNT,
            self.worst_bank + 1,
            self.worst_program + 1,
            self.worst_scenario.name(),
            self.worst_ns,
            budget_permille(self.worst_ns, self.block_budget_ns),
            self.block_budget_ns
        );
    }
}

fn report_features(name: &str, groups: &[FeatureGroup], block_budget_ns: u32) {
    for (enabled, group) in groups.iter().enumerate() {
        if group.programs == 0 {
            continue;
        }
        println!(
            "FACTORY feature group={} enabled={} programs={} over_budget={} max={} max_permille={}",
            name,
            enabled,
            group.programs,
            group.overruns,
            group.maximum,
            budget_permille(group.maximum, block_budget_ns)
        );
    }
}

/// Torture has to cost at least as much as the heaviest factory program, in
/// total and in every stage the factory program uses; a stage where a factory
/// program is heavier means the worst-case patch misses something.
fn torture_check(summary: &Summary, frames: u32, budget: u32, warmup: usize, profiled: usize) {
    let Some((factory_median, patch, bank, program)) = summary.heaviest.as_ref() else {
        return;
    };
    let factory = profile_patch(patch, frames, budget, warmup, profiled);
    let torture = Torture::for_build().with_oversampling(oversampling_from_env());
    let (raw, snapshot, voices) = run_torture(
        &torture,
        frames,
        budget,
        measured_blocks(frames).max(64),
        profiled,
    );
    let snapshot = snapshot.expect("a profiled pass was requested");
    println!(
        "TORTURE_CHECK heaviest_factory bank={} program={} steady_median={factory_median} torture_median={} torture_voices={voices}",
        bank + 1,
        program + 1,
        raw.quantile(50)
    );
    let mut missing = false;
    for (name, stage) in COMPARED_STAGES {
        let factory_ns = factory.stage_average[stage.index()];
        let torture_ns = snapshot.stage_average[stage.index()];
        // Within 5%, or a stage too small to matter, is covered: single runs are noisy.
        let covered = torture_ns >= factory_ns - factory_ns / 20 || factory_ns < 50_000;
        missing |= !covered;
        println!(
            "TORTURE_CHECK stage={name} factory={factory_ns} torture={torture_ns} covered={covered}"
        );
    }
    // The factory run plays four notes (or sixteen); Torture plays sixteen.
    let total_covered = raw.quantile(50) >= *factory_median;
    println!(
        "TORTURE_CHECK result={}",
        if missing || !total_covered {
            "MISSING: the worst-case patch is cheaper than a factory program; extend it"
        } else {
            "ok"
        }
    );
    flush_stdout();
}
