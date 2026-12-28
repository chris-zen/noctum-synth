use std::hint::black_box;

use noctum::bench::{
    BenchEngine, SAMPLE_RATE_HZ, budget_ns, flush_stdout, init, measure_profiled,
    measure_uninstrumented, measured_blocks, new_engine, output_buffer, period_frames,
    profiled_blocks, report_case, report_raw_case, warm_up, warmup_blocks,
};
use noctum::profiling::AudioProfiler;
use noctum_core::dsp::{FilterOversampling, FilterType, Waveform};
use noctum_hesper::instrument::{
    AmpParam, AuxEnvParam, ControlMessage, DedicatedModSource, EffectParam, EffectType, EnvId,
    EnvParam, FilterParam, GlideMode, HesperParam, LayerParam, LayerPatch, LayerTarget, LfoParam,
    LfoSlot, ModDestination, ModMatrixSlot, ModRoute, ModSource, ModulationParam, OscParam,
    OscSlot, ParamId, Patch, VoiceParam,
};

fn main() {
    // `bench-dsp [--threads N]`
    init();
    let period = period_frames();
    let budget = budget_ns(period);
    let warmup = warmup_blocks(period);
    let measured = measured_blocks(period);
    let profiled = profiled_blocks(period);
    println!(
        "Raspberry Pi DSP benchmark sample_rate_hz={SAMPLE_RATE_HZ} period_frames={period} budget_ns={budget} warmup_blocks={warmup} measured_blocks={measured} profiled_blocks={profiled}"
    );
    flush_stdout();

    run_scenario(period, budget, "idle", |_| {});
    run_scenario(
        period,
        budget,
        "four-note-dual-oscillator-glide",
        configure_active_glide,
    );
    run_scenario(period, budget, "one-note-default", |engine| {
        engine.note_on(60, 1.0)
    });
    run_scenario(period, budget, "U1-001-one-note", |engine| {
        apply_layer_patch(engine, u1_001_patch());
        engine.note_on(60, 1.0);
    });
    run_scenario(period, budget, "U1-001-four-notes", |engine| {
        apply_layer_patch(engine, u1_001_patch());
        configure_four_notes(engine);
    });
    run_scenario(period, budget, "U1-001-four-notes-effects-off", |engine| {
        let mut patch = u1_001_patch();
        patch.effects.enabled = false;
        apply_layer_patch(engine, patch);
        configure_four_notes(engine);
    });
    run_scenario(
        period,
        budget,
        "U1-001-four-notes-flat-osc1-shape",
        |engine| {
            let mut patch = u1_001_patch();
            patch.osc1.shape_mod = 0.0;
            patch.lfos[3].depth = 0.0;
            patch.lfos[3].destination = ModDestination::Off;
            apply_layer_patch(engine, patch);
            configure_four_notes(engine);
        },
    );
    run_scenario(
        period,
        budget,
        "U1-001-four-notes-static-filter",
        |engine| {
            let mut patch = u1_001_patch();
            patch.filter.key_track = 0.0;
            patch.filter.velocity = 0.0;
            apply_layer_patch(engine, patch);
            configure_four_notes(engine);
        },
    );
    run_scenario(
        period,
        budget,
        "U1-001-four-notes-no-modulation",
        |engine| {
            let mut patch = u1_001_patch();
            for lfo in &mut patch.lfos {
                lfo.depth = 0.0;
                lfo.destination = ModDestination::Off;
            }
            patch.mod_matrix = Default::default();
            apply_layer_patch(engine, patch);
            configure_four_notes(engine);
        },
    );
    for (name, waveform) in [
        ("four-note-osc1-saw", Waveform::Saw),
        ("four-note-osc1-triangle", Waveform::Triangle),
    ] {
        run_scenario(period, budget, name, |engine| {
            configure_single_oscillator_waveform(engine, waveform)
        });
    }
    run_scenario(period, budget, "four-note-osc1-sawtri", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::SawTri);
        engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.5);
    });
    for (name, shape) in [
        ("four-note-osc1-pulse-square", 0.0),
        ("four-note-osc1-pulse-wide", 0.5),
        ("four-note-osc1-pulse-extreme", 1.0),
    ] {
        run_scenario(period, budget, name, |engine| {
            configure_single_oscillator_pulse(engine, shape)
        });
    }
    run_scenario(
        period,
        budget,
        "four-note-osc1-pulse-lfo-unrouted",
        |engine| {
            configure_single_oscillator_pulse(engine, 0.5);
            engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
            engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
        },
    );
    run_scenario(
        period,
        budget,
        "four-note-osc1-pulse-direct-pwm",
        |engine| {
            configure_single_oscillator_pulse(engine, 0.5);
            engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
            engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
            engine.set_param(
                ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                ModDestination::Osc1ShapeMod.index() as f32,
            );
        },
    );
    run_scenario(period, budget, "four-note-osc1-pulse-dc-shape", |engine| {
        configure_single_oscillator_pulse(engine, 0.5);
        set_route(
            engine,
            ModRoute::Free(0),
            ModSource::Dc,
            ModDestination::Osc1ShapeMod,
            0.49,
        );
    });
    run_scenario(period, budget, "four-note-osc1-pulse-pwm", configure_pwm);
    run_scenario(
        period,
        budget,
        "four-note-dual-oscillator",
        configure_dual_oscillator,
    );
    run_scenario(period, budget, "four-note-hard-sync", |engine| {
        configure_dual_oscillator(engine);
        engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch), 84.0);
        engine.set_param(ParamId::hesper(HesperParam::HardSync), 1.0);
    });
    run_scenario(period, budget, "four-lane-divergent-mips", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Saw);
        engine.all_notes_off();
        for note in [24, 48, 72, 96] {
            engine.note_on(note, 1.0);
        }
    });
    run_scenario(period, budget, "four-note-pitch-mip-crossing", |engine| {
        configure_single_oscillator_waveform(engine, Waveform::Saw);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 997.0);
        engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 1.0);
        engine.set_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
            ModDestination::Osc1Frequency.index() as f32,
        );
    });
    run_scenario(
        period,
        budget,
        "four-note-filter-static",
        configure_cutoff_modulation_base,
    );
    run_scenario(period, budget, "four-note-filter-lfo-unrouted", |engine| {
        configure_cutoff_modulation_base(engine);
        configure_cutoff_lfo(engine);
    });
    run_scenario(period, budget, "four-note-filter-cutoff-dc", |engine| {
        configure_cutoff_modulation_base(engine);
        set_route(
            engine,
            ModRoute::Free(0),
            ModSource::Dc,
            ModDestination::FilterCutoff,
            0.75,
        );
    });
    run_scenario(
        period,
        budget,
        "four-note-filter-cutoff-direct-lfo",
        |engine| {
            configure_cutoff_modulation_base(engine);
            configure_cutoff_lfo(engine);
            engine.set_param(
                ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                ModDestination::FilterCutoff.index() as f32,
            );
        },
    );
    run_scenario(
        period,
        budget,
        "four-note-filter-cutoff-matrix-lfo",
        configure_cutoff_matrix_lfo,
    );
    for (name, configure) in [
        (
            "four-note-saw-reverb",
            configure_saw as fn(&mut BenchEngine),
        ),
        ("four-note-triangle-reverb", configure_triangle),
        ("four-note-pwm-reverb", configure_pwm),
        ("four-note-cutoff-lfo-reverb", configure_cutoff_matrix_lfo),
        (
            "four-note-dual-oscillator-reverb",
            configure_dual_oscillator,
        ),
    ] {
        run_scenario(period, budget, name, |engine| {
            configure(engine);
            configure_effect(engine, EffectType::Reverb);
        });
    }
    for destination in [
        ModDestination::FxMix,
        ModDestination::FxParam1,
        ModDestination::FxParam2,
    ] {
        run_scenario(period, budget, destination.name(), |engine| {
            configure_single_oscillator_waveform(engine, Waveform::Saw);
            configure_effect(engine, EffectType::Reverb);
            configure_lfo_route(engine, ModRoute::Free(0), destination, 0.75);
        });
    }
    run_scenario(
        period,
        budget,
        "four-note-eight-free-routes-reverb",
        |engine| {
            configure_eight_free_routes(engine);
            configure_effect(engine, EffectType::Reverb);
        },
    );
    run_scenario(
        period,
        budget,
        "four-note-route-saturation-reverb",
        |engine| {
            configure_route_saturation(engine);
            configure_effect(engine, EffectType::Reverb);
        },
    );
    run_effect_transition_scenario(period, budget);
    for (name, oversampling) in [
        ("four-note-self-oscillation-off", FilterOversampling::Off),
        ("four-note-self-oscillation-x2", FilterOversampling::X2),
    ] {
        run_scenario(period, budget, name, |engine| {
            configure_self_oscillation(engine, oversampling)
        });
    }
    run_scenario(period, budget, "four-note-modulation-heavy", |engine| {
        configure_four_notes(engine);
        configure_modulation_heavy(engine);
    });
    for effect in EffectType::ALL {
        run_scenario(period, budget, effect.name(), |engine| {
            configure_four_notes(engine);
            configure_effect(engine, effect);
        });
    }
    run_scenario(period, budget, "representative-worst-case-off", |engine| {
        configure_four_notes(engine);
        configure_worst_case(engine);
    });
    for (name, count) in [
        ("control-burst-params-1", 1),
        ("control-burst-params-2", 2),
        ("control-burst-params-4", 4),
        ("control-burst-params-8", 8),
    ] {
        run_control_burst_scenario(period, budget, name, count, false);
    }
    for (name, count) in [
        ("control-burst-routes-1", 1),
        ("control-burst-routes-2", 2),
        ("control-burst-routes-4", 4),
        ("control-burst-routes-8", 8),
    ] {
        run_control_burst_scenario(period, budget, name, count, true);
    }
    println!("Raspberry Pi DSP benchmark complete");
}

