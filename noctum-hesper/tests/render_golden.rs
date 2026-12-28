//! Bit-exact render checksums of the engine for the worst-case patch and the
//! sequencers, against `tests/fixtures/render_golden/`.
//!
//! The engine's render may be restructured (phases, segments, executors), but
//! not its output: every case here must keep its checksum. Periods have
//! irregular lengths, so segment and period boundaries fall everywhere.

#[path = "support/executor.rs"]
mod executor;
#[path = "support/golden.rs"]
mod golden;

use noctum_core::{
    ClockDivision, VOICE_PACKS,
    arp::{ArpMode, ArpParams},
    dsp::FilterOversampling,
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    sequencer::{
        BankEdit, Direction, KeySettings, NoteStep, NoteValue, ParamSettings, ParamStep,
        ParamTarget, Pattern, PatternBank, PatternEdit, PatternLoop, Percent, Rate, RateFeel,
        RowKind, RowSettings, RunMode, Scale, ScaleKind, ScaleSettings, StepLength, StepOffset,
        Swing, Transpose,
    },
};
use noctum_hesper::instrument::{
    ControlMessage, GatedDestination, GatedSequencerMode, GatedStep, GlobalParam, LayerId,
    LayerMode, LayerParam, LayerPatch, LayerSequence, LayerTarget, ModDestination, ModMatrixSlot,
    ModSource, ParamId, Patch, PolyLaneStep, PolyNote, PolyVelocity, ProgramPatterns,
    SequencerType, SynthEngineWithMemory, TransportCommand, UnisonMode,
    sequencer::convert::write_patterns,
    stress::{OVERSAMPLING_MATRIX, TestSteps, Torture, TortureMode, fill_test_patterns},
};

use executor::{Executor, Renderer};
use golden::{Golden, RenderHash};

type Engine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 2>;
type OneLayerEngine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 1>;

const SAMPLE_RATE: f32 = 48_000.0;
/// Period lengths in frames, used in turn: one frame, odd lengths, and
/// lengths longer and shorter than a segment.
const PERIODS: [usize; 7] = [256, 37, 512, 1, 128, 300, 64];
const TORTURE_PERIODS: u32 = 140;
const TORTURE_REAPPLY_PERIOD: u32 = 90;
const SEQUENCER_PERIODS: u32 = 160;
/// Two seconds, in which 64 steps of 30 ms play.
const FULL_SIZE_PERIODS: u32 = 520;

#[test]
fn torture_without_oversampling_is_unchanged() {
    torture_cases(FilterOversampling::Off, "torture-off", Executor::Serial);
}

#[test]
fn torture_at_x2_is_unchanged() {
    torture_cases(FilterOversampling::X2, "torture-x2", Executor::Serial);
}

#[test]
fn torture_at_x4_is_unchanged() {
    torture_cases(FilterOversampling::X4, "torture-x4", Executor::Serial);
}

#[test]
fn oversampling_matrix_is_covered() {
    assert_eq!(
        OVERSAMPLING_MATRIX,
        [
            FilterOversampling::Off,
            FilterOversampling::X2,
            FilterOversampling::X4
        ]
    );
}

#[test]
fn sequencer_renders_are_unchanged() {
    sequencer_cases(Executor::Serial);
}

/// The parallel executor's gate: Torture in every layer mode at every
/// oversampling value, on 1 to 4 threads and with slice caps from 16 to 512
/// frames, must match the serial checksums bit for bit.
#[cfg(feature = "render-phases")]
#[test]
fn parallel_torture_matches_the_serial_goldens() {
    if blessing() {
        return;
    }
    for exec in Executor::gate() {
        for (oversampling, group) in [
            (FilterOversampling::Off, "torture-off"),
            (FilterOversampling::X2, "torture-x2"),
            (FilterOversampling::X4, "torture-x4"),
        ] {
            torture_cases(oversampling, group, exec);
        }
    }
}

