//! The pattern sequencer: notes, keys, the arpeggiator, and what it moves.

mod common;

use noctum_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    sequencer::{
        BankEdit, KeyEvent, KeySettings, NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern,
        PatternBank, PatternEdit, Percent, RowKind, RowSettings, RunMode, StepLength, Transpose,
    },
};
use noctum_selkie::{
    ExciterEngine, GlobalParam, ParamId, Patch, ResonatorEngine, SynthEngine, delay_memory_len,
    pattern_target_index,
};

use crate::common::{level, patch};

const SAMPLE_RATE: f32 = 48_000.0;
/// A sixteenth note at 120 beats per minute.
const STEP: usize = 6_000;

type Engine = SynthEngine<Vec<f32>, Box<PatternBank>>;

#[test]
fn a_pattern_plays_the_same_samples_in_any_block_size() {
    let play = |block: usize| {
        let mut sound = patch(ExciterEngine::Mallet, ResonatorEngine::String);
        sound.clock.bpm = 173.0;
        sound.delay.mix = 0.3;
        let mut pattern = notes(&[(48, &[0, 3]), (55, &[1, 2])]);
        add_values(
            &mut pattern,
            ParamId::ResonatorDamping,
            100.0,
            &[40.0, -30.0],
        );
        add_values(&mut pattern, ParamId::DelayMix, 50.0, &[0.0, 60.0, -20.0]);
        pattern.apply(PatternEdit::SetRow {
            row: 2,
            settings: gliding(ParamId::ResonatorDamping),
        });
        let mut engine = engine(&sound, [pattern]);
        transport(&mut engine, TransportCommand::Start);
        let mut samples = vec![0.0; 48_000];
        for block in samples.chunks_mut(block) {
            engine.process_interleaved(block, 1);
        }
        samples
    };
    let expected = play(48_000);
    assert!(level(&expected) > -50.0);
    for block in [1, 7, 32, 256, 1_000] {
        assert!(play(block) == expected, "blocks of {block}");
    }
}

#[test]
fn steps_play_their_notes_and_a_stop_ends_them() {
    let mut engine = engine(&Patch::default(), [notes(&[(48, &[0, 2])])]);
    render(&mut engine, STEP);
    assert!(!engine.is_sounding(), "the transport is off");
    transport(&mut engine, TransportCommand::Start);
    render(&mut engine, STEP / 4);
    assert_eq!(engine.held_note(), Some(48));
    assert_eq!(engine.pattern_position().unwrap().steps[0], Some(0));
    render(&mut engine, STEP);
    assert_eq!(engine.held_note(), None, "an empty step");
    render(&mut engine, STEP);
    assert_eq!(engine.held_note(), Some(48));
    transport(&mut engine, TransportCommand::Stop);
    assert_eq!(engine.held_note(), None);
    assert_eq!(engine.pattern_position(), None);
}

#[test]
fn a_held_key_sounds_again_after_a_note_of_the_pattern() {
    let mut engine = engine(&Patch::default(), [notes(&[(60, &[1])])]);
    transport(&mut engine, TransportCommand::Start);
    engine.note_on(40, 1.0);
    render(&mut engine, 3 * STEP);
    assert_eq!(engine.held_note(), Some(40), "the key is still down");
    engine.note_off(40);
    assert_eq!(engine.held_note(), None);
}

#[test]
fn what_a_pattern_moves_goes_back_when_it_stops_and_leaves_the_patch_alone() {
    // A drone whose level the pattern takes away.
    let mut sound = patch(ExciterEngine::Saw, ResonatorEngine::Dry);
    sound.exciter.contour = 1.0;
    sound.resonator.level = 0.5;
    let mut pattern = Pattern::default();
    add_values(&mut pattern, ParamId::ResonatorLevel, 100.0, &[-100.0]);
    let mut engine = engine(&sound, [pattern]);
    engine.note_on(48, 1.0);
    render(&mut engine, 8 * STEP);
    let before = level(&render(&mut engine, STEP));
    transport(&mut engine, TransportCommand::Start);
    render(&mut engine, STEP / 2);
    let moved = level(&render(&mut engine, STEP / 2));
    assert!(moved < before - 40.0, "{before} dB to {moved} dB");
    assert_eq!(*engine.patch(), sound);
    transport(&mut engine, TransportCommand::Stop);
    render(&mut engine, STEP / 2);
    let after = level(&render(&mut engine, STEP));
    assert!((after - before).abs() < 1.0, "{before} dB to {after} dB");
}