fn run_scenario(period: u32, budget: u32, name: &str, configure: impl FnOnce(&mut BenchEngine)) {
    let warmup = warmup_blocks(period);
    let measured = measured_blocks(period);
    let profiled = profiled_blocks(period);
    println!("scenario start {name}");
    flush_stdout();
    let mut engine = new_engine();
    configure_benchmark_defaults(&mut engine);
    configure(&mut engine);
    let mut output = output_buffer(period);
    warm_up(&mut engine, &mut output, warmup);
    let raw = measure_uninstrumented(&mut engine, &mut output, measured, budget);
    let snapshot = measure_profiled(&mut engine, &mut output, profiled, budget);
    report_case(name, &raw, snapshot, budget);
    flush_stdout();
}

fn configure_benchmark_defaults(engine: &mut BenchEngine) {
    engine.set_filter_type(FilterType::default());
    engine.set_filter_oversampling(FilterOversampling::Off);
}

fn apply_layer_patch(engine: &mut BenchEngine, layer_a: LayerPatch) {
    engine.apply_patch(&Patch {
        layer_a,
        ..Patch::default()
    });
}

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
    for (index, source, destination, amount) in [
        (0, ModSource::Lfo1, ModDestination::OscAllFrequency, 0.0),
        (1, ModSource::Lfo2, ModDestination::Osc2ShapeMod, 0.0),
        (7, ModSource::ModWheel, ModDestination::Vca, 0.015_748_024),
    ] {
        let route = &mut patch.mod_matrix.free_slots[index];
        route.enabled = true;
        route.source = source;
        route.destination = destination;
        route.amount = amount;
    }
    for (index, destination, amount) in [
        (0, ModDestination::OscSlop, 0.338_582_63),
        (1, ModDestination::EnvAllRelease, 0.007_874_012),
        (3, ModDestination::EnvAllRelease, 0.007_874_012),
    ] {
        let route = &mut patch.mod_matrix.dedicated[index];
        route.enabled = true;
        route.destination = destination;
        route.amount = amount;
    }
    patch.effects.enabled = true;
    patch.effects.effect_type = EffectType::Bbd;
    patch.effects.mix = 0.0;
    patch.effects.clock_sync = false;
    patch.effects.param1 = 0.333_333_34;
    patch.effects.param2 = 0.377_952_75;
    patch.program_volume = 1.0;
    patch
}