/// The same gate for the sequencers: poly, gated (every mode), arpeggiator
/// and MIDI clock, whose events cut segments.
#[cfg(feature = "render-phases")]
#[test]
fn parallel_sequencers_match_the_serial_goldens() {
    if blessing() {
        return;
    }
    for exec in Executor::gate() {
        sequencer_cases(exec);
    }
}

fn sequencer_cases(exec: Executor) {
    let mut golden = Golden::new("sequencers").labelled(exec.label());
    golden.record(
        "gated-slew-envelope-gating",
        gated_case(GatedSequencerMode::Normal, false, 2, exec),
    );
    golden.record(
        "gated-no-reset-with-arp",
        gated_case(GatedSequencerMode::NoReset, true, 2, exec),
    );
    golden.record(
        "gated-key-step-with-arp",
        gated_case(GatedSequencerMode::KeyStep, true, 2, exec),
    );
    golden.record(
        "gated-no-gate",
        gated_case(GatedSequencerMode::NoGate, false, 2, exec),
    );
    golden.record(
        "gated-key-step-mono-out",
        gated_case(GatedSequencerMode::KeyStep, false, 1, exec),
    );
    golden.record("poly-chords-sustain", poly_case(2, exec));
    golden.record("poly-chords-sustain-four-channels", poly_case(4, exec));
    for mode in ArpMode::ALL {
        golden.record(format!("arp-{mode:?}-glide"), arp_case(mode, exec));
    }
    golden.record("midi-clock-slave", midi_clock_case(exec));
    golden.record("pattern-rows-edited", pattern_case(exec));
    golden.record("pattern-note-steps", note_step_case(exec));
    golden.record("pattern-parameter-rows", parameter_row_case(exec));
    golden.record("pattern-switches-and-keys", pattern_key_case(exec));
    golden.record("pattern-full-size", full_size_pattern_case(exec));
    golden.record("one-layer-unison-gated", one_layer_unison_case(exec));
    golden.finish();
}

fn torture_cases(oversampling: FilterOversampling, group: &'static str, exec: Executor) {
    let mut golden = Golden::new(group).labelled(exec.label());
    for (name, torture) in [
        ("stack", Torture::for_build().with_mode(TortureMode::Stack)),
        (
            "normal",
            Torture::for_build().with_mode(TortureMode::Normal),
        ),
        ("split", Torture::for_build().with_mode(TortureMode::Split)),
        (
            "stack-arp",
            Torture::for_build()
                .with_mode(TortureMode::Stack)
                .with_arpeggiator(true),
        ),
    ] {
        golden.record(
            name,
            torture_run(&torture.with_oversampling(oversampling), exec),
        );
    }
    golden.finish();
}

