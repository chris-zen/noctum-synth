//! Block-timing benchmark by default; `audio-profiling` adds a diagnostic pass.
//! See hardware/daisy/firmware/PERFORMANCE.md for scopes, feature rules, and comparison methodology.
#![no_std]
#![no_main]

use core::hint::black_box;
use cortex_m::peripheral::{DWT, SCB};
use embassy_daisy::{Board, audio::BLOCK_LENGTH, sdram::Sdram};
use {defmt_rtt as _, panic_probe as _};

#[cfg(feature = "audio-profiling")]
use noctum_core::profiling::RenderStage;
use noctum_core::{
    control_clock::ControlClock,
    dsp::{FilterOversampling, Waveform},
    profiling::PROFILING_ENABLED,
    rate_adapter::RateAdapter,
};
use noctum_hesper::instrument::{
    AmpParam, AuxEnvParam, ControlMessage, DedicatedModSource, EffectModulation, EffectParam,
    EffectParams, EffectType, EffectsState, EnvId, EnvParam, FilterParam, GlideMode, HesperParam,
    LayerId, LayerMode, LayerParam, LayerPatch, LayerTarget, LfoParam, LfoSlot, ModDestination,
    ModMatrixSlot, ModRoute, ModSource, ModulationParam, OscParam, OscSlot, ParamId, Patch,
    ProgramPatterns, ReverbAlgorithm, SynthEngineWithMemory, TransportCommand, VoiceParam,
    stress::{TestSteps, fill_test_patterns},
};
#[cfg(feature = "audio-profiling")]
use noctum_micro::profiling::{AudioProfiler, Snapshot};
use noctum_micro::{
    audio::{AdaptiveControlBudget, BLOCK_CYCLE_BUDGET, ControlQueue},
    model::{FILTER_OVERSAMPLING, FILTER_TYPE},
};

const SAMPLE_RATE_HZ: f32 = 48_000.0;
const EFFECTS_SAMPLES: usize = 48_000 * 2 * noctum_micro::model::LAYERS;
const WARMUP_BLOCKS: usize = 128;
const MEASURED_BLOCKS: usize = 512;

type HardwareSynth = SynthEngineWithMemory<
    &'static mut [f32],
    { noctum_micro::model::VOICE_PACKS },
    { noctum_micro::model::LAYERS },
>;

