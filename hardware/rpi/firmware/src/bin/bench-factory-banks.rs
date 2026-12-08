use std::env;
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

use synth_core::dsp::{FilterOversampling, FilterType};
use synth_core::profiling::RenderStage;
use synth_core::prophet_rev2::midi::{PROGRAM_DATA_SYSEX_LEN, decode};
use synth_core::prophet_rev2::{
	ControlMessage, EffectParam, FilterParam, LayerId, LayerMode, OscParam, OscSlot, ParamId,
};

use synth_rpi::bench::{
	BenchEngine, RawTiming, SAMPLE_RATE_HZ, budget_ns, budget_permille, elapsed_ns, flush_stdout,
	measure_profiled, measure_uninstrumented, measured_blocks, new_engine, output_buffer,
	period_frames, profiled_blocks, warm_up, warmup_blocks,
};
use synth_rpi::profiling::Snapshot;

const PROGRAMS: usize = 512;
const SCENARIO_COUNT: usize = 8;
const TRANSITION_BLOCKS: usize = 8;
const NOTES: [u8; 4] = [60, 64, 67, 72];

fn main() {
	let source = parse_source();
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

		let patch = decoded.patch;
		if index % 16 == 0 {
			println!("FACTORY progress program={}/{}", index + 1, PROGRAMS);
			flush_stdout();
		}
		let mut engine = configured_engine();
		let mut output = output_buffer(frames);
		let transition = measure_patch_transition(&mut engine, &patch, &mut output, block_budget_ns);
		observe_and_report(
			&mut summary,
			decoded.bank,
			decoded.program,
			Scenario::PatchTransition,
			&transition,
		);

		engine.all_notes_off();
		note_on_chord(&mut engine);
		let attack_a = measure_uninstrumented(
			&mut engine,
			&mut output,
			attack,
			block_budget_ns,
		);
		observe_and_report(
			&mut summary,
			decoded.bank,
			decoded.program,
			Scenario::LayerAAttack,
			&attack_a,
		);

		warm_up(&mut engine, &mut output, warmup);
		let steady_a = measure_uninstrumented(
			&mut engine,
			&mut output,
			measured,
			block_budget_ns,
		);
		observe_and_report(
			&mut summary,
			decoded.bank,
			decoded.program,
			Scenario::LayerASteady,
			&steady_a,
		);
		summary.observe_features(&patch.layer_a, &steady_a);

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

		let edit_transition =
			measure_edit_transition(&mut engine, &mut output, block_budget_ns);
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
		let steady_b = measure_uninstrumented(
			&mut engine,
			&mut output,
			measured,
			block_budget_ns,
		);
		observe_and_report(
			&mut summary,
			decoded.bank,
			decoded.program,
			Scenario::LayerBSteady,
			&steady_b,
		);
		summary.observe_features(&patch.layer_b, &steady_b);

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
			report_profile(decoded.bank, decoded.program, scenario, &snapshot, block_budget_ns);
		}
	}

	summary.report();
}

fn parse_source() -> PathBuf {
	let mut args = env::args_os();
	let executable = args.next().unwrap_or_default();
	let source = args.next().map(PathBuf::from).unwrap_or_else(|| {
		panic!(
			"usage: {} <path-to.syx>",
			PathBuf::from(executable).display()
		)
	});
	assert!(args.next().is_none(), "usage: bench-factory-banks <path-to.syx>");
	source
}

fn configured_engine() -> BenchEngine {
	let mut engine = new_engine();
	engine.set_filter_type(FilterType::default());
	engine.set_filter_oversampling(FilterOversampling::Off);
	engine
}

fn note_on_chord(engine: &mut BenchEngine) {
	for note in NOTES {
		engine.note_on(note, 1.0);
	}
}

fn measure_patch_transition(
	engine: &mut BenchEngine,
	patch: &synth_core::prophet_rev2::Patch,
	output: &mut [f32],
	block_budget_ns: u32,
) -> RawTiming {
	let mut timing = RawTiming::new(block_budget_ns);
	for block in 0..TRANSITION_BLOCKS {
		let started = Instant::now();
		if block == 0 {
			engine.apply_patch(patch);
		}
		engine.process_interleaved(output, 2);
		timing.observe(elapsed_ns(started));
		black_box(output[0]);
	}
	timing
}

fn measure_control_stress(
	engine: &mut BenchEngine,
	patch: &synth_core::prophet_rev2::LayerPatch,
	output: &mut [f32],
	block_budget_ns: u32,
	blocks: usize,
) -> RawTiming {
	let mut timing = RawTiming::new(block_budget_ns);
	for index in 0..blocks {
		let direction = if index & 1 == 0 { 1.0 } else { -1.0 };
		let started = Instant::now();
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
				ParamId::rev2_osc(OscSlot::Osc1, OscParam::Shape),
				patch.osc1.shape_mod + direction * 0.001,
			),
			(
				ParamId::Effect(EffectParam::Param1),
				patch.effects.param1 + direction * 0.001,
			),
		] {
			engine.handle_control(ControlMessage::edit_param(param, value));
		}
		engine.process_interleaved(output, 2);
		timing.observe(elapsed_ns(started));
		black_box(output[0]);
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
		let started = Instant::now();
		if block == 0 {
			engine.handle_control(ControlMessage::SetEditLayer(LayerId::B));
		}
		engine.process_interleaved(output, 2);
		timing.observe(elapsed_ns(started));
		black_box(output[0]);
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
		let started = Instant::now();
		engine.handle_control(ControlMessage::SetLayerMode(mode));
		engine.process_interleaved(output, 2);
		timing.observe(elapsed_ns(started));
		black_box(output[0]);
	}
	timing
}

fn profile_patch(
	patch: &synth_core::prophet_rev2::Patch,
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
		patch: &synth_core::prophet_rev2::LayerPatch,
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
