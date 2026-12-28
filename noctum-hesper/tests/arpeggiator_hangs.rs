//! Notes of the arpeggiator end once no key and no pedal holds them, whatever
//! changed in between.

use noctum_core::{
    VOICE_PACKS,
    arp::ArpSustainMode,
    control::{ControlMessage, LayerTarget, TransportCommand},
    sequencer::{BankEdit, KeySettings, NoteStep, PatternEdit, RowKind, RowSettings, RunMode},
};
use noctum_hesper::instrument::{ArpParam, ParamId, Patch, ProgramPatterns, SynthEngineWithMemory};

type Engine = SynthEngineWithMemory<Vec<f32>, VOICE_PACKS, 2>;

const KEY: u8 = 48;

#[test]
fn a_released_key_stops_when_the_pedal_is_lifted() {
    for unison in [false, true] {
        let mut engine = engine(&patch(true, unison));
        engine.note_on(KEY, 0.8);
        play(&mut engine);
        engine.sustain_pedal(true);
        engine.note_off(KEY);
        play(&mut engine);
        assert!(is_playing(&engine), "the pedal holds it, unison {unison}");
        engine.sustain_pedal(false);
        assert_silent(&mut engine, &format!("unison {unison}"));
    }
}

#[test]
fn notes_that_the_pedal_holds_in_unison_stop_beside_a_held_key() {
    let mut engine = engine(&patch(true, true));
    engine.note_on(KEY, 0.8);
    engine.note_on(KEY + 7, 0.8);
    engine.sustain_pedal(true);
    play_long(&mut engine);
    engine.sustain_pedal(false);
    engine.note_off(KEY + 7);
    engine.note_off(KEY);
    assert_silent(&mut engine, "after both keys");
}

#[test]
fn a_pedal_lifted_after_the_arpeggiator_changed_still_ends_notes() {
    for mode in [ArpSustainMode::ArpHoldMom, ArpSustainMode::ArpHold] {
        // Pressed before the arpeggiator is on, lifted when it takes the pedal.
        let mut engine = engine(&patch(false, false));
        set_arp(&mut engine, ArpParam::SustainMode, mode_value(mode));
        engine.note_on(KEY, 0.8);
        engine.sustain_pedal(true);
        engine.note_off(KEY);
        play(&mut engine);
        set_arp(&mut engine, ArpParam::Enabled, 1.0);
        engine.note_on(KEY, 0.8);
        play(&mut engine);
        engine.note_off(KEY);
        engine.sustain_pedal(false);
        assert_silent(&mut engine, &format!("{mode:?}"));

        // Pressed for the usual mode, lifted in another one.
        let mut engine = self::engine(&patch(true, false));
        engine.note_on(KEY, 0.8);
        engine.sustain_pedal(true);
        engine.note_off(KEY);
        play(&mut engine);
        set_arp(&mut engine, ArpParam::SustainMode, mode_value(mode));
        engine.sustain_pedal(false);
        assert_silent(&mut engine, &format!("changed to {mode:?}"));
    }
}

#[test]
fn a_pedal_lifted_while_the_arpeggiator_is_off_holds_nothing_later() {
    let mut engine = engine(&patch(true, false));
    engine.sustain_pedal(true);
    set_arp(&mut engine, ArpParam::Enabled, 0.0);
    engine.sustain_pedal(false);
    set_arp(&mut engine, ArpParam::Enabled, 1.0);
    engine.note_on(KEY, 0.8);
    play(&mut engine);
    engine.note_off(KEY);
    assert_silent(&mut engine, "after the key");
}

#[test]
fn a_key_released_after_a_pattern_stopped_ends_in_unison() {
    for unison in [false, true] {
        let mut engine = engine(&patch(true, unison));
        let kind = RowKind::Note {
            note: 80,
            fixed: false,
        };
        add_row(&mut engine, kind);
        run(&mut engine, TransportCommand::Start);
        engine.note_on(KEY, 0.8);
        play(&mut engine);
        run(&mut engine, TransportCommand::Stop);
        play(&mut engine);
        engine.note_off(KEY);
        assert_silent(&mut engine, &format!("unison {unison}"));
    }
}