#[cortex_m_rt::entry]
fn main() -> ! {
    assert_eq!(
        PROFILING_ENABLED,
        cfg!(feature = "audio-profiling"),
        "bench-dsp: core profiling must match audio-profiling; use a separate feature build"
    );
    let divisor = control_divisor();
    // Compile-time input like the divisor: NOCTUM_BENCH_ICACHE=off measures the code without
    // instruction-cache effects (the layout-independent cost).
    let icache_off = matches!(option_env!("NOCTUM_BENCH_ICACHE"), Some("off"));
    defmt::info!(
        "DSP benchmark config build={} profiling_hooks={} control_divisor={} output_hz={} dsp_hz={} control_hz={} voice_capacity={} frames={} warmup_blocks={} measured_blocks={} budget_cycles={} icache={}",
        benchmark_mode(),
        PROFILING_ENABLED,
        divisor,
        SAMPLE_RATE_HZ as u32,
        dsp_rate_hz(),
        dsp_rate_hz() / divisor,
        noctum_core::VOICES_PER_BLOCK * noctum_micro::model::VOICE_PACKS,
        BLOCK_LENGTH,
        WARMUP_BLOCKS,
        MEASURED_BLOCKS,
        BLOCK_CYCLE_BUDGET,
        !icache_off
    );
    defmt::info!(
        "engine_bytes={} packs={}",
        core::mem::size_of::<HardwareSynth>(),
        noctum_micro::model::VOICE_PACKS
    );
    defmt::info!("initializing Daisy DSP benchmark");

    let mut core = cortex_m::Peripherals::take().expect("Cortex-M peripherals already initialized");
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    core.SCB.disable_dcache(&mut core.CPUID);
    if !icache_off {
        core.SCB.enable_icache();
    }

    let parts = Board::take().expect("Daisy board already initialized");
    let mut sdram = parts
        .sdram
        .init(&mut core.MPU, &mut core.SCB, &mut core.CPUID)
        .expect("SDRAM data/address-line test failed");
    // The SDRAM bring-up installs the MPU regions and re-enables the D-cache,
    // exactly as the firmware does, so report the state that is measured.
    defmt::info!(
        "DSP benchmark caches icache={} dcache={}",
        SCB::icache_enabled(),
        SCB::dcache_enabled()
    );

    measure_rate_adapter();
    // Compile-time input: NOCTUM_BENCH_ONLY=effects runs only the effect sweep,
    // whose cases share one patch so each effect's cost is its difference from
    // the `fx-sweep-off` case.
    if matches!(option_env!("NOCTUM_BENCH_ONLY"), Some("effects")) {
        run_effect_sweep(&mut sdram);
        defmt::info!("Daisy DSP benchmark complete");
        loop {
            cortex_m::asm::wfi();
        }
    }
    // NOCTUM_BENCH_ONLY=effects-alone times each effect without voices, so
    // its cost is not lost in the voices' layout noise.
    if matches!(option_env!("NOCTUM_BENCH_ONLY"), Some("effects-alone")) {
        run_effects_alone(&mut sdram, divisor);
        defmt::info!("Daisy DSP benchmark complete");
        loop {
            cortex_m::asm::wfi();
        }
    }
    run_scenario(&mut sdram, "idle", |_| {});
    run_scenario(&mut sdram, "four-note-dual-oscillator-glide", |engine| {
        configure_active_glide(engine);
    });
    run_scenario(&mut sdram, "one-note-default", |engine| {
        engine.note_on(60, 1.0);
    });
    run_scenario(&mut sdram, "U1-001-one-note", |engine| {
        apply_layer_patch(engine, u1_001_patch());
        engine.note_on(60, 1.0);
    });
    run_scenario(&mut sdram, "U1-001-four-notes", |engine| {
        apply_layer_patch(engine, u1_001_patch());
        configure_four_notes(engine);
    });
    run_scenario(&mut sdram, "U1-001-four-notes-effects-off", |engine| {
        let mut patch = u1_001_patch();
        patch.effects.enabled = false;
        apply_layer_patch(engine, patch);
        configure_four_notes(engine);
    });
    run_scenario(&mut sdram, "U1-001-four-notes-flat-osc1-shape", |engine| {
        let mut patch = u1_001_patch();
        patch.osc1.shape_mod = 0.0;
        patch.lfos[3].depth = 0.0;
        patch.lfos[3].destination = ModDestination::Off;
        apply_layer_patch(engine, patch);
        configure_four_notes(engine);
    });
    run_scenario(&mut sdram, "U1-001-four-notes-static-filter", |engine| {
        let mut patch = u1_001_patch();
        patch.filter.key_track = 0.0;
        patch.filter.velocity = 0.0;
        apply_layer_patch(engine, patch);
        configure_four_notes(engine);
    });
    run_scenario(&mut sdram, "U1-001-four-notes-no-modulation", |engine| {
        let mut patch = u1_001_patch();
        for lfo in &mut patch.lfos {
            lfo.depth = 0.0;
            lfo.destination = ModDestination::Off;
        }
        patch.mod_matrix = Default::default();
        apply_layer_patch(engine, patch);
        configure_four_notes(engine);
    });
    run_scenario(&mut sdram, "four-note-osc1-saw", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Saw);
    });
    run_scenario(&mut sdram, "four-note-osc1-triangle", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Triangle);
    });
    run_scenario(&mut sdram, "four-note-osc1-sawtri", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::SawTri);
        engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.5);
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-square", |engine| {
        configure_single_oscillator_pulse(engine, 0.0);
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-wide", |engine| {
        configure_single_oscillator_pulse(engine, 0.5);
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-extreme", |engine| {
        configure_single_oscillator_pulse(engine, 1.0);
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-lfo-unrouted", |engine| {
        configure_single_oscillator_pulse(engine, 0.5);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-direct-pwm", |engine| {
        configure_single_oscillator_pulse(engine, 0.5);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
        engine.set_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::Osc1ShapeMod.index() as f32,
        );
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-dc-shape", |engine| {
        configure_single_oscillator_pulse(engine, 0.5);
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::Dc,
                destination: ModDestination::Osc1ShapeMod,
                amount: 0.49,
            }
            .into(),
        });
    });
    run_scenario(&mut sdram, "four-note-osc1-pulse-pwm", |engine| {
        configure_single_oscillator_pulse(engine, 0.5);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::Lfo1,
                destination: ModDestination::Osc1ShapeMod,
                amount: 0.49,
            }
            .into(),
        });
    });
    run_scenario(&mut sdram, "four-note-dual-oscillator", |engine| {
        configure_dual_oscillator(engine);
    });
    run_scenario(&mut sdram, "four-note-hard-sync", |engine| {
        configure_dual_oscillator(engine);
        engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch), 84.0);
        engine.set_param(ParamId::hesper(HesperParam::HardSync), 1.0);
    });
    run_scenario(&mut sdram, "four-lane-divergent-mips", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Saw);
        engine.all_notes_off();
        for note in [24, 48, 72, 96] {
            engine.note_on(note, 1.0);
        }
    });
    run_scenario(&mut sdram, "four-note-pitch-mip-crossing", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Saw);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 997.0);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
        engine.set_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::Osc1Frequency.index() as f32,
        );
    });
    run_scenario(&mut sdram, "four-note-filter-static", |engine| {
        configure_cutoff_modulation_base(engine);
    });
    run_scenario(&mut sdram, "four-note-filter-lfo-unrouted", |engine| {
        configure_cutoff_modulation_base(engine);
        configure_cutoff_lfo(engine);
    });
    run_scenario(&mut sdram, "four-note-filter-cutoff-dc", |engine| {
        configure_cutoff_modulation_base(engine);
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::Dc,
                destination: ModDestination::FilterCutoff,
                amount: 0.75,
            }
            .into(),
        });
    });
    run_scenario(&mut sdram, "four-note-filter-cutoff-direct-lfo", |engine| {
        configure_cutoff_modulation_base(engine);
        configure_cutoff_lfo(engine);
        engine.set_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::FilterCutoff.index() as f32,
        );
    });
    run_scenario(&mut sdram, "four-note-filter-cutoff-matrix-lfo", |engine| {
        configure_cutoff_modulation_base(engine);
        configure_cutoff_lfo(engine);
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::Lfo1,
                destination: ModDestination::FilterCutoff,
                amount: 0.75,
            }
            .into(),
        });
    });
    run_scenario(&mut sdram, "four-note-saw-reverb", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Saw);
        configure_effect(engine, EffectType::Reverb);
    });
    run_scenario(&mut sdram, "four-note-triangle-reverb", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Triangle);
        configure_effect(engine, EffectType::Reverb);
    });
    run_scenario(&mut sdram, "four-note-pwm-reverb", |engine| {
        configure_pwm(engine);
        configure_effect(engine, EffectType::Reverb);
    });
    run_scenario(&mut sdram, "four-note-cutoff-lfo-reverb", |engine| {
        configure_cutoff_matrix_lfo(engine);
        configure_effect(engine, EffectType::Reverb);
    });
    run_scenario(&mut sdram, "four-note-dual-oscillator-reverb", |engine| {
        configure_dual_oscillator(engine);
        configure_effect(engine, EffectType::Reverb);
    });
    for destination in [
        ModDestination::FxMix,
        ModDestination::FxParam1,
        ModDestination::FxParam2,
    ] {
        run_scenario(&mut sdram, destination.name(), |engine| {
            configure_single_oscillator_waveform(engine, Waveform::Saw);
            configure_effect(engine, EffectType::Reverb);
            configure_lfo_route(engine, ModRoute::Free(0), destination, 0.75);
        });
    }
    run_scenario(&mut sdram, "four-note-eight-free-routes-reverb", |engine| {
        configure_eight_free_routes(engine);
        configure_effect(engine, EffectType::Reverb);
    });
    run_scenario(&mut sdram, "four-note-route-saturation-reverb", |engine| {
        configure_route_saturation(engine);
        configure_effect(engine, EffectType::Reverb);
    });
    run_effect_transition_scenario(&mut sdram);
    run_scenario(&mut sdram, "four-note-self-oscillation-off", |engine| {
        configure_self_oscillation(engine, FilterOversampling::Off);
    });
    run_scenario(&mut sdram, "four-note-self-oscillation-x2", |engine| {
        configure_self_oscillation(engine, FilterOversampling::X2);
    });
    run_scenario(&mut sdram, "four-note-modulation-heavy", |engine| {
        configure_four_notes(engine);
        configure_modulation_heavy(engine);
    });

    for effect in EffectType::ALL {
        run_scenario(&mut sdram, effect.name(), |engine| {
            configure_four_notes(engine);
            configure_effect(engine, effect);
        });
    }

    run_scenario(&mut sdram, "representative-worst-case-off", |engine| {
        configure_four_notes(engine);
        configure_worst_case(engine);
    });

    for (name, count) in [
        ("control-burst-params-1", 1),
        ("control-burst-params-2", 2),
        ("control-burst-params-4", 4),
        ("control-burst-params-8", 8),
    ] {
        run_control_burst_scenario(&mut sdram, name, count, false);
    }
    for (name, count) in [
        ("control-burst-routes-1", 1),
        ("control-burst-routes-2", 2),
        ("control-burst-routes-4", 4),
        ("control-burst-routes-8", 8),
    ] {
        run_control_burst_scenario(&mut sdram, name, count, true);
    }

    #[cfg(feature = "layers-2")]
    for (name, mode) in [
        ("layers-stack-U1-001", LayerMode::Stack),
        ("layers-split-U1-001", LayerMode::Split),
    ] {
        run_scenario(&mut sdram, name, |engine| {
            engine.apply_patch(&Patch {
                mode,
                split_point: 68,
                layer_a: u1_001_patch(),
                layer_b: u1_001_patch(),
                ..Patch::default()
            });
            configure_four_notes(engine);
        });
    }
    for (name, patterns) in [
        ("pattern-none-held-notes", None),
        ("pattern-silent-held-notes", Some(TestSteps::Silent)),
        ("pattern-6x64-playing", Some(TestSteps::Notes)),
        ("pattern-6x64-repeats", Some(TestSteps::Repeats)),
        ("pattern-6x64-glides", Some(TestSteps::Glides)),
    ] {
        run_pattern_scenario(&mut sdram, name, patterns);
    }
    // Its frame does not fit DTCM with two layer engines.
    #[cfg(not(feature = "layers-2"))]
    measure_bursts(&mut sdram);

    defmt::info!("Daisy DSP benchmark complete");
    loop {
        cortex_m::asm::wfi();
    }
}