fn configure_four_notes(engine: &mut BenchEngine) {
    for note in [60, 64, 67, 72] {
        engine.note_on(note, 1.0);
    }
}
fn configure_saw(engine: &mut BenchEngine) {
    configure_single_oscillator_waveform(engine, Waveform::Saw);
}
fn configure_triangle(engine: &mut BenchEngine) {
    configure_single_oscillator_waveform(engine, Waveform::Triangle);
}
fn configure_single_oscillator_waveform(engine: &mut BenchEngine, waveform: Waveform) {
    configure_four_notes(engine);
    for (param, value) in [
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 1.0),
        (
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
            waveform as u8 as f32,
        ),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.0),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0),
        (ParamId::hesper(HesperParam::Mix), 0.0),
        (ParamId::hesper(HesperParam::SubLevel), 0.0),
        (ParamId::hesper(HesperParam::NoiseLevel), 0.0),
        (ParamId::hesper(HesperParam::HardSync), 0.0),
        (ParamId::hesper(HesperParam::Slop), 0.0),
    ] {
        engine.set_param(param, value);
    }
}
fn configure_single_oscillator_pulse(engine: &mut BenchEngine, shape: f32) {
    configure_single_oscillator_waveform(engine, Waveform::Pulse);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), shape);
}
fn configure_self_oscillation(engine: &mut BenchEngine, oversampling: FilterOversampling) {
    configure_four_notes(engine);
    for param in [
        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
        ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
        ParamId::hesper(HesperParam::SubLevel),
        ParamId::hesper(HesperParam::NoiseLevel),
    ] {
        engine.set_param(param, 0.0);
    }
    engine.set_param(ParamId::Filter(FilterParam::Cutoff), 440.0);
    engine.set_param(ParamId::Filter(FilterParam::Resonance), 1.0);
    engine.set_filter_oversampling(oversampling);
}
fn configure_cutoff_modulation_base(engine: &mut BenchEngine) {
    configure_saw(engine);
    engine.set_param(ParamId::Filter(FilterParam::Cutoff), 1_200.0);
    engine.set_param(ParamId::Filter(FilterParam::Resonance), 0.65);
    engine.set_filter_oversampling(FilterOversampling::Off);
}
fn configure_cutoff_lfo(engine: &mut BenchEngine) {
    engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0);
    engine.set_param(ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.8);
}
fn configure_dual_oscillator(engine: &mut BenchEngine) {
    configure_saw(engine);
    engine.set_param(ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0);
    engine.set_param(
        ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
        Waveform::Saw as u8 as f32,
    );
    engine.set_param(ParamId::hesper(HesperParam::Mix), 0.5);
}
fn configure_active_glide(engine: &mut BenchEngine) {
    for (param, value) in [
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled), 1.0),
        (
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
            Waveform::Saw as u8 as f32,
        ),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0),
        (
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
            Waveform::Saw as u8 as f32,
        ),
        (ParamId::hesper(HesperParam::Mix), 0.5),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide), 1.0),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide), 1.0),
        (
            ParamId::Voice(VoiceParam::GlideMode),
            GlideMode::FixedTime.index() as f32,
        ),
        (ParamId::Voice(VoiceParam::GlideEnabled), 1.0),
    ] {
        engine.set_param(param, value);
    }
    engine.note_on(48, 1.0);
    engine.all_notes_off();
    configure_four_notes(engine);
}
fn configure_pwm(engine: &mut BenchEngine) {
    configure_single_oscillator_pulse(engine, 0.5);
    configure_lfo_route(
        engine,
        ModRoute::Free(0),
        ModDestination::Osc1ShapeMod,
        0.49,
    );
}
fn configure_cutoff_matrix_lfo(engine: &mut BenchEngine) {
    configure_cutoff_modulation_base(engine);
    configure_lfo_route(
        engine,
        ModRoute::Free(0),
        ModDestination::FilterCutoff,
        0.75,
    );
}
fn configure_lfo_route(
    engine: &mut BenchEngine,
    route: ModRoute,
    destination: ModDestination,
    amount: f32,
) {
    configure_cutoff_lfo(engine);
    set_route(engine, route, ModSource::Lfo1, destination, amount);
}
fn set_route(
    engine: &mut BenchEngine,
    route: ModRoute,
    source: ModSource,
    destination: ModDestination,
    amount: f32,
) {
    engine.handle_control(ControlMessage::SetModulation {
        target: LayerTarget::Edit,
        slot: route.slot(),
        route: ModMatrixSlot {
            enabled: true,
            source,
            destination,
            amount,
        }
        .into(),
    });
}
fn configure_eight_free_routes(engine: &mut BenchEngine) {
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
    for (index, source, destination) in [
        (0, ModSource::Lfo1, ModDestination::Osc1ShapeMod),
        (1, ModSource::Lfo2, ModDestination::Osc2ShapeMod),
        (2, ModSource::Lfo3, ModDestination::FilterCutoff),
        (3, ModSource::Lfo4, ModDestination::FilterResonance),
        (4, ModSource::Env3, ModDestination::OscMix),
        (5, ModSource::Velocity, ModDestination::Pan),
        (6, ModSource::NoteNumber, ModDestination::FxParam1),
        (7, ModSource::Dc, ModDestination::FxParam2),
    ] {
        set_route(engine, ModRoute::Free(index), source, destination, 0.3);
    }
}
fn configure_route_saturation(engine: &mut BenchEngine) {
    configure_eight_free_routes(engine);
    for (param, destination) in [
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
        engine.set_param(param, destination.index() as f32);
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
        set_route(
            engine,
            ModRoute::Dedicated(source),
            source.source(),
            destination,
            0.25,
        );
    }
}
fn configure_modulation_heavy(engine: &mut BenchEngine) {
    for (param, value) in [
        (ParamId::Filter(FilterParam::Cutoff), 1_200.0),
        (ParamId::Filter(FilterParam::Resonance), 0.65),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0),
        (ParamId::hesper(HesperParam::Mix), 0.5),
        (ParamId::hesper(HesperParam::SubLevel), 0.2),
        (ParamId::hesper(HesperParam::NoiseLevel), 0.15),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0),
        (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.8),
    ] {
        engine.set_param(param, value);
    }
    engine.set_filter_oversampling(FilterOversampling::Off);
    set_route(
        engine,
        ModRoute::Free(0),
        ModSource::Lfo1,
        ModDestination::FilterCutoff,
        0.75,
    );
}
fn configure_effect(engine: &mut BenchEngine, effect: EffectType) {
    engine.set_filter_oversampling(FilterOversampling::Off);
    for (param, value) in [
        (ParamId::Effect(EffectParam::Enabled), 1.0),
        (ParamId::Effect(EffectParam::Type), effect.index() as f32),
        (ParamId::Effect(EffectParam::Mix), 0.5),
        (ParamId::Effect(EffectParam::ClockSync), 0.0),
        (ParamId::Effect(EffectParam::Param1), 0.5),
        (ParamId::Effect(EffectParam::Param2), 0.5),
    ] {
        engine.set_param(param, value);
    }
}
fn configure_worst_case(engine: &mut BenchEngine) {
    configure_modulation_heavy(engine);
    for (param, value) in [
        (ParamId::Filter(FilterParam::Cutoff), 440.0),
        (ParamId::Filter(FilterParam::Resonance), 1.0),
        (ParamId::Effect(EffectParam::Enabled), 1.0),
        (
            ParamId::Effect(EffectParam::Type),
            EffectType::Reverb.index() as f32,
        ),
        (ParamId::Effect(EffectParam::Mix), 0.5),
        (ParamId::Effect(EffectParam::Param1), 0.8),
        (ParamId::Effect(EffectParam::Param2), 0.6),
    ] {
        engine.set_param(param, value);
    }
    engine.set_filter_oversampling(FilterOversampling::Off);
}

