//! Patterns that follow the MIDI clock, in the whole engine.

use noctum_core::{
    VOICE_PACKS,
    control::ControlMessage,
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    sequencer::{
        BankEdit, KeySettings, NoteStep, PatternEdit, RowSettings, RunMode, StepLength, Transpose,
    },
};
use noctum_hesper::instrument::{
    GlobalParam, LayerId, LayerMode, LayerTarget, Patch, ProgramPatterns, SynthEngineWithMemory,
    TransportCommand,
};

type Engine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 2>;

/// A sixteenth note at 120 bpm.
const STEP: usize = 6_000;

/// Slave clock chosen while only layer A plays, then Stack. Without clock
/// pulses neither layer may move past its first step.
#[test]
fn a_layer_that_joins_later_follows_the_midi_clock() {
    let mut engine = engine();
    engine.apply_patch_with_patterns(plain_patch(LayerMode::Normal), patterns(40, 70));
    engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
    play(&mut engine, 4 * STEP);
    for layer in [LayerId::A, LayerId::B] {
        transport(&mut engine, layer, TransportCommand::Start);
    }
    play(&mut engine, 5 * STEP);
    let step = |layer| {
        engine
            .pattern_position(layer)
            .map(|position| position.steps[0])
    };
    assert_eq!(
        step(LayerId::A),
        step(LayerId::B),
        "without a clock pulse layer B plays on"
    );
}

/// A layer that rests while the clock is switched off plays without it later.
#[test]
fn a_layer_that_joins_later_does_not_wait_for_a_clock_that_is_off() {
    let mut engine = engine();
    engine.apply_patch_with_patterns(plain_patch(LayerMode::Stack), patterns(40, 70));
    engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
    play(&mut engine, STEP);
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Normal));
    play(&mut engine, STEP);
    engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Off));
    engine.handle_control(GlobalParam::LayerMode(LayerMode::Stack));
    play(&mut engine, STEP);
    transport(&mut engine, LayerId::B, TransportCommand::Start);
    play(&mut engine, 5 * STEP);
    let position = engine.pattern_position(LayerId::B).unwrap();
    assert!(position.steps[0] > Some(2), "layer B waits: {position:?}");
}

/// A program change at any pulse: the steps must stay on the beat of the
/// clock, from the first step. A pulse every 1000 frames, 6 to a sixteenth note.
#[test]
fn a_program_change_under_midi_clock_stays_on_the_beat() {
    for (at, mode) in (96..104).flat_map(|at| [(at, LayerMode::Normal), (at, LayerMode::Stack)]) {
        let mut engine = engine();
        engine.apply_patch_with_patterns(plain_patch(LayerMode::Normal), patterns(40, 70));
        engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
        engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Start));
        let mut last = None;
        let mut changes = Vec::new();
        for pulse in 0..200u64 {
            if pulse == at {
                engine.change_program_with_patterns(plain_patch(mode), patterns(45, 75));
            }
            engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: pulse * 1_000_000 / 48,
                },
            ));
            play(&mut engine, 1_000);
            let step = engine
                .pattern_position(LayerId::A)
                .and_then(|position| position.steps[0]);
            if step != last && step.is_some() && pulse >= at {
                changes.push((pulse, step.unwrap()));
            }
            last = step;
        }
        // A step of the old program may still have played at `at`.
        changes.retain(|(pulse, _)| *pulse > at + 8);
        assert!(changes.len() > 10, "{changes:?}");
        assert!(
            changes.iter().all(|(pulse, _)| pulse % 6 == 0),
            "{mode:?} at {at}: {changes:?}"
        );
        // The first step came at the first or second sixteenth after the change.
        let (pulse, step) = changes[0];
        let first = pulse - 6 * u64::from(step);
        assert!(
            (at..at + 12).contains(&first),
            "{mode:?} at {at}: starts at {first}"
        );
    }
}

/// A pattern that keys run waits without a key. One that runs free and is chosen
/// then starts on the next sixteenth note of the clock.
#[test]
fn a_free_pattern_after_one_that_keys_run_starts_on_the_beat() {
    for run in [RunMode::KeyStart { rewind: true }, RunMode::KeyStep] {
        for at in 24..30u64 {
            let mut engine = engine();
            let patterns = patterns(40, 70);
            let free = BankEdit::Duplicate { pattern: 0 };
            assert!(patterns.layer_a.apply(free));
            let keys = KeySettings {
                run,
                transpose: Transpose::Off,
            };
            patterns
                .layer_a
                .selected_mut()
                .apply(PatternEdit::SetKeys(keys));
            engine.apply_patch_with_patterns(plain_patch(LayerMode::Normal), patterns);
            engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
            engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Start));
            let mut start = None;
            for pulse in 0..48u64 {
                engine.handle_control(ControlMessage::MidiRealtime(
                    MidiRealtimeEvent::TimingClock {
                        timestamp_micros: pulse * 1_000_000 / 48,
                    },
                ));
                if pulse == at {
                    engine.handle_control(ControlMessage::EditPattern {
                        target: LayerTarget::Edit,
                        edit: BankEdit::Select {
                            pattern: 1,
                            now: false,
                        },
                    });
                }
                play(&mut engine, 1_000);
                if start.is_none() && engine.active_notes().iter().next().is_some() {
                    start = Some(pulse);
                }
            }
            assert_eq!(start, Some(30), "{run:?} at {at}");
        }
    }
}

fn engine() -> Engine {
    Engine::new_with_effects_memory(48_000.0, vec![0.0; 48_000 * 4]).unwrap()
}

fn plain_patch(mode: LayerMode) -> Patch {
    let mut patch = Patch {
        mode,
        ..Patch::default()
    };
    for layer in [&mut patch.layer_a, &mut patch.layer_b] {
        layer.amplifier.eg_release = 0.001;
        layer.bpm = 120.0;
    }
    patch
}

/// One row on both layers, with a short note on every step.
fn patterns(note_a: u8, note_b: u8) -> &'static mut ProgramPatterns {
    let mut patterns = Box::new(ProgramPatterns::default());
    for (pattern, note) in [
        (&mut patterns.layer_a, note_a),
        (&mut patterns.layer_b, note_b),
    ] {
        let pattern = pattern.selected_mut();
        pattern.apply(PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::for_note(note),
        });
        for step in 0..16 {
            pattern.apply(PatternEdit::SetNoteStep {
                row: 0,
                step,
                value: NoteStep {
                    on: true,
                    length: StepLength::from_steps(0.5),
                    ..NoteStep::default()
                },
            });
        }
    }
    Box::leak(patterns)
}

fn play(engine: &mut Engine, frames: usize) {
    for _ in 0..frames.div_ceil(32) {
        engine.process_interleaved(&mut [0.0; 64], 2);
    }
}

fn transport(engine: &mut Engine, layer: LayerId, command: TransportCommand) {
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Explicit(layer.into()),
        command,
    });
}