#[test]
fn rows_on_one_parameter_add_up_before_its_end() {
    let play = |rows: &[f32]| {
        let mut sound = patch(ExciterEngine::Saw, ResonatorEngine::Dry);
        sound.exciter.contour = 1.0;
        sound.exciter.level = 0.9;
        let mut pattern = notes(&[(48, &[0])]);
        for value in rows {
            add_values(&mut pattern, ParamId::ExciterLevel, 100.0, &[*value]);
        }
        let mut engine = engine(&sound, [pattern]);
        transport(&mut engine, TransportCommand::Start);
        render(&mut engine, 2 * STEP)
    };
    assert!(play(&[50.0, -50.0]) == play(&[]));
    assert!(play(&[-50.0]) != play(&[]));
}

/// A row with a number that no target has must not move a parameter either.
#[test]
fn a_row_moves_only_the_targets() {
    let play = |target: ParamTarget| {
        let mut pattern = notes(&[(48, &[0, 1, 2, 3])]);
        let settings = RowSettings::for_param(ParamSettings {
            target,
            ..ParamSettings::default()
        });
        pattern.apply(PatternEdit::InsertRow { row: 1, settings });
        set_value(&mut pattern, 1, 0, 80.0);
        let mut engine = engine(&Patch::default(), [pattern]);
        transport(&mut engine, TransportCommand::Start);
        render(&mut engine, 4 * STEP)
    };
    let still = play(ParamTarget::Off);
    for id in [ParamId::ResonatorEngine, ParamId::Bpm, ParamId::ArpEnabled] {
        assert!(play(ParamTarget::Destination(pattern_target_index(id))) == still);
    }
    let moves = ParamTarget::Destination(pattern_target_index(ParamId::ExciterColour));
    assert!(play(moves) != still);
}

#[test]
fn the_arpeggiator_waits_for_a_pattern_that_runs_free() {
    let mut sound = Patch::default();
    sound.arp.enabled = true;
    let mut engine = engine(&sound, [notes(&[(60, &[1])])]);
    engine.note_on(40, 1.0);
    engine.note_on(45, 1.0);
    render(&mut engine, STEP);
    transport(&mut engine, TransportCommand::Start);
    // The first step is empty: the keys sound by themselves, without a new strike.
    render(&mut engine, STEP / 2);
    assert_eq!(engine.held_note(), Some(45));
    render(&mut engine, STEP);
    assert_eq!(engine.held_note(), Some(60));
    transport(&mut engine, TransportCommand::Stop);
    render(&mut engine, STEP);
    engine.note_off(40);
    engine.note_off(45);
    render(&mut engine, 4 * STEP);
    assert_eq!(engine.held_note(), None, "no key is left behind");
}

#[test]
fn keys_run_and_transpose_a_pattern() {
    let mut pattern = notes(&[(60, &[0, 1, 2, 3])]);
    let mut keys = pattern.keys;
    keys.run = RunMode::KeyStart { rewind: true };
    keys.transpose = Transpose::On;
    pattern.apply(PatternEdit::SetKeys(keys));
    let mut engine = engine(&Patch::default(), [pattern]);
    render(&mut engine, STEP);
    assert!(!engine.is_sounding());
    engine.note_on(64, 1.0);
    render(&mut engine, STEP / 4);
    assert_eq!(engine.held_note(), Some(64));
    engine.note_off(64);
    render(&mut engine, STEP / 4);
    assert_eq!(engine.held_note(), None);
    assert_eq!(engine.pattern_position(), None);
}