#[test]
fn keys_that_the_pedal_holds_for_a_gate_row_do_not_go_to_the_arpeggiator() {
    let mut engine = engine(&patch(false, false));
    let keys = KeySettings {
        run: RunMode::KeyStart { rewind: true },
        ..KeySettings::default()
    };
    add_row(&mut engine, RowKind::Gate);
    edit_pattern(&mut engine, PatternEdit::SetKeys(keys));
    // The run mode changes at the next frame.
    play(&mut engine);
    engine.sustain_pedal(true);
    engine.note_on(KEY, 0.8);
    engine.note_off(KEY);
    play(&mut engine);
    set_arp(&mut engine, ArpParam::Enabled, 1.0);
    play(&mut engine);
    engine.sustain_pedal(false);
    assert_silent(&mut engine, "after the pedal");
}

#[test]
fn notes_that_the_pedal_held_before_a_gate_row_started_end_with_it() {
    let mut engine = engine(&patch(false, false));
    add_row(&mut engine, RowKind::Gate);
    engine.sustain_pedal(true);
    engine.note_on(KEY, 0.8);
    engine.note_off(KEY);
    engine.note_on(KEY + 7, 0.8);
    play(&mut engine);
    run(&mut engine, TransportCommand::Start);
    play(&mut engine);
    engine.note_off(KEY + 7);
    engine.sustain_pedal(false);
    assert_silent(&mut engine, "after the pedal");
}

#[test]
fn a_program_without_the_arpeggiator_drops_its_keys() {
    let mut engine = engine(&patch(true, false));
    engine.note_on(KEY, 0.8);
    play(&mut engine);
    engine.change_program(patch(false, false));
    play(&mut engine);
    engine.note_off(KEY);
    play(&mut engine);
    set_arp(&mut engine, ArpParam::Enabled, 1.0);
    assert_silent(&mut engine, "after the arpeggiator is on again");
}

fn engine(patch: &Patch) -> Engine {
    let mut engine = Engine::new_with_effects_memory(48_000.0, vec![0.0; 48_000 * 4]).unwrap();
    let patterns = Box::leak(Box::<ProgramPatterns>::default());
    engine.apply_patch_with_patterns(patch.clone(), patterns);
    engine
}

fn patch(arpeggiated: bool, unison: bool) -> Patch {
    let mut patch = Patch::default();
    let layer = &mut patch.layer_a;
    layer.arp.enabled = arpeggiated;
    layer.unison_enabled = unison;
    layer.amplifier.eg_release = 0.01;
    layer.bpm = 240.0;
    patch
}

fn set_arp(engine: &mut Engine, param: ArpParam, value: f32) {
    engine.handle_control(ControlMessage::edit_param(ParamId::Arp(param), value));
}

fn mode_value(mode: ArpSustainMode) -> f32 {
    match mode {
        ArpSustainMode::ArpHold => 0.0,
        ArpSustainMode::Sustain => 1.0,
        ArpSustainMode::ArpHoldMom => 2.0,
    }
}

/// Adds a row with its first step on.
fn add_row(engine: &mut Engine, kind: RowKind) {
    let settings = RowSettings {
        kind,
        ..RowSettings::default()
    };
    let step = NoteStep {
        on: true,
        ..NoteStep::default()
    };
    for edit in [
        PatternEdit::InsertRow { row: 0, settings },
        PatternEdit::SetNoteStep {
            row: 0,
            step: 0,
            value: step,
        },
    ] {
        edit_pattern(engine, edit);
    }
}

fn edit_pattern(engine: &mut Engine, edit: PatternEdit) {
    engine.handle_control(ControlMessage::EditPattern {
        target: LayerTarget::Edit,
        edit: BankEdit::Pattern { pattern: 0, edit },
    });
}

fn run(engine: &mut Engine, command: TransportCommand) {
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command,
    });
}

fn is_playing(engine: &Engine) -> bool {
    engine.active_notes().iter().next().is_some()
}

/// Checks that no note sounds or comes back.
#[track_caller]
fn assert_silent(engine: &mut Engine, case: &str) {
    play_long(engine);
    for _ in 0..50 {
        play(engine);
        assert!(!is_playing(engine), "a note hangs: {case}");
    }
}

fn play(engine: &mut Engine) {
    for _ in 0..32 {
        engine.process_interleaved(&mut [0.0; 64], 2);
    }
}

fn play_long(engine: &mut Engine) {
    for _ in 0..30 {
        play(engine);
    }
}