fn run_effect_sweep(sdram: &mut Sdram) {
    run_scenario(sdram, "fx-sweep-off", configure_effect_sweep_base);
    for effect in EffectType::ALL {
        run_scenario(sdram, effect.name(), |engine| {
            configure_effect_sweep_base(engine);
            configure_effect(engine, effect);
        });
    }
    for (name, effect) in [
        ("fx-sweep-lfo-param1-ddl-stereo", EffectType::DdlStereo),
        ("fx-sweep-lfo-param1-chorus", EffectType::Chorus),
        ("fx-sweep-lfo-param1-hp-filter", EffectType::HighPassFilter),
    ] {
        run_scenario(sdram, name, |engine| {
            configure_effect_sweep_base(engine);
            configure_effect(engine, effect);
            engine.handle_control(ControlMessage::SetModulation {
                target: LayerTarget::Edit,
                slot: ModRoute::Free(0).slot(),
                route: ModMatrixSlot {
                    enabled: true,
                    source: ModSource::Lfo1,
                    destination: ModDestination::FxParam1,
                    amount: 0.5,
                }
                .into(),
            });
        });
    }
}

/// Times one layer's effect section alone at the DSP rate: no voices, a fixed
/// test signal, and the build's control divisor. `fx-alone-off` (effect
/// disabled) is the loop's own cost; subtract it for an effect's cost.
fn run_effects_alone(sdram: &mut Sdram, divisor: u32) {
    let sample_rate = RateAdapter::internal_sample_rate(SAMPLE_RATE_HZ);
    let memory = sdram
        .allocate_f32(sample_rate as usize * 2)
        .expect("SDRAM effects allocation failed");
    let reverb = ReverbAlgorithm::default();
    measure_effect_alone(
        "fx-alone-off",
        memory,
        sample_rate,
        divisor,
        None,
        reverb,
        false,
    );
    for effect in EffectType::ALL {
        measure_effect_alone(
            effect.name(),
            memory,
            sample_rate,
            divisor,
            Some(effect),
            reverb,
            false,
        );
    }
    // Build with `reverb-all` to time every reverb.
    for reverb in ReverbAlgorithm::ALL {
        if reverb.or_available() == reverb {
            measure_effect_alone(
                reverb.name(),
                memory,
                sample_rate,
                divisor,
                Some(EffectType::Reverb),
                reverb,
                false,
            );
        }
    }
    for (name, effect) in [
        ("fx-alone-modulated-ddl-stereo", EffectType::DdlStereo),
        ("fx-alone-modulated-chorus", EffectType::Chorus),
        ("fx-alone-modulated-phaser-high", EffectType::PhaserHigh),
        ("fx-alone-modulated-distortion", EffectType::Distortion),
        ("fx-alone-modulated-hp-filter", EffectType::HighPassFilter),
    ] {
        measure_effect_alone(
            name,
            memory,
            sample_rate,
            divisor,
            Some(effect),
            reverb,
            true,
        );
    }
    // The convolution's cost grows with its response, which the memory
    // bounds: time it with more than a layer is given.
    let convolution = ReverbAlgorithm::Convolution;
    if convolution.or_available() == convolution {
        let large = sdram
            .allocate_f32(sample_rate as usize * 14)
            .expect("SDRAM convolution allocation failed");
        for (name, seconds) in [
            ("convolution-memory-4s", 4),
            ("convolution-memory-8s", 8),
            ("convolution-memory-14s", 14),
        ] {
            measure_effect_alone(
                name,
                &mut large[..sample_rate as usize * seconds],
                sample_rate,
                divisor,
                Some(EffectType::Reverb),
                convolution,
                false,
            );
        }
    }
}

/// With `modulated`, FX Param 1 follows a 0.5 Hz triangle updated on every
/// control tick, as the layer's modulation would.
#[inline(never)]
fn measure_effect_alone(
    name: &str,
    memory: &mut [f32],
    sample_rate: f32,
    divisor: u32,
    effect: Option<EffectType>,
    reverb: ReverbAlgorithm,
    modulated: bool,
) {
    const SAMPLES_PER_BLOCK: usize = BLOCK_LENGTH / 2;
    let mut effects = EffectsState::new(sample_rate);
    effects.set_reverb_algorithm(reverb);
    effects.set_params(EffectParams {
        enabled: effect.is_some(),
        effect_type: effect.unwrap_or(EffectType::DelayMono),
        mix: 0.5,
        clock_sync: false,
        param1: 0.4,
        param2: 0.5,
    });
    // A band-limited-enough test signal from a table, so the input costs a
    // load, not a sine.
    let input: [f32; 64] = core::array::from_fn(|index| (index as f32 / 32.0 - 1.0) * 0.4);
    let mut ctx = noctum_core::create_render_context!();
    let mut clock = ControlClock::new(divisor);
    let mut modulation = EffectModulation::default();
    let triangle_step = 2.0 * 0.5 * divisor as f32 / sample_rate;
    let mut triangle = 0.0f32;
    let mut rising = true;
    let mut frame = 0usize;
    let mut render = |effects: &mut EffectsState, memory: &mut [f32]| {
        if modulated && clock.is_tick() {
            triangle += if rising {
                triangle_step
            } else {
                -triangle_step
            };
            if triangle >= 1.0 || triangle <= 0.0 {
                rising = !rising;
            }
            modulation.param1 = 0.4 * triangle - 0.2;
        }
        ctx.set_control_clock(clock);
        let sample = input[frame % input.len()];
        let output = effects.next(sample, -sample, memory, modulation, Some(48), &mut ctx);
        clock.advance();
        frame += 1;
        black_box(output);
    };
    // Past the time a convolution takes to load its response: one 128-frame
    // partition per 128 frames, and a partition takes 770 floats.
    for _ in 0..(sample_rate as usize / 4 + memory.len() / 6) {
        render(&mut effects, memory);
    }
    let mut total: u64 = 0;
    let mut block_max: u32 = 0;
    for _ in 0..MEASURED_BLOCKS {
        let started = DWT::cycle_count();
        for _ in 0..SAMPLES_PER_BLOCK {
            render(&mut effects, memory);
        }
        let cycles = DWT::cycle_count().wrapping_sub(started);
        total += u64::from(cycles);
        block_max = block_max.max(cycles);
    }
    let per_sample = total / (MEASURED_BLOCKS * SAMPLES_PER_BLOCK) as u64;
    defmt::info!(
        "effect-alone {} cycles_per_sample={} block_avg={} block_max={} samples_per_block={} control_divisor={}",
        name,
        per_sample,
        total / MEASURED_BLOCKS as u64,
        block_max,
        SAMPLES_PER_BLOCK,
        divisor
    );
}