/// Every mix of keys, pedal, arpeggiator, patterns and transport ends in silence.
#[test]
fn no_note_is_left_behind() {
    let mut patterns = Vec::new();
    for run in [
        RunMode::Free,
        RunMode::KeyStart { rewind: false },
        RunMode::KeyStep,
    ] {
        for transpose in [Transpose::Off, Transpose::On] {
            for gated in [false, true] {
                let mut pattern = notes(&[(60, &[0, 2, 3])]);
                pattern.apply(PatternEdit::SetKeys(KeySettings { run, transpose }));
                if gated {
                    pattern.apply(PatternEdit::InsertRow {
                        row: 1,
                        settings: RowSettings {
                            kind: RowKind::Gate,
                            ..RowSettings::default()
                        },
                    });
                    set_note(&mut pattern, 1, 1);
                }
                patterns.push(pattern);
            }
        }
    }
    let mut seed = 7_u32;
    let mut random = |below: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % below
    };
    for round in 0..300 {
        let count = patterns.len() as u32;
        let mut engine = engine(&Patch::default(), []);
        let mut down = Vec::new();
        for _ in 0..40 {
            match random(9) {
                0 | 1 => {
                    let note = 40 + random(12) as u8;
                    engine.note_on(note, 0.8);
                    down.push(note);
                }
                2 | 3 => {
                    if let Some(note) = down.pop() {
                        engine.note_off(note);
                    }
                }
                4 => engine.sustain_pedal(random(2) == 1),
                5 => engine.set_param(ParamId::ArpEnabled, random(2) as f32),
                6 => {
                    let pattern = patterns[random(count) as usize].clone();
                    engine.set_patterns(Some(Box::new(PatternBank::from_patterns([pattern], 0))));
                }
                7 => transport(
                    &mut engine,
                    [
                        TransportCommand::Start,
                        TransportCommand::Continue,
                        TransportCommand::Stop,
                    ][random(3) as usize],
                ),
                _ => {}
            }
            render(&mut engine, random(4_000) as usize);
        }
        transport(&mut engine, TransportCommand::Stop);
        engine.sustain_pedal(false);
        for note in down {
            engine.note_off(note);
        }
        render(&mut engine, 2 * STEP);
        assert_eq!(engine.held_note(), None, "round {round}");
    }
}

#[test]
fn edits_and_other_patterns_play_on_and_the_old_ones_come_back() {
    let mut engine = engine(&Patch::default(), [Pattern::default()]);
    transport(&mut engine, TransportCommand::Start);
    let settings = RowSettings::for_note(50);
    for edit in [
        PatternEdit::InsertRow { row: 0, settings },
        PatternEdit::SetNoteStep {
            row: 0,
            step: 1,
            value: full_note(),
        },
    ] {
        engine.handle_control(ControlMessage::EditPattern {
            target: LayerTarget::Edit,
            edit: BankEdit::Pattern { pattern: 0, edit },
        });
    }
    assert_eq!(engine.patterns().unwrap().selected().rows.len(), 1);
    render(&mut engine, STEP + STEP / 4);
    assert_eq!(engine.held_note(), Some(50));
    engine.set_patterns(Some(bank([notes(&[(60, &[0])])])));
    assert!(engine.take_used_patterns().is_some());
    assert!(engine.sequencer_running());
    render(&mut engine, STEP / 4);
    assert_eq!(engine.held_note(), Some(60));
    engine.set_patterns(None);
    render(&mut engine, STEP / 2);
    assert_eq!(engine.held_note(), None);
}

#[test]
fn midi_start_and_stop_run_the_pattern_in_the_mode_that_follows_them() {
    for (mode, runs) in [
        (MidiClockMode::Slave, true),
        (MidiClockMode::SlaveNoStartStop, false),
        (MidiClockMode::Off, false),
    ] {
        let mut engine = engine(&Patch::default(), [notes(&[(60, &[0])])]);
        engine.handle_control(GlobalParam::MidiClockMode(mode));
        engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Start));
        assert_eq!(engine.sequencer_running(), runs, "{mode:?}");
        engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Stop));
        assert!(!engine.sequencer_running());
    }
}