fn run_effect_transition_scenario(period: u32, budget: u32) {
    let warmup = warmup_blocks(period);
    let measured = measured_blocks(period);
    let profiled = profiled_blocks(period);
    println!("scenario start effect-transition-control-stress");
    flush_stdout();
    let mut engine = new_engine();
    configure_benchmark_defaults(&mut engine);
    configure_saw(&mut engine);
    configure_effect(&mut engine, EffectType::Reverb);
    let mut output = output_buffer(period);
    warm_up(&mut engine, &mut output, warmup);
    let mut raw = noctum::RawTiming::new(budget);
    for block in 0..measured {
        raw.render(&mut engine, &mut output, |engine| {
            transition_effect(engine, block)
        });
    }
    report_raw_case("effect-transition-control-stress", &raw, budget);
    let mut profiler = AudioProfiler::new(budget);
    for block in 0..profiled {
        profiler.begin_block();
        transition_effect(&mut engine, block);
        engine.process_interleaved_profiled(&mut output, 2, &mut profiler);
        profiler.end_block();
        black_box(output[0]);
    }
    noctum::report_profile_snapshot(
        "effect-transition-control-stress",
        &profiler.take_snapshot(),
        budget,
    );
    flush_stdout();
}

fn transition_effect(engine: &mut BenchEngine, block: usize) {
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
}