fn torture_run(torture: &Torture, exec: Executor) -> RenderHash {
    let mut engine = exec.wrap(engine());
    engine.apply_patch_with_patterns(torture.patch(), torture_patterns(torture));
    let mut hash = RenderHash::new();
    for period in 0..8 {
        render(&mut engine, period, 2, &mut hash);
    }
    torture.setup(|message| engine.handle_control(message));
    for period in 0..TORTURE_PERIODS {
        if period == TORTURE_REAPPLY_PERIOD {
            engine.apply_patch_with_patterns(torture.patch(), torture_patterns(torture));
        }
        torture.motion(period, |message| engine.handle_control(message));
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

fn torture_patterns(torture: &Torture) -> &'static mut ProgramPatterns {
    let mut patterns = Box::new(ProgramPatterns::default());
    torture.write_patterns(&mut patterns);
    Box::leak(patterns)
}

/// Layer A plays held notes under a gated sequence of the Rev2 (slew on tracks 2
/// and 4); layer B plays the same notes without one. Keys are released
/// and pressed again during the run.
fn gated_case(mode: GatedSequencerMode, arp: bool, channels: usize, exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.clock_divide = ClockDivision::Sixteenth;
    layer.bpm = 190.0;
    if arp {
        layer.arp = ArpParams {
            enabled: true,
            mode: ArpMode::UpDown,
            range: 2,
            ..ArpParams::default()
        };
    }
    let mut engine = exec.wrap(engine());
    let patterns = patterns_for(&gated_sequence(mode), layer.clock_divide);
    engine.apply_patch_with_patterns(
        Patch {
            layer_a: layer,
            layer_b: sequencer_layer(),
            mode: LayerMode::Stack,
            ..Patch::default()
        },
        patterns,
    );
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, channels, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    let chord = [48, 55, 60, 67];
    for period in 0..SEQUENCER_PERIODS {
        match period % 40 {
            0 => {
                for (index, note) in chord.iter().enumerate() {
                    engine.note_on(note + (period / 40) as u8, 0.5 + 0.1 * index as f32);
                }
            }
            30 => {
                for note in chord {
                    engine.note_off(note + (period / 40) as u8);
                }
            }
            _ if mode == GatedSequencerMode::KeyStep && period % 5 == 0 => {
                engine.note_on(72 + (period % 7) as u8, 0.7);
                engine.note_off(72 + (period % 7) as u8);
            }
            _ => {}
        }
        render(&mut engine, period, channels, &mut hash);
    }
    hash
}

/// Layer A plays a chord sequence on its own; the sustain pedal and the
/// tempo change during the run.
fn poly_case(channels: usize, exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.clock_divide = ClockDivision::ThirtySecond;
    layer.bpm = 240.0;
    let mut engine = exec.wrap(engine());
    let patterns = patterns_for(&poly_sequence(), layer.clock_divide);
    engine.apply_patch_with_patterns(
        Patch {
            layer_a: layer,
            layer_b: sequencer_layer(),
            mode: LayerMode::Split,
            ..Patch::default()
        },
        patterns,
    );
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, channels, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    for period in 0..SEQUENCER_PERIODS {
        if period % 25 == 0 {
            engine.sustain_pedal((period / 25) % 2 == 0);
        }
        if period == 70 {
            engine.handle_control(ControlMessage::SetParam {
                target: LayerTarget::Explicit(LayerId::A.into()),
                param: ParamId::Layer(LayerParam::Bpm).into(),
                value: 173.0,
            });
        }
        if period % 33 == 0 {
            engine.note_on(84, 0.8);
        }
        if period % 33 == 20 {
            engine.note_off(84);
        }
        render(&mut engine, period, channels, &mut hash);
    }
    hash
}

/// Rows of different rates, lengths, directions and swing play beside held
/// keys, first on the engine's tempo and then on a MIDI clock. Steps, rows and
/// the loop change while they play.
fn pattern_case(exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.bpm = 250.0;
    let mut engine = exec.wrap(engine());
    let patch = Patch {
        layer_a: layer.clone(),
        layer_b: layer,
        mode: LayerMode::Stack,
        ..Patch::default()
    };
    let patterns = Box::new(ProgramPatterns {
        layer_a: pattern().into(),
        layer_b: pattern().into(),
    });
    engine.apply_patch_with_patterns(patch, Box::leak(patterns));
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    let mut settings = pattern().rows[0].settings;
    for period in 0..SEQUENCER_PERIODS {
        let edit = match period {
            20 => Some(PatternEdit::RemoveRow { row: 1 }),
            35 => Some(PatternEdit::InsertRow { row: 0, settings }),
            36..52 => Some(PatternEdit::SetNoteStep {
                row: 0,
                step: (period - 36) as u8,
                value: pattern_step(period as usize),
            }),
            60 => {
                settings.swing = Swing::MAX;
                Some(PatternEdit::SetRow { row: 1, settings })
            }
            70 => Some(PatternEdit::SetLoop(PatternLoop {
                length: 3,
                restart_rows: true,
            })),
            _ => None,
        };
        if let Some(edit) = edit {
            engine.handle_control(ControlMessage::EditPattern {
                target: LayerTarget::Explicit(LayerId::A.into()),
                edit: BankEdit::Pattern { pattern: 0, edit },
            });
        }
        if period == 15 {
            start_transport(&mut engine, LayerId::B);
        }
        if period % 33 == 0 {
            engine.note_on(84, 0.8);
        }
        if period % 33 == 20 {
            engine.note_off(84);
        }
        if period == 100 {
            engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
        }
        if period >= 100 {
            engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: u64::from(period) * 10_000,
                },
            ));
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// Every setting of a note step, with glide on layer A and unison on layer B.
fn note_step_case(exec: Executor) -> RenderHash {
    let mut patch = Patch {
        layer_a: sequencer_layer(),
        layer_b: sequencer_layer(),
        mode: LayerMode::Stack,
        ..Patch::default()
    };
    patch.layer_a.glide_enabled = true;
    patch.layer_a.osc1.glide = 0.4;
    patch.layer_a.osc2.glide = 0.4;
    patch.layer_b.unison_enabled = true;
    let mut patterns = Box::new(ProgramPatterns {
        layer_a: pattern().into(),
        layer_b: pattern().into(),
    });
    for bank in [&mut patterns.layer_a, &mut patterns.layer_b] {
        let pattern = bank.selected_mut();
        for (row_index, row) in pattern.rows.iter_mut().enumerate() {
            row.settings.muted = false;
            for (index, step) in row.note_steps_mut().iter_mut().enumerate() {
                let seed = index * 7 + row_index * 3;
                step.slide = seed % 4 == 1;
                step.offset = StepOffset::from_percent((seed * 17 % 101) as f32 - 50.0);
                step.repeats = [1, 1, 2, 1, 3, 1, 8][seed % 7];
                step.ramp = [0, -80, 60][seed % 3];
                step.chance = [100, 100, 60][index % 3];
            }
        }
    }
    let mut engine = exec.wrap(engine());
    engine.apply_patch_with_patterns(patch, Box::leak(patterns));
    for layer in [LayerId::A, LayerId::B] {
        start_transport(&mut engine, layer);
    }
    let mut hash = RenderHash::new();
    for period in 0..2 * SEQUENCER_PERIODS {
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// Two patterns with other parameter rows that take turns, at the end of a loop
/// and at once, while keys run them in every way and transpose their notes.
fn pattern_key_case(exec: Executor) -> RenderHash {
    let patch = Patch {
        layer_a: sequencer_layer(),
        layer_b: sequencer_layer(),
        mode: LayerMode::Stack,
        ..Patch::default()
    };
    let bank = |destinations: [ModDestination; 2]| {
        // Keys move the first by notes of the scale, the second by semitones.
        let mut fit = false;
        let patterns = destinations.map(|destination| {
            fit = !fit;
            let mut pattern = pattern();
            pattern.rows.truncate(3);
            pattern.repeat.length = 3;
            pattern.scale = ScaleSettings {
                scale: Some(Scale {
                    root: 2,
                    kind: ScaleKind::Minor,
                }),
                fit,
            };
            pattern.apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::for_param(ParamSettings {
                    target: ParamTarget::Destination(destination.into()),
                    glide: Percent::from_percent(20.0),
                    ..ParamSettings::default()
                }),
            });
            for step in 0..16 {
                pattern.apply(PatternEdit::SetParamStep {
                    row: 0,
                    step: step as u8,
                    value: parameter_step(step),
                });
            }
            pattern
        });
        PatternBank::from_patterns(patterns, 0)
    };
    let patterns = Box::new(ProgramPatterns {
        layer_a: bank([ModDestination::FilterCutoff, ModDestination::Osc1Frequency]),
        layer_b: bank([ModDestination::OscMix, ModDestination::FilterResonance]),
    });
    let mut engine = exec.wrap(engine());
    engine.apply_patch_with_patterns(patch, Box::leak(patterns));
    for layer in [LayerId::A, LayerId::B] {
        start_transport(&mut engine, layer);
    }
    let modes = [
        (RunMode::Free, Transpose::Off),
        (RunMode::KeyStart { rewind: true }, Transpose::On),
        (RunMode::KeyStart { rewind: false }, Transpose::Off),
        (RunMode::KeyStep, Transpose::On),
        (RunMode::Free, Transpose::On),
    ];
    let mut hash = RenderHash::new();
    for period in 0..2 * SEQUENCER_PERIODS {
        let turn = period / 7;
        let edit = match period % 7 {
            0 => Some(BankEdit::Select {
                pattern: (turn % 2) as u8,
                now: turn % 5 == 4,
            }),
            3 => {
                let (run, transpose) = modes[turn as usize / 3 % modes.len()];
                Some(BankEdit::Pattern {
                    pattern: (turn % 2) as u8,
                    edit: PatternEdit::SetKeys(KeySettings { run, transpose }),
                })
            }
            _ => None,
        };
        if let Some(edit) = edit {
            for layer in [LayerId::A, LayerId::B] {
                engine.handle_control(ControlMessage::EditPattern {
                    target: LayerTarget::Explicit(layer.into()),
                    edit,
                });
            }
        }
        let key = 55 + (period / 5 * 5 % 13) as u8;
        match period % 5 {
            1 => engine.note_on(key, 0.8),
            2 => engine.note_on(key + 4, 0.6),
            3 => engine.note_off(key),
            4 if period % 3 > 0 => engine.note_off(key + 4),
            _ => {}
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// Parameter rows of every kind: values that jump, glide and depend on chance, a
/// row that changes the glide time of another, a source for the matrix, and an
/// LFO that only a row opens. They change, are muted and stop while they play.
fn parameter_row_case(exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.lfos[1].depth = 0.0;
    layer.lfos[1].rate_hz = 6.0;
    layer.lfos[1].destination = ModDestination::Osc2Frequency;
    layer.mod_matrix.free_slots[0] = ModMatrixSlot {
        enabled: true,
        source: ModSource::Seq2,
        destination: ModDestination::OscMix,
        amount: 0.7,
    };
    let patch = Patch {
        layer_a: layer.clone(),
        layer_b: layer,
        mode: LayerMode::Stack,
        ..Patch::default()
    };
    let mut patterns = Box::new(ProgramPatterns::default());
    let targets = [
        ParamTarget::Destination(ModDestination::OscAllFrequency.into()),
        ParamTarget::Destination(ModDestination::FilterCutoff.into()),
        ParamTarget::GlideTime { row: 2 },
        ParamTarget::Destination(ModDestination::Lfo2Amount.into()),
        ParamTarget::Destination(ModDestination::FxMix.into()),
    ];
    for bank in [&mut patterns.layer_a, &mut patterns.layer_b] {
        let pattern = bank.selected_mut();
        *pattern = self::pattern();
        pattern.rows.truncate(1);
        for (index, target) in targets.into_iter().enumerate() {
            let row = index + 1;
            pattern.apply(PatternEdit::InsertRow {
                row: row as u8,
                settings: RowSettings {
                    step_count: 5 + row as u8,
                    rate: Rate::new(NoteValue::ThirtySecond, RateFeel::Straight),
                    ..RowSettings::for_param(ParamSettings {
                        target,
                        amount: Percent::from_percent(90.0 - 25.0 * index as f32),
                        glide: Percent::from_percent(20.0 + 7.0 * index as f32),
                    })
                },
            });
            for step in 0..16 {
                pattern.apply(PatternEdit::SetParamStep {
                    row: row as u8,
                    step: step as u8,
                    value: parameter_step(step * 3 + row),
                });
            }
        }
    }
    let mut settings = patterns.layer_a.selected().rows[2].settings;
    let mut engine = exec.wrap(engine());
    engine.apply_patch_with_patterns(patch, Box::leak(patterns));
    let mut hash = RenderHash::new();
    for period in 0..SEQUENCER_PERIODS {
        let edit = match period {
            30..46 => Some(PatternEdit::SetParamStep {
                row: 1,
                step: (period - 30) as u8,
                value: parameter_step(period as usize),
            }),
            50 | 60 => {
                settings.muted = period == 50;
                Some(PatternEdit::SetRow { row: 2, settings })
            }
            70 => Some(PatternEdit::RemoveRow { row: 0 }),
            80 => Some(PatternEdit::InsertRow { row: 1, settings }),
            _ => None,
        };
        if let Some(edit) = edit {
            engine.handle_control(ControlMessage::EditPattern {
                target: LayerTarget::Explicit(LayerId::A.into()),
                edit: BankEdit::Pattern { pattern: 0, edit },
            });
        }
        let command = match period {
            4 | 120 => Some(TransportCommand::Start),
            100 => Some(TransportCommand::Stop),
            _ => None,
        };
        if let Some(command) = command {
            for layer in [LayerId::A, LayerId::B] {
                engine.handle_control(ControlMessage::RunSequencer {
                    target: LayerTarget::Explicit(layer.into()),
                    command,
                });
            }
        }
        if period % 40 == 0 {
            engine.note_on(50, 0.8);
        }
        if period % 40 == 30 {
            engine.note_off(50);
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

fn parameter_step(seed: usize) -> ParamStep {
    ParamStep {
        on: seed % 4 != 3,
        glide: !seed.is_multiple_of(3),
        value: Percent::from_percent((seed * 29 % 201) as f32 - 100.0),
        chance: [100, 100, 50][seed % 3],
    }
}

/// Six rows of 64 steps on both layers, as large as a Rev2 sequence. Another
/// program with the same patterns fades in after all steps have played.
fn full_size_pattern_case(exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.bpm = 250.0;
    let mut patch = Patch {
        layer_a: layer.clone(),
        layer_b: layer,
        mode: LayerMode::Stack,
        ..Patch::default()
    };
    let mut engine = exec.wrap(engine());
    engine.apply_patch_with_patterns(patch.clone(), full_size_patterns());
    for layer in [LayerId::A, LayerId::B] {
        start_transport(&mut engine, layer);
    }
    let mut hash = RenderHash::new();
    for period in 0..FULL_SIZE_PERIODS + 80 {
        if period == FULL_SIZE_PERIODS {
            patch.mode = LayerMode::Split;
            engine.change_program_with_patterns(patch.clone(), full_size_patterns());
        }
        render(&mut engine, period, 2, &mut hash);
    }
    assert!(engine.take_used_patterns().is_some());
    hash
}

fn full_size_patterns() -> &'static mut ProgramPatterns {
    let mut patterns = Box::new(ProgramPatterns::default());
    fill_test_patterns(&mut patterns, TestSteps::Notes);
    for bank in [&mut patterns.layer_a, &mut patterns.layer_b] {
        let pattern = bank.selected_mut();
        for row in &mut pattern.rows {
            row.settings.rate = Rate::new(NoteValue::ThirtySecond, RateFeel::Straight);
        }
    }
    Box::leak(patterns)
}

/// The arpeggiator with glide on one layer, keys changing under it.
fn arp_case(mode: ArpMode, exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.glide_enabled = true;
    layer.osc1.glide = 0.6;
    layer.osc2.glide = 0.6;
    layer.arp = ArpParams {
        enabled: true,
        mode,
        range: 2,
        repeats: 1,
        ..ArpParams::default()
    };
    let mut engine = exec.wrap(engine());
    engine.apply_patch_owned(Patch {
        layer_a: layer,
        mode: LayerMode::Normal,
        ..Patch::default()
    });
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    // Change the tempo and division while it runs.
    engine.set_tempo_bpm(240.0);
    engine.set_clock_division(ClockDivision::SixteenthTriplet);
    for period in 0..SEQUENCER_PERIODS {
        match period % 80 {
            0 => {
                engine.note_on(50, 0.8);
                engine.note_on(57, 0.6);
            }
            9 => engine.note_on(62 + (period / 80) as u8, 0.9),
            60 => engine.note_off(57),
            75 => {
                engine.note_off(50);
                engine.note_off(62 + (period / 80) as u8);
            }
            _ => {}
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// Both layers follow an external MIDI clock at 140 bpm: the gated sequencer
/// on A, the arpeggiator on B.
fn midi_clock_case(exec: Executor) -> RenderHash {
    let mut gated = sequencer_layer();
    gated.clock_divide = ClockDivision::Eighth;
    let mut arp = sequencer_layer();
    arp.arp = ArpParams {
        enabled: true,
        mode: ArpMode::Up,
        range: 2,
        ..ArpParams::default()
    };
    arp.clock_divide = ClockDivision::Sixteenth;
    let mut engine = exec.wrap(engine());
    let patterns = patterns_for(
        &gated_sequence(GatedSequencerMode::Normal),
        gated.clock_divide,
    );
    engine.apply_patch_with_patterns(
        Patch {
            layer_a: gated,
            layer_b: arp,
            mode: LayerMode::Stack,
            ..Patch::default()
        },
        patterns,
    );
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
    engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Start));
    for note in [45, 52, 57] {
        engine.note_on(note, 0.75);
    }
    // 24 clocks per quarter note at 140 bpm.
    let tick_micros = 60_000_000 / (140 * 24);
    let mut elapsed_frames = 0u64;
    let mut next_tick = 0u64;
    for period in 0..SEQUENCER_PERIODS {
        let now_micros = elapsed_frames * 1_000_000 / SAMPLE_RATE as u64;
        while next_tick <= now_micros {
            engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: next_tick,
                },
            ));
            next_tick += tick_micros;
        }
        elapsed_frames += PERIODS[period as usize % PERIODS.len()] as u64;
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

/// A one-layer engine (the Daisy shape) in unison under the gated sequencer.
fn one_layer_unison_case(exec: Executor) -> RenderHash {
    let mut layer = sequencer_layer();
    layer.unison_enabled = true;
    layer.unison_mode = UnisonMode::V6;
    layer.unison_detune = 4.0;
    layer.clock_divide = ClockDivision::Sixteenth;
    layer.bpm = 200.0;
    let mut engine = exec
        .wrap(OneLayerEngine::new_with_effects_memory(SAMPLE_RATE, vec![0.0; 48_000 * 2]).unwrap());
    let patterns = patterns_for(
        &gated_sequence(GatedSequencerMode::Normal),
        layer.clock_divide,
    );
    engine.apply_patch_with_patterns(
        Patch {
            layer_a: layer,
            mode: LayerMode::Normal,
            ..Patch::default()
        },
        patterns,
    );
    let mut hash = RenderHash::new();
    for period in 0..6 {
        render(&mut engine, period, 2, &mut hash);
    }
    start_transport(&mut engine, LayerId::A);
    for period in 0..SEQUENCER_PERIODS {
        match period % 36 {
            0 => engine.note_on(43 + (period / 36) as u8, 0.8),
            12 => engine.note_on(50, 0.6),
            24 => {
                engine.note_off(50);
                engine.note_off(43 + (period / 36) as u8);
            }
            _ => {}
        }
        render(&mut engine, period, 2, &mut hash);
    }
    hash
}

fn engine() -> Engine {
    Engine::new_with_effects_memory(SAMPLE_RATE, vec![0.0; 48_000 * 4]).unwrap()
}

fn render<const LAYERS: usize>(
    engine: &mut Renderer<SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, LAYERS>>,
    period: u32,
    channels: usize,
    hash: &mut RenderHash,
) {
    let frames = PERIODS[period as usize % PERIODS.len()];
    let mut buffer = vec![0.0f32; frames * channels];
    engine.process_interleaved(&mut buffer, channels);
    hash.add(&buffer);
}

#[cfg(feature = "render-phases")]
fn blessing() -> bool {
    std::env::var_os(golden::BLESS_VAR).is_some()
}

fn start_transport<const LAYERS: usize>(
    engine: &mut SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, LAYERS>,
    layer: LayerId,
) {
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Explicit(layer.into()),
        command: TransportCommand::Start,
    });
}

/// Short envelopes, a resonant filter and an effect, so that every event and
/// every gated value is audible in the output.
fn sequencer_layer() -> LayerPatch {
    let mut patch = LayerPatch::default();
    patch.osc2.enabled = true;
    patch.filter.cutoff = 1_800.0;
    patch.filter.resonance = 0.6;
    patch.effects.enabled = true;
    patch.effects.mix = 0.3;
    patch.validate();
    patch
}

/// Layer A with what `sequence` plays.
fn patterns_for(sequence: &LayerSequence, division: ClockDivision) -> &'static mut ProgramPatterns {
    let mut patterns = Box::new(ProgramPatterns::default());
    write_patterns(sequence, division, &mut patterns.layer_a);
    Box::leak(patterns)
}

fn gated_sequence(mode: GatedSequencerMode) -> LayerSequence {
    let mut sequence = LayerSequence {
        sequencer_type: SequencerType::Gated,
        gated_mode: mode,
        gated_length: 16,
        ..LayerSequence::default()
    };
    let destinations = [
        GatedDestination::Modulation(ModDestination::FilterCutoff),
        GatedDestination::Slew,
        GatedDestination::Modulation(ModDestination::OscAllFrequency),
        GatedDestination::Slew,
    ];
    for (track_index, track) in sequence.gated.tracks.iter_mut().enumerate() {
        track.destination = destinations[track_index];
        for (step_index, step) in track.steps.iter_mut().enumerate() {
            *step = if track_index % 2 == 1 {
                GatedStep::Value(30 + (step_index as u8 * 7) % 90)
            } else if step_index % 5 == 4 {
                GatedStep::Rest
            } else {
                GatedStep::Value(((step_index * 41 + track_index * 13) % 120) as u8)
            };
        }
    }
    sequence
}

/// Fits the smaller patterns of the Daisy, so that every build plays the same.
fn pattern() -> Pattern {
    let mut pattern = Pattern::default();
    let feels = RateFeel::ALL.into_iter().cycle();
    for (row, (direction, feel)) in Direction::ALL.into_iter().zip(feels).enumerate() {
        pattern.apply(PatternEdit::InsertRow {
            row: row as u8,
            settings: RowSettings {
                kind: RowKind::note(40 + 7 * row as u8),
                step_count: 5 + 2 * row as u8,
                rate: Rate::new(
                    [NoteValue::Sixteenth, NoteValue::ThirtySecond][row % 2],
                    feel,
                ),
                direction,
                swing: Swing::from_percent(50.0 + 5.0 * row as f32),
                muted: false,
            },
        });
        for step in 0..16 {
            pattern.apply(PatternEdit::SetNoteStep {
                row: row as u8,
                step: step as u8,
                value: pattern_step(step + row),
            });
        }
    }
    pattern
}

fn pattern_step(seed: usize) -> NoteStep {
    NoteStep {
        on: seed % 3 != 2,
        velocity: 60 + (seed * 13 % 60) as u8,
        pitch: (seed * 5 % 9) as i8 - 4,
        length: StepLength::from_steps(0.3 + (seed % 5) as f32 * 0.4),
        ..NoteStep::default()
    }
}

fn poly_sequence() -> LayerSequence {
    let mut sequence = LayerSequence {
        sequencer_type: SequencerType::Polyphonic,
        poly_length: 12,
        ..LayerSequence::default()
    };
    for (step_index, step) in sequence.poly.steps.iter_mut().enumerate().take(12) {
        for (lane, slot) in step.lanes.iter_mut().enumerate() {
            *slot = if (step_index + lane) % 4 == 3 {
                PolyLaneStep::default()
            } else {
                PolyLaneStep {
                    note: PolyNote::Note(40 + ((step_index * 7 + lane * 5) % 36) as u8),
                    velocity: PolyVelocity::Velocity(70 + ((step_index + lane) % 5) as u8 * 10),
                }
            };
        }
    }
    sequence
}