/// Four saw notes with LFO 1 running, effects off: the effect sweep's baseline.
fn configure_effect_sweep_base(engine: &mut HardwareSynth) {
    configure_single_oscillator_waveform(engine, Waveform::Saw);
    configure_cutoff_lfo(engine);
    engine.set_filter_oversampling(FilterOversampling::Off);
}

// Out of line so `main` never holds an engine under the next scenario's frame:
// two copies plus the constructor overflow DTCM with more than one voice pack.
#[inline(never)]
fn run_scenario(sdram: &mut Sdram, name: &str, configure: impl FnOnce(&mut HardwareSynth)) {
    let effects_memory = sdram
        .allocate_f32(EFFECTS_SAMPLES)
        .expect("SDRAM effects allocation failed");
    let mut engine = HardwareSynth::new_with_effects_memory(SAMPLE_RATE_HZ, effects_memory)
        .expect("benchmark effects-memory layout is valid");
    configure_benchmark_defaults(&mut engine);
    configure(&mut engine);
    benchmark_case(&mut engine, name);
}

/// Six rows of 64 steps on every layer. `None` has no pattern. A silent one
/// shows its cost on held notes.
#[inline(never)]
fn run_pattern_scenario(sdram: &mut Sdram, name: &str, steps: Option<TestSteps>) {
    let patterns = steps.map(|steps| {
        let slot = sdram.allocate().expect("SDRAM pattern allocation failed");
        let patterns = ProgramPatterns::init_in_place(slot);
        fill_test_patterns(patterns, steps);
        patterns
    });
    run_scenario(sdram, name, |engine| {
        let mut patch = Patch {
            mode: if noctum_micro::model::LAYERS == 2 {
                LayerMode::Stack
            } else {
                LayerMode::Normal
            },
            layer_a: u1_001_patch(),
            layer_b: u1_001_patch(),
            ..Patch::default()
        };
        for layer in [&mut patch.layer_a, &mut patch.layer_b] {
            // A step every 60 ms, so that the measured blocks have several.
            layer.bpm = 250.0;
        }
        match patterns {
            Some(patterns) => engine.apply_patch_with_patterns(patch, patterns),
            None => engine.apply_patch_owned(patch),
        }
        if !steps.is_some_and(TestSteps::play_notes) {
            configure_four_notes(engine);
        }
        if steps.is_some() {
            for layer in [LayerId::A, LayerId::B] {
                engine.handle_control(ControlMessage::RunSequencer {
                    target: LayerTarget::Explicit(layer.into()),
                    command: TransportCommand::Start,
                });
            }
        }
    });
}

fn configure_benchmark_defaults(engine: &mut HardwareSynth) {
    engine.set_control_divisor(control_divisor());
    engine.set_staged_topology_commit(noctum_micro::model::STAGED_TOPOLOGY_COMMIT);
    // Match production firmware unless a filter-comparison scenario
    // explicitly selects another model or oversampling mode.
    engine.set_filter_type(FILTER_TYPE);
    engine.set_reverb_algorithm(noctum_micro::model::REVERB);
    engine.set_filter_oversampling(FILTER_OVERSAMPLING);
}

fn apply_layer_patch(engine: &mut HardwareSynth, layer_a: LayerPatch) {
    engine.apply_patch(&Patch {
        layer_a,
        ..Patch::default()
    });
}

/// Prophet Rev2 factory preset U1-001, "LosVangelis2041".
///
/// Values are decoded from bank 0/program 0 of Rev2_Programs_v1.0.syx so the
/// embedded benchmark does not need to carry the 1.2 MB factory bank.
fn u1_001_patch() -> LayerPatch {
    let mut patch = LayerPatch::default();

    patch.osc1.waveform = 0;
    patch.osc1.enabled = true;
    patch.osc1.frequency = 24.0;
    patch.osc1.fine_tune = -2.0;
    patch.osc1.shape_mod = 0.505_050_5;
    patch.osc1.level = 1.0;
    patch.osc1.note_reset = false;
    patch.osc1.keyboard_on = true;
    patch.osc1.glide = 0.0;

    patch.osc2.waveform = 3;
    patch.osc2.enabled = true;
    patch.osc2.frequency = 24.0;
    patch.osc2.fine_tune = 2.0;
    patch.osc2.shape_mod = 0.434_343_43;
    patch.osc2.level = 1.0;
    patch.osc2.note_reset = false;
    patch.osc2.keyboard_on = true;
    patch.osc2.glide = 0.0;

    patch.osc_mix = 0.503_937;
    patch.sub_osc_level = 0.0;
    patch.noise_level = 0.0;
    patch.hard_sync = false;
    patch.osc_slop = 0.078_740_16;

    patch.filter.cutoff = 557.380_7;
    patch.filter.resonance = 0.0;
    patch.filter.poles = 4;
    patch.filter.key_track = 0.173_228_35;
    patch.filter.env_amount = 0.0;
    patch.filter.velocity = 0.480_314_97;
    patch.filter.audio_mod = 0.0;
    patch.filter.eg_delay = 0.0;
    patch.filter.eg_attack = 2.677_397_5;
    patch.filter.eg_decay = 4.606_338_5;
    patch.filter.eg_sustain = 0.346_456_7;
    patch.filter.eg_release = 7.795_386_3;

    patch.amplifier.pan_spread = 0.078_740_16;
    patch.amplifier.env_amount = 0.448_818_9;
    patch.amplifier.velocity = 1.0;
    patch.amplifier.eg_delay = 0.0;
    patch.amplifier.eg_attack = 1.220_850_3;
    patch.amplifier.eg_decay = 3.031_692_7;
    patch.amplifier.eg_sustain = 1.0;
    patch.amplifier.eg_release = 7.086_760_5;

    patch.aux_envelope.destination = ModDestination::Off;
    patch.aux_envelope.amount = 0.0;
    patch.aux_envelope.velocity = 0.0;
    patch.aux_envelope.delay = 0.0;
    patch.aux_envelope.attack = 0.000_5;
    patch.aux_envelope.decay = 0.000_5;
    patch.aux_envelope.sustain = 0.0;
    patch.aux_envelope.release = 0.000_5;
    patch.aux_envelope.repeat = false;

    for (index, (rate_hz, depth, destination)) in [
        (2.538_176, 0.0, ModDestination::Off),
        (0.023_521_572, 0.007_874_016, ModDestination::FxMix),
        (0.261_238_8, 0.409_448_83, ModDestination::SubOscLevel),
        (0.319_277_8, 0.299_212_6, ModDestination::Osc1ShapeMod),
    ]
    .into_iter()
    .enumerate()
    {
        let lfo = &mut patch.lfos[index];
        lfo.rate_hz = rate_hz;
        lfo.depth = depth;
        lfo.destination = destination;
        lfo.clock_sync = false;
        lfo.key_sync = false;
    }

    let route = &mut patch.mod_matrix.free_slots[0];
    route.enabled = true;
    route.source = ModSource::Lfo1;
    route.destination = ModDestination::OscAllFrequency;
    route.amount = 0.0;

    let route = &mut patch.mod_matrix.free_slots[1];
    route.enabled = true;
    route.source = ModSource::Lfo2;
    route.destination = ModDestination::Osc2ShapeMod;
    route.amount = 0.0;

    let route = &mut patch.mod_matrix.free_slots[7];
    route.enabled = true;
    route.source = ModSource::ModWheel;
    route.destination = ModDestination::Vca;
    route.amount = 0.015_748_024;

    let route = &mut patch.mod_matrix.dedicated[0];
    route.enabled = true;
    route.destination = ModDestination::OscSlop;
    route.amount = 0.338_582_63;

    let route = &mut patch.mod_matrix.dedicated[1];
    route.enabled = true;
    route.destination = ModDestination::EnvAllRelease;
    route.amount = 0.007_874_012;

    let route = &mut patch.mod_matrix.dedicated[3];
    route.enabled = true;
    route.destination = ModDestination::EnvAllRelease;
    route.amount = 0.007_874_012;

    patch.effects.enabled = true;
    patch.effects.effect_type = EffectType::Bbd;
    patch.effects.mix = 0.0;
    patch.effects.clock_sync = false;
    patch.effects.param1 = 0.333_333_34;
    patch.effects.param2 = 0.377_952_75;
    patch.program_volume = 1.0;

    patch
}