fn run_control_burst_scenario(
    period: u32,
    budget: u32,
    name: &str,
    count: usize,
    modulation_routes: bool,
) {
    let warmup = warmup_blocks(period);
    let measured = measured_blocks(period);
    let profiled = profiled_blocks(period);
    println!("scenario start {name}");
    flush_stdout();
    let mut engine = new_engine();
    configure_benchmark_defaults(&mut engine);
    configure_route_saturation(&mut engine);
    configure_effect(&mut engine, EffectType::Reverb);
    let mut output = output_buffer(period);
    warm_up(&mut engine, &mut output, warmup);
    let mut raw = noctum::RawTiming::new(budget);
    for block in 0..measured {
        raw.render(&mut engine, &mut output, |engine| {
            handle_control_burst(engine, block, count, modulation_routes)
        });
    }
    report_raw_case(name, &raw, budget);
    let mut profiler = AudioProfiler::new(budget);
    for block in 0..profiled {
        profiler.begin_block();
        handle_control_burst(&mut engine, block, count, modulation_routes);
        engine.process_interleaved_profiled(&mut output, 2, &mut profiler);
        profiler.end_block();
        black_box(output[0]);
    }
    noctum::report_profile_snapshot(name, &profiler.take_snapshot(), budget);
    flush_stdout();
}

fn handle_control_burst(
    engine: &mut BenchEngine,
    block: usize,
    count: usize,
    modulation_routes: bool,
) {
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
    let value = if block & 1 == 0 { 0.49 } else { 0.51 };
    for index in 0..count {
        let command = if modulation_routes {
            ModulationParam::Amount(value).message(LayerTarget::Edit, ModRoute::Free(index))
        } else {
            ControlMessage::edit_param(params[index], value)
        };
        engine.handle_control(command);
    }
}