#[test]
fn recorded_keys_reach_the_host_with_their_end() {
    let mut engine = engine(&Patch::default(), [Pattern::default()]);
    let record = |recording| ControlMessage::RecordPattern {
        target: LayerTarget::Edit,
        recording,
    };
    engine.note_on(40, 1.0);
    assert_eq!(engine.pop_recorded_key(), None);
    engine.handle_control(record(true));
    transport(&mut engine, TransportCommand::Start);
    render(&mut engine, 100);
    engine.note_on(50, 1.0);
    let press = engine.pop_recorded_key();
    let Some(KeyEvent::Press {
        note: 50,
        velocity: 127,
        place: Some(place),
    }) = press
    else {
        panic!("{press:?}");
    };
    assert_eq!(place.first_row.step, 0);
    engine.handle_control(record(false));
    let release = engine.pop_recorded_key();
    assert!(matches!(release, Some(KeyEvent::Release { note: 50, .. })));
    engine.note_off(50);
    assert_eq!(engine.pop_recorded_key(), None);
}

fn engine(patch: &Patch, patterns: impl IntoIterator<Item = Pattern>) -> Engine {
    let memory = vec![0.0; delay_memory_len(SAMPLE_RATE)];
    let mut engine = Engine::with_patterns(SAMPLE_RATE, memory).unwrap();
    engine.apply_patch(patch);
    engine.set_patterns(Some(bank(patterns)));
    engine
}

fn bank(patterns: impl IntoIterator<Item = Pattern>) -> Box<PatternBank> {
    Box::new(PatternBank::from_patterns(patterns, 0))
}

fn transport(engine: &mut Engine, command: TransportCommand) {
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command,
    });
}

fn render(engine: &mut Engine, samples: usize) -> Vec<f32> {
    let mut samples = vec![0.0; samples];
    engine.process_interleaved(&mut samples, 1);
    samples
}

/// A pattern with a row for each note, which plays it at these steps.
fn notes(rows: &[(u8, &[u8])]) -> Pattern {
    let mut pattern = Pattern::default();
    for (row, (note, steps)) in rows.iter().enumerate() {
        pattern.apply(PatternEdit::InsertRow {
            row: row as u8,
            settings: RowSettings::for_note(*note),
        });
        for &step in *steps {
            set_note(&mut pattern, row as u8, step);
        }
    }
    pattern
}

fn set_note(pattern: &mut Pattern, row: u8, step: u8) {
    let value = full_note();
    assert!(pattern.apply(PatternEdit::SetNoteStep { row, step, value }));
}

fn full_note() -> NoteStep {
    NoteStep {
        on: true,
        velocity: 100,
        length: StepLength::from_steps(0.5),
        ..NoteStep::default()
    }
}

/// Adds a row that moves `target` to these values, one a step.
fn add_values(pattern: &mut Pattern, target: ParamId, amount: f32, values: &[f32]) {
    let row = pattern.rows.len() as u8;
    let settings = RowSettings::for_param(ParamSettings {
        target: ParamTarget::Destination(pattern_target_index(target)),
        amount: Percent::from_percent(amount),
        glide: Percent::ZERO,
    });
    pattern.apply(PatternEdit::InsertRow { row, settings });
    for (step, value) in values.iter().enumerate() {
        set_value(pattern, row, step as u8, *value);
    }
}

fn gliding(target: ParamId) -> RowSettings {
    RowSettings::for_param(ParamSettings {
        target: ParamTarget::Destination(pattern_target_index(target)),
        glide: Percent::from_percent(30.0),
        ..ParamSettings::default()
    })
}

fn set_value(pattern: &mut Pattern, row: u8, step: u8, percent: f32) {
    let value = ParamStep {
        on: true,
        glide: true,
        value: Percent::from_percent(percent),
        ..ParamStep::default()
    };
    assert!(pattern.apply(PatternEdit::SetParamStep { row, step, value }));
}