fn benchmark_case(engine: &mut HardwareSynth, name: &str) {
    let voices = engine.active_voice_count();
    let raw = measure_case(engine);
    report_raw_case(name, raw, "engine", voices);
    #[cfg(feature = "audio-profiling")]
    report_profiled_case(name, measure_profiled(engine));
}

fn measure_case(engine: &mut HardwareSynth) -> RawTiming {
    let mut output = [0.0f32; BLOCK_LENGTH * 2];
    for _ in 0..WARMUP_BLOCKS {
        engine.process_interleaved(&mut output, 2);
        black_box(output[0]);
    }
    measure_uninstrumented(engine, &mut output)
}

#[cfg(feature = "audio-profiling")]
fn measure_profiled(engine: &mut HardwareSynth) -> Snapshot {
    let mut output = [0.0f32; BLOCK_LENGTH * 2];
    let mut profiler = AudioProfiler::new(BLOCK_CYCLE_BUDGET);
    for _ in 0..MEASURED_BLOCKS {
        profiler.begin_block();
        engine.process_interleaved_profiled(&mut output, 2, &mut profiler);
        profiler.end_block();
        black_box(output[0]);
    }
    profiler.take_snapshot()
}

/// Compile-time environment input tracked by Cargo; no firmware parameter edits.
fn control_divisor() -> u32 {
    // Unset or empty: the model's production divisor.
    let divisor = match option_env!("NOCTUM_BENCH_CONTROL_DIVISOR") {
        None | Some("") => noctum_micro::model::CONTROL_DIVISOR,
        Some(value) => value
            .parse::<u32>()
            .expect("NOCTUM_BENCH_CONTROL_DIVISOR must be an integer"),
    };
    assert!(
        (1..=noctum_core::MAX_CONTROL_DIVISOR).contains(&divisor),
        "NOCTUM_BENCH_CONTROL_DIVISOR is outside 1..=MAX_CONTROL_DIVISOR"
    );
    divisor
}

const fn benchmark_mode() -> &'static str {
    if PROFILING_ENABLED {
        "profiling-enabled"
    } else {
        "production"
    }
}

/// The output-rate reconstruction alone: what `process_interleaved` spends on
/// the build's `RateAdapter` per block, with a stand-in for each rendered frame.
fn measure_rate_adapter() {
    use noctum_core::rate_adapter::RateAdapter;
    let mut adapter = RateAdapter::default();
    let mut output = [0.0_f32; BLOCK_LENGTH * 2];
    let mut total = 0_u64;
    let mut max = 0_u32;
    let mut input = 0.25_f32;
    for _ in 0..MEASURED_BLOCKS {
        let started = DWT::cycle_count();
        for frame in output.chunks_exact_mut(2) {
            if adapter.needs_render() {
                input = black_box(-input);
                adapter.submit((input, 0.5 * input));
            }
            let (left, right) = adapter.output();
            adapter.advance();
            frame[0] = left;
            frame[1] = right;
        }
        let cycles = DWT::cycle_count().wrapping_sub(started);
        black_box(&output);
        total += u64::from(cycles);
        max = max.max(cycles);
    }
    let average = (total / MEASURED_BLOCKS as u64) as u32;
    defmt::info!(
        "benchmark rate-adapter dsp_hz={} block_avg={} block_max={} per_output_frame={} budget_permille={}",
        dsp_rate_hz(),
        average,
        max,
        average / BLOCK_LENGTH as u32,
        average * 1000 / BLOCK_CYCLE_BUDGET
    );
}

fn measure_uninstrumented(
    engine: &mut HardwareSynth,
    output: &mut [f32; BLOCK_LENGTH * 2],
) -> RawTiming {
    let mut timing = RawTiming::new();
    for _ in 0..MEASURED_BLOCKS {
        let started = DWT::cycle_count();
        engine.process_interleaved(output, 2);
        let cycles = DWT::cycle_count().wrapping_sub(started);
        timing.observe(cycles);
        black_box(output[0]);
    }
    timing
}

fn configure_four_notes(engine: &mut HardwareSynth) {
    for note in noctum_micro::model::BENCH_NOTES {
        engine.note_on(note, 1.0);
    }
}

fn configure_single_oscillator_waveform(engine: &mut HardwareSynth, waveform: Waveform) {
    configure_four_notes(engine);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 1.0);
    engine.set_param(
        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
        waveform as u8 as f32,
    );
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.0);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::Mix), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::SubLevel), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::HardSync), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::Slop), 0.0);
}

fn configure_single_oscillator_pulse(engine: &mut HardwareSynth, shape: f32) {
    configure_single_oscillator_waveform(engine, Waveform::Pulse);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), shape);
}

fn configure_self_oscillation(engine: &mut HardwareSynth, oversampling: FilterOversampling) {
    configure_four_notes(engine);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 0.0);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::SubLevel), 0.0);
    engine.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.0);
    engine.set_param(ParamId::Filter(FilterParam::Cutoff), 440.0);
    engine.set_param(ParamId::Filter(FilterParam::Resonance), 1.0);
    engine.set_filter_oversampling(oversampling);
}

fn configure_cutoff_modulation_base(engine: &mut HardwareSynth) {
    configure_single_oscillator_waveform(engine, Waveform::Saw);
    engine.set_param(ParamId::Filter(FilterParam::Cutoff), 1_200.0);
    engine.set_param(ParamId::Filter(FilterParam::Resonance), 0.65);
    engine.set_filter_oversampling(FilterOversampling::Off);
}

fn configure_cutoff_lfo(engine: &mut HardwareSynth) {
    engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
    engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.8);
}

fn configure_dual_oscillator(engine: &mut HardwareSynth) {
    configure_single_oscillator_waveform(engine, Waveform::Saw);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0);
    engine.set_param(
        ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
        Waveform::Saw as u8 as f32,
    );
    engine.set_param(ParamId::hesper(HesperParam::Mix), 0.5);
}

fn configure_active_glide(engine: &mut HardwareSynth) {
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 1.0);
    engine.set_param(
        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
        Waveform::Saw as u8 as f32,
    );
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0);
    engine.set_param(
        ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
        Waveform::Saw as u8 as f32,
    );
    engine.set_param(ParamId::hesper(HesperParam::Mix), 0.5);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide), 1.0);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide), 1.0);
    engine.set_param(
        ParamId::Voice(VoiceParam::GlideMode),
        GlideMode::FixedTime.index() as f32,
    );
    engine.set_param(ParamId::Voice(VoiceParam::GlideEnabled), 1.0);

    engine.note_on(48, 1.0);
    engine.all_notes_off();
    for note in noctum_micro::model::BENCH_NOTES {
        engine.note_on(note, 1.0);
    }
}

fn configure_pwm(engine: &mut HardwareSynth) {
    configure_single_oscillator_pulse(engine, 0.5);
    configure_lfo_route(
        engine,
        ModRoute::Free(0),
        ModDestination::Osc1ShapeMod,
        0.49,
    );
}

fn configure_cutoff_matrix_lfo(engine: &mut HardwareSynth) {
    configure_cutoff_modulation_base(engine);
    configure_lfo_route(
        engine,
        ModRoute::Free(0),
        ModDestination::FilterCutoff,
        0.75,
    );
}

fn configure_lfo_route(
    engine: &mut HardwareSynth,
    route: ModRoute,
    destination: ModDestination,
    amount: f32,
) {
    configure_cutoff_lfo(engine);
    engine.handle_control(ControlMessage::SetModulation {
        target: LayerTarget::Edit,
        slot: route.slot(),
        route: ModMatrixSlot {
            enabled: true,
            source: ModSource::Lfo1,
            destination,
            amount,
        }
        .into(),
    });
}

fn configure_eight_free_routes(engine: &mut HardwareSynth) {
    configure_dual_oscillator(engine);
    for (param, rate) in [
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 2.0),
        (ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate), 3.0),
        (ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate), 5.0),
        (ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Rate), 7.0),
    ] {
        engine.set_param(param, rate);
    }
    for param in [
        ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
        ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Depth),
        ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Depth),
        ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Depth),
    ] {
        engine.set_param(param, 0.8);
    }
    let sources = [
        ModSource::Lfo1,
        ModSource::Lfo2,
        ModSource::Lfo3,
        ModSource::Lfo4,
        ModSource::Env3,
        ModSource::Velocity,
        ModSource::NoteNumber,
        ModSource::Dc,
    ];
    let destinations = [
        ModDestination::Osc1ShapeMod,
        ModDestination::Osc2ShapeMod,
        ModDestination::FilterCutoff,
        ModDestination::FilterResonance,
        ModDestination::OscMix,
        ModDestination::Pan,
        ModDestination::FxParam1,
        ModDestination::FxParam2,
    ];
    for index in 0..8 {
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(index).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: sources[index],
                destination: destinations[index],
                amount: 0.3,
            }
            .into(),
        });
    }
}

fn configure_route_saturation(engine: &mut HardwareSynth) {
    configure_eight_free_routes(engine);
    for (destination_param, destination) in [
        (
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::Osc1Frequency,
        ),
        (
            ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
            ModDestination::Osc2Frequency,
        ),
        (
            ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Destination),
            ModDestination::NoiseLevel,
        ),
        (
            ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Destination),
            ModDestination::SubOscLevel,
        ),
    ] {
        engine.set_param(destination_param, destination.index() as f32);
    }
    engine.set_param(
        ParamId::AuxEnv(AuxEnvParam::Destination),
        ModDestination::FilterAudioMod.index() as f32,
    );
    engine.set_param(ParamId::Env(EnvId::Aux, EnvParam::Amount), 0.5);

    for (source, destination) in [
        (DedicatedModSource::ModWheel, ModDestination::Vca),
        (DedicatedModSource::Pressure, ModDestination::OscMix),
        (DedicatedModSource::Breath, ModDestination::NoiseLevel),
        (DedicatedModSource::Velocity, ModDestination::Pan),
        (DedicatedModSource::Footswitch, ModDestination::FxMix),
    ] {
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Dedicated(source).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: source.source(),
                destination,
                amount: 0.25,
            }
            .into(),
        });
    }
}

/// One-off work that lands in a single block: a note-on, and the silent block
/// that commits an edit-layer switch, with and without keys held.
#[cfg(not(feature = "layers-2"))]
#[inline(never)]
fn measure_bursts(sdram: &mut Sdram) {
    // The two bulk parts of a topology commit, on their own.
    let started = DWT::cycle_count();
    black_box(noctum_hesper::instrument::VoicePool::<
        { noctum_micro::model::VOICE_PACKS },
    >::new(dsp_rate_hz() as f32));
    let pool_new = DWT::cycle_count().wrapping_sub(started);
    for held in [0_usize, 1, noctum_micro::model::BENCH_NOTES.len()] {
        let effects_memory = sdram
            .allocate_f32(EFFECTS_SAMPLES)
            .expect("SDRAM effects allocation failed");
        let mut engine = HardwareSynth::new_with_effects_memory(SAMPLE_RATE_HZ, effects_memory)
            .expect("benchmark effects-memory layout is valid");
        configure_benchmark_defaults(&mut engine);
        apply_layer_patch(&mut engine, u1_001_patch());
        let mut output = [0.0f32; BLOCK_LENGTH * 2];
        engine.process_interleaved(&mut output, 2);
        let mut note_max = 0_u32;
        let mut note_total = 0_u32;
        for &note in &noctum_micro::model::BENCH_NOTES[..held] {
            let started = DWT::cycle_count();
            engine.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
            let cycles = DWT::cycle_count().wrapping_sub(started);
            note_total += cycles;
            note_max = note_max.max(cycles);
        }
        for _ in 0..WARMUP_BLOCKS {
            engine.process_interleaved(&mut output, 2);
        }
        // Same mode and split point: the patch is applied to the live voices.
        let patch = Patch {
            layer_a: u1_001_patch(),
            ..Patch::default()
        };
        let started = DWT::cycle_count();
        engine.apply_patch_owned(patch);
        let apply_in_place = DWT::cycle_count().wrapping_sub(started);
        engine.handle_control(ControlMessage::SetEditLayer(
            noctum_hesper::instrument::LayerId::B.into(),
        ));
        let mut commit = 0_u32;
        for _ in 0..24 {
            let started = DWT::cycle_count();
            engine.process_interleaved(&mut output, 2);
            commit = commit.max(DWT::cycle_count().wrapping_sub(started));
            black_box(output[0]);
        }
        defmt::info!(
            "benchmark bursts held={} note_on_total={} note_on_max={} apply_in_place={} pool_new={} commit_block={}",
            held,
            note_total,
            note_max,
            apply_in_place,
            pool_new,
            commit
        );
    }
}

#[inline(never)]
fn run_effect_transition_scenario(sdram: &mut Sdram) {
    let effects_memory = sdram
        .allocate_f32(EFFECTS_SAMPLES)
        .expect("SDRAM effects allocation failed");
    let mut engine = HardwareSynth::new_with_effects_memory(SAMPLE_RATE_HZ, effects_memory)
        .expect("benchmark effects-memory layout is valid");
    configure_benchmark_defaults(&mut engine);
    configure_single_oscillator_waveform(&mut engine, Waveform::Saw);
    configure_effect(&mut engine, EffectType::Reverb);
    let mut output = [0.0f32; BLOCK_LENGTH * 2];
    for _ in 0..WARMUP_BLOCKS {
        engine.process_interleaved(&mut output, 2);
    }

    let mut timing = RawTiming::new();
    for block in 0..MEASURED_BLOCKS {
        let started = DWT::cycle_count();
        let effect = if block & 1 == 0 {
            EffectType::DelayMono
        } else {
            EffectType::Reverb
        };
        engine.set_param(ParamId::Effect(EffectParam::Type), effect.index() as f32);
        engine.set_param(
            ParamId::Effect(EffectParam::Param1),
            (block & 31) as f32 / 31.0,
        );
        engine.set_param(
            ParamId::Effect(EffectParam::Param2),
            ((block + 11) & 31) as f32 / 31.0,
        );
        engine.process_interleaved(&mut output, 2);
        timing.observe(DWT::cycle_count().wrapping_sub(started));
        black_box(output[0]);
    }
    report_raw_case(
        "effect-transition-control-stress",
        timing,
        "controls_and_engine",
        engine.active_voice_count(),
    );
}

#[inline(never)]
fn run_control_burst_scenario(
    sdram: &mut Sdram,
    name: &'static str,
    count: usize,
    modulation_routes: bool,
) {
    let effects_memory = sdram
        .allocate_f32(EFFECTS_SAMPLES)
        .expect("SDRAM effects allocation failed");
    let mut engine = HardwareSynth::new_with_effects_memory(SAMPLE_RATE_HZ, effects_memory)
        .expect("benchmark effects-memory layout is valid");
    configure_benchmark_defaults(&mut engine);
    configure_route_saturation(&mut engine);
    configure_effect(&mut engine, EffectType::Reverb);

    let controls = ControlQueue::new();
    let mut adaptive_budget = AdaptiveControlBudget::new();
    let mut output = [0.0f32; BLOCK_LENGTH * 2];
    for _ in 0..WARMUP_BLOCKS {
        run_adaptive_block(&mut engine, &controls, &mut adaptive_budget, &mut output);
    }

    let params = [
        ParamId::Filter(FilterParam::Cutoff),
        ParamId::Filter(FilterParam::Resonance),
        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
        ParamId::Effect(EffectParam::Param1),
        ParamId::Effect(EffectParam::Param2),
        ParamId::hesper(HesperParam::Mix),
        ParamId::Amp(AmpParam::PanSpread),
        ParamId::Layer(LayerParam::ProgramVolume),
    ];
    let mut timing = RawTiming::new();
    let mut control_max = 0_u32;
    let mut control_total = 0_u64;
    for block in 0..MEASURED_BLOCKS {
        let started = DWT::cycle_count();
        let value = if block & 1 == 0 { 0.49 } else { 0.51 };
        for index in 0..count {
            let command = if modulation_routes {
                ModulationParam::Amount(value).message(LayerTarget::Edit, ModRoute::Free(index))
            } else {
                ControlMessage::edit_param(params[index], value)
            };
            assert!(controls.try_send(command).is_ok());
        }
        let controls_started = DWT::cycle_count();
        let drained = run_adaptive_block(&mut engine, &controls, &mut adaptive_budget, &mut output);
        let control_cycles = DWT::cycle_count().wrapping_sub(controls_started);
        control_total += u64::from(control_cycles);
        control_max = control_max.max(control_cycles);
        timing.observe(DWT::cycle_count().wrapping_sub(started));
        black_box((output[0], drained));
    }
    report_raw_case(
        name,
        timing,
        "controls_and_engine",
        engine.active_voice_count(),
    );
    defmt::info!(
        "control-cost {} count={} avg={} max={} per_message_avg={}",
        name,
        count,
        (control_total / MEASURED_BLOCKS as u64) as u32,
        control_max,
        (control_total / (MEASURED_BLOCKS * count) as u64) as u32
    );
}

fn run_adaptive_block(
    engine: &mut HardwareSynth,
    controls: &ControlQueue,
    adaptive_budget: &mut AdaptiveControlBudget,
    output: &mut [f32; BLOCK_LENGTH * 2],
) -> u32 {
    let work_started = DWT::cycle_count();
    if let Ok(command) = controls.try_receive() {
        engine.handle_control(command);
    }
    let extras_started = DWT::cycle_count();
    let effective_budget = adaptive_budget.effective_budget(
        extras_started.wrapping_sub(work_started),
        BLOCK_CYCLE_BUDGET,
    );
    while DWT::cycle_count().wrapping_sub(extras_started) < effective_budget {
        let Ok(command) = controls.try_receive() else {
            break;
        };
        engine.handle_control(command);
    }
    let render_started = DWT::cycle_count();
    engine.process_interleaved(output, 2);
    let work_finished = DWT::cycle_count();
    adaptive_budget.observe_render(work_finished.wrapping_sub(render_started));
    work_finished.wrapping_sub(work_started)
}

fn configure_modulation_heavy(engine: &mut HardwareSynth) {
    engine.set_param(ParamId::Filter(FilterParam::Cutoff), 1_200.0);
    engine.set_param(ParamId::Filter(FilterParam::Resonance), 0.65);
    engine.set_filter_oversampling(FilterOversampling::Off);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0);
    engine.set_param(ParamId::hesper(HesperParam::Mix), 0.5);
    engine.set_param(ParamId::hesper(HesperParam::SubLevel), 0.2);
    engine.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.15);
    engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
    engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.8);
    engine.handle_control(ControlMessage::SetModulation {
        target: LayerTarget::Edit,
        slot: ModRoute::Free(0).slot(),
        route: ModMatrixSlot {
            enabled: true,
            source: ModSource::Lfo1,
            destination: ModDestination::FilterCutoff,
            amount: 0.75,
        }
        .into(),
    });
}

fn configure_effect(engine: &mut HardwareSynth, effect: EffectType) {
    engine.set_filter_oversampling(FilterOversampling::Off);
    engine.set_param(ParamId::Effect(EffectParam::Enabled), 1.0);
    engine.set_param(ParamId::Effect(EffectParam::Type), effect.index() as f32);
    engine.set_param(ParamId::Effect(EffectParam::Mix), 0.5);
    engine.set_param(ParamId::Effect(EffectParam::ClockSync), 0.0);
    engine.set_param(ParamId::Effect(EffectParam::Param1), 0.5);
    engine.set_param(ParamId::Effect(EffectParam::Param2), 0.5);
}

fn configure_worst_case(engine: &mut HardwareSynth) {
    configure_modulation_heavy(engine);
    engine.set_param(ParamId::Filter(FilterParam::Cutoff), 440.0);
    engine.set_param(ParamId::Filter(FilterParam::Resonance), 1.0);
    engine.set_filter_oversampling(FilterOversampling::Off);
    engine.set_param(ParamId::Effect(EffectParam::Enabled), 1.0);
    engine.set_param(
        ParamId::Effect(EffectParam::Type),
        EffectType::Reverb.index() as f32,
    );
    engine.set_param(ParamId::Effect(EffectParam::Mix), 0.5);
    engine.set_param(ParamId::Effect(EffectParam::Param1), 0.8);
    engine.set_param(ParamId::Effect(EffectParam::Param2), 0.6);
}

const RAW_HISTOGRAM_BINS: usize = 128;
const RAW_HISTOGRAM_RANGE: u32 = BLOCK_CYCLE_BUDGET * 5 / 4;

struct RawTiming {
    total: u64,
    blocks: u32,
    maximum: u32,
    overruns: u32,
    histogram: [u16; RAW_HISTOGRAM_BINS],
}

impl RawTiming {
    const fn new() -> Self {
        Self {
            total: 0,
            blocks: 0,
            maximum: 0,
            overruns: 0,
            histogram: [0; RAW_HISTOGRAM_BINS],
        }
    }

    fn observe(&mut self, cycles: u32) {
        self.total += u64::from(cycles);
        self.blocks += 1;
        self.maximum = self.maximum.max(cycles);
        self.overruns += u32::from(cycles > BLOCK_CYCLE_BUDGET);
        let bin = ((u64::from(cycles.min(RAW_HISTOGRAM_RANGE)) * RAW_HISTOGRAM_BINS as u64)
            / u64::from(RAW_HISTOGRAM_RANGE))
        .min((RAW_HISTOGRAM_BINS - 1) as u64) as usize;
        self.histogram[bin] = self.histogram[bin].saturating_add(1);
    }

    fn average(&self) -> u32 {
        (self.total / u64::from(self.blocks.max(1))) as u32
    }

    fn quantile(&self, percentile: u32) -> u32 {
        let target = (u64::from(self.blocks) * u64::from(percentile) + 99) / 100;
        let mut cumulative = 0u64;
        for (index, count) in self.histogram.iter().enumerate() {
            cumulative += u64::from(*count);
            if cumulative >= target {
                return ((index as u64 + 1) * u64::from(RAW_HISTOGRAM_RANGE)
                    / RAW_HISTOGRAM_BINS as u64) as u32;
            }
        }
        RAW_HISTOGRAM_RANGE
    }
}

fn budget_permille(cycles: u32) -> u32 {
    (u64::from(cycles) * 1_000 / u64::from(BLOCK_CYCLE_BUDGET)) as u32
}

#[cfg(feature = "audio-profiling")]
fn report_profiled_case(name: &str, snapshot: Snapshot) {
    let average = snapshot.stage_average;
    let worst = snapshot.stage_worst_block;
    defmt::info!(
        "profiled case={} scope=engine build=profiling-enabled avg={} max={} avg_budget_permille={} max_budget_permille={} overruns={}",
        name,
        snapshot.block_average,
        snapshot.block_max,
        budget_permille(snapshot.block_average),
        budget_permille(snapshot.block_max),
        snapshot.overruns
    );
    defmt::info!(
        "stage avg env_mod={} osc={} filter={} amp_pan={} effects={} output={}",
        average[RenderStage::EnvelopesAndModulation.index()],
        average[RenderStage::Oscillators.index()],
        average[RenderStage::Filter.index()],
        average[RenderStage::AmplifierAndPan.index()],
        average[RenderStage::Effects.index()],
        average[RenderStage::MasterOutput.index()]
    );
    defmt::info!(
        "modulation avg envelopes={} lfo_control={} lfo_generation={} audio_routes={}",
        average[RenderStage::EnvelopeAdvance.index()],
        average[RenderStage::LfoControlRouting.index()],
        average[RenderStage::LfoGeneration.index()],
        average[RenderStage::AudioModulationRouting.index()]
    );
    defmt::info!(
        "oscillator avg control={} waveform={} mix={}",
        average[RenderStage::OscillatorControl.index()],
        average[RenderStage::OscillatorWaveform.index()],
        average[RenderStage::OscillatorMix.index()]
    );
    defmt::info!(
        "stage worst env_mod={} osc={} filter={} amp_pan={} effects={} output={}",
        worst[RenderStage::EnvelopesAndModulation.index()],
        worst[RenderStage::Oscillators.index()],
        worst[RenderStage::Filter.index()],
        worst[RenderStage::AmplifierAndPan.index()],
        worst[RenderStage::Effects.index()],
        worst[RenderStage::MasterOutput.index()]
    );
    defmt::info!(
        "modulation worst envelopes={} lfo_control={} lfo_generation={} audio_routes={}",
        worst[RenderStage::EnvelopeAdvance.index()],
        worst[RenderStage::LfoControlRouting.index()],
        worst[RenderStage::LfoGeneration.index()],
        worst[RenderStage::AudioModulationRouting.index()]
    );
    defmt::info!(
        "oscillator worst control={} waveform={} mix={}",
        worst[RenderStage::OscillatorControl.index()],
        worst[RenderStage::OscillatorWaveform.index()],
        worst[RenderStage::OscillatorMix.index()]
    );
    defmt::info!(
        "effects avg prepare={} combs={} allpasses={} mix={}",
        average[RenderStage::EffectsPreparation.index()],
        average[RenderStage::ReverbCombs.index()],
        average[RenderStage::ReverbAllpasses.index()],
        average[RenderStage::EffectsMix.index()]
    );
    defmt::info!(
        "effects worst prepare={} combs={} allpasses={} mix={}",
        worst[RenderStage::EffectsPreparation.index()],
        worst[RenderStage::ReverbCombs.index()],
        worst[RenderStage::ReverbAllpasses.index()],
        worst[RenderStage::EffectsMix.index()]
    );
}

fn report_raw_case(name: &str, raw: RawTiming, scope: &str, voices: usize) {
    defmt::info!(
        "benchmark {} raw_avg={} raw_p95={} raw_p99={} raw_max={} raw_max_permille={} headroom={} raw_overruns={} scope={} build={} profiling_hooks={} control_divisor={} voices={}",
        name,
        raw.average(),
        raw.quantile(95),
        raw.quantile(99),
        raw.maximum,
        budget_permille(raw.maximum),
        BLOCK_CYCLE_BUDGET.saturating_sub(raw.maximum),
        raw.overruns,
        scope,
        benchmark_mode(),
        PROFILING_ENABLED,
        control_divisor(),
        voices
    );
}

/// The rate the engine renders at for this build's rate feature.
fn dsp_rate_hz() -> u32 {
    noctum_core::rate_adapter::RateAdapter::internal_sample_rate(SAMPLE_RATE_HZ) as u32
}
