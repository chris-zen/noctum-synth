use eframe::egui::{self, Key, Modifiers, Rect, pos2, vec2};

use noctum_core::{
    control::ModDestinationIndex,
    sequencer::{
        BankEdit, Direction, KeyEvent, MAX_ROWS, MAX_STEPS, NoteStep, NoteValue, ParamSettings,
        ParamStep, ParamTarget, Pattern, PatternBank, PatternEdit, PatternPosition, Percent, Rate,
        RateFeel, RowKind, RowSettings, Scale, ScaleKind, StepLength, StepOffset,
    },
};

use crate::sequencer::{
    Drum,
    list::BankEditor,
    test_host::{CUTOFF, FakeHost, PAN, PITCH},
    view::{
        grid::{followed_sixteenth, held_at_start, row_height, row_top},
        stroke::DRAW_MARGIN,
        values::{ParamValue, StepValue, bar_height, full_semitones},
    },
};

use super::*;

const SCREEN: egui::Vec2 = vec2(1_200.0, 800.0);

#[test]
fn keys_move_the_cursor_and_edit_the_step_there() {
    let mut view = View::with_rows(2);
    view.keys(&[
        PatternKey::Row(1),
        PatternKey::Step(1),
        PatternKey::Step(1),
        PatternKey::Toggle,
        PatternKey::Change(1),
        PatternKey::Lengthen(1),
        PatternKey::Show(0),
        PatternKey::Change(-1),
        PatternKey::Show(3),
        PatternKey::Change(-1),
        PatternKey::Change(-1),
        PatternKey::Show(4),
        PatternKey::Change(1),
        PatternKey::Show(5),
        PatternKey::Change(1),
        PatternKey::Change(-1),
        PatternKey::Slide,
    ]);
    let expected = NoteStep {
        on: true,
        slide: true,
        velocity: 95,
        pitch: 1,
        length: StepLength::from_steps(1.25),
        offset: StepOffset::from_percent(-10.0),
        repeats: 2,
        chance: 95,
        ..NoteStep::default()
    };
    assert_eq!(view.pattern().rows[1].note_steps()[2], expected);
    view.keys(&[
        PatternKey::Copy,
        PatternKey::Step(1),
        PatternKey::Paste,
        PatternKey::Step(-1),
        PatternKey::Clear,
    ]);
    assert_eq!(view.pattern().rows[1].note_steps()[2], NoteStep::default());
    assert_eq!(view.pattern().rows[1].note_steps()[3], expected);
    view.keys(&[PatternKey::Mute]);
    assert!(view.pattern().rows[1].settings.muted);
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn the_cursor_wraps_in_a_row_and_stops_at_the_last_one() {
    let mut view = View::with_rows(2);
    view.keys(&[PatternKey::Step(-1)]);
    assert_eq!(view.cursor(), Cursor { row: 0, step: 15 });
    view.keys(&[PatternKey::Step(1), PatternKey::Row(-1)]);
    assert_eq!(view.cursor(), Cursor { row: 0, step: 0 });
    view.keys(&[PatternKey::Row(1), PatternKey::Row(1)]);
    assert_eq!(view.cursor(), Cursor { row: 1, step: 0 });
}

#[test]
fn the_playback_is_followed_along_a_row_that_runs_past_the_loop() {
    let mut pattern = View::with_rows(1).pattern().clone();
    let mut position = PatternPosition {
        sixteenth: 3,
        ..PatternPosition::default()
    };
    position.steps[0] = Some(19);
    assert_eq!(followed_sixteenth(&pattern, position), 3.0);
    pattern.rows[0].settings.step_count = 32;
    pattern.repeat.restart_rows = false;
    assert_eq!(followed_sixteenth(&pattern, position), 19.0);
    pattern.repeat.restart_rows = true;
    assert_eq!(followed_sixteenth(&pattern, position), 3.0);
}

#[test]
fn dragging_the_end_of_the_loop_on_the_ruler_changes_its_length() {
    let mut view = View::with_rows(1);
    view.frame(Vec::new());
    let at = |view: &View, sixteenth: f32| {
        pos2(
            view.view.grid_left + HEADER_WIDTH + sixteenth * view.view.zoom,
            view.view.grid_top + RULER_HEIGHT / 2.0,
        )
    };
    let path = [at(&view, 16.0), at(&view, 14.0), at(&view, 12.0)];
    view.drag(&path, Modifiers::NONE);
    assert_eq!(view.pattern().repeat.length, 12);
    assert_eq!(view.played().selected(), view.pattern());
    // Away from the end a drag does nothing.
    view.drag(&[at(&view, 4.0), at(&view, 8.0)], Modifiers::NONE);
    assert_eq!(view.pattern().repeat.length, 12);
}

#[test]
fn another_row_keeps_the_time_of_the_cursor() {
    let mut view = View::with_rows(2);
    view.pattern_mut().rows[1].settings.rate = Rate::new(NoteValue::Eighth, RateFeel::Straight);
    view.view.cursor[0].step = 5;
    view.keys(&[PatternKey::Row(1)]);
    assert_eq!(view.cursor(), Cursor { row: 1, step: 2 });
}

#[test]
fn showing_a_step_does_not_change_it() {
    let mut view = View::with_rows(1);
    let note = NoteStep {
        on: true,
        offset: StepOffset::from_percent(12.4),
        length: StepLength::from_steps(0.337),
        ..NoteStep::default()
    };
    view.pattern_mut().rows[0].note_steps_mut()[0] = note;
    view.frame(Vec::new());
    assert_eq!(view.pattern().rows[0].note_steps()[0], note);

    view.insert_param(1, CUTOFF);
    view.insert_param(2, PITCH);
    for row in [1, 2] {
        view.view.cursor[0] = Cursor { row, step: 0 };
        // The values of a sequencer that counts them in 125ths.
        for value in 0..=125_u8 {
            let percent = f32::from(value) * 100.0 / 125.0;
            let step = ParamStep {
                on: true,
                value: Percent::from_percent(percent),
                ..ParamStep::default()
            };
            view.pattern_mut().rows[row].param_steps_mut()[0] = step;
            view.frame(Vec::new());
            let shown = view.pattern().rows[row].param_steps()[0];
            assert_eq!(shown, step, "row {row}, {value}");
        }
    }
}

#[test]
fn keys_do_nothing_without_rows() {
    let mut view = View::with_rows(0);
    view.keys(&[PatternKey::Row(1), PatternKey::Toggle, PatternKey::Paste]);
    assert_eq!(view.pattern(), &Pattern::default());
}

#[test]
fn page_keys_select_another_pattern_and_stop_at_the_last() {
    let mut view = View::with_rows(1);
    view.edit_bank(BankEdit::Insert { pattern: 1 });
    view.keys(&[PatternKey::Pattern(1), PatternKey::Pattern(1)]);
    assert_eq!(view.host.banks[0].selected_index(), 1);
    // The keys now edit that one, which has no rows.
    view.keys(&[PatternKey::Toggle, PatternKey::Pattern(-1)]);
    view.keys(&[PatternKey::Toggle]);
    assert!(view.pattern().rows[0].note_steps()[0].on);
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn with_a_scale_the_pitch_key_stays_in_it() {
    let mut view = View::with_rows(1);
    view.pattern_mut().scale.scale = Some(Scale {
        root: 0,
        kind: ScaleKind::Major,
    });
    // The row plays 36, a C.
    for (key, pitch) in [(1, 2), (1, 4), (1, 5), (-1, 4)] {
        view.keys(&[PatternKey::Change(key)]);
        assert_eq!(view.pattern().rows[0].note_steps()[0].pitch, pitch);
    }
    view.pattern_mut().rows[0].settings.kind = RowKind::Note {
        note: 36,
        fixed: true,
    };
    view.keys(&[PatternKey::Change(-1)]);
    assert_eq!(view.pattern().rows[0].note_steps()[0].pitch, 3);
}

#[test]
fn the_length_key_steps_through_quarters_of_a_step() {
    let mut step = NoteStep {
        length: StepLength::MIN,
        ..NoteStep::default()
    };
    StepValue::Length.change(&mut step, 1);
    assert_eq!(step.length.steps(), 0.25);
    StepValue::Length.change(&mut step, 1);
    assert_eq!(step.length.steps(), 0.5);
    for _ in 0..3 {
        StepValue::Length.change(&mut step, -1);
    }
    assert_eq!(step.length, StepLength::MIN);
}

#[test]
fn the_offset_key_reaches_every_multiple_and_the_ends() {
    let mut step = NoteStep::default();
    let mut shown = Vec::new();
    for _ in 0..11 {
        StepValue::Offset.change(&mut step, 1);
        shown.push(step.offset.percent().round() as i32);
    }
    assert_eq!(shown, [5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 50]);
    for _ in 0..20 {
        StepValue::Offset.change(&mut step, -1);
    }
    assert_eq!(step.offset, StepOffset::MIN);
}

#[test]
fn clicks_turn_a_step_on_select_it_and_turn_it_off() {
    let mut view = View::with_rows(2);
    view.frame(Vec::new());
    let step = |view: &View, step: usize| view.pattern().rows[1].note_steps()[step].on;
    view.click(1, 3);
    assert!(step(&view, 3));
    assert_eq!(view.cursor(), Cursor { row: 1, step: 3 });
    view.click(1, 5);
    view.click(1, 3);
    assert!(step(&view, 3), "only selected");
    view.click(1, 3);
    assert!(!step(&view, 3));
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn keys_edit_the_value_of_a_parameter_step() {
    let mut view = View::with_rows(1);
    view.insert_param(1, CUTOFF);
    view.keys(&[
        PatternKey::Row(1),
        PatternKey::Toggle,
        PatternKey::Change(1),
        PatternKey::Change(1),
        // Not a setting of a parameter step.
        PatternKey::Show(4),
        PatternKey::Lengthen(1),
        PatternKey::Change(1),
        PatternKey::Show(1),
        PatternKey::Change(-1),
        PatternKey::Slide,
    ]);
    let expected = ParamStep {
        on: true,
        glide: true,
        value: Percent::from_percent(15.0),
        chance: 95,
    };
    assert_eq!(view.pattern().rows[1].param_steps()[0], expected);
    // A step can only be pasted into a row of its own kind.
    view.keys(&[
        PatternKey::Copy,
        PatternKey::Step(1),
        PatternKey::Paste,
        PatternKey::Row(-1),
        PatternKey::Paste,
    ]);
    assert_eq!(view.pattern().rows[1].param_steps()[1], expected);
    assert_eq!(view.pattern().rows[0].note_steps()[1], NoteStep::default());
    view.keys(&[PatternKey::Row(1), PatternKey::Clear]);
    assert_eq!(
        view.pattern().rows[1].param_steps()[1],
        ParamStep::default()
    );
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn a_pitch_changes_and_shows_in_half_semitones() {
    for amount in [100.0, 50.0, -30.0] {
        let settings = RowSettings::for_param(ParamSettings {
            target: ParamTarget::Destination(PITCH),
            amount: Percent::from_percent(amount),
            ..ParamSettings::default()
        });
        let view = View::with_rows(0);
        let full = full_semitones(&view.host, &settings);
        let mut step = ParamStep::default();
        let mut shown = Vec::new();
        for _ in 0..24 {
            ParamValue::Value.change(full, &mut step, 1);
            shown.push(ParamValue::Value.text(full, &step));
        }
        assert_eq!(shown[..3], ["+0.5", "+1", "+1.5"], "{amount} %");
        assert_eq!(shown[23], "+12", "{amount} %");
    }
}

#[test]
fn changing_a_parameter_step_with_a_key_turns_it_on() {
    let mut view = View::with_rows(0);
    view.insert_param(0, CUTOFF);
    view.keys(&[
        PatternKey::Change(1),
        PatternKey::Step(1),
        PatternKey::Slide,
        PatternKey::Toggle,
    ]);
    let steps = view.pattern().rows[0].param_steps();
    assert!(steps[0].on);
    assert_eq!(steps[0].value, Percent::from_percent(5.0));
    assert!(steps[1].glide && !steps[1].on, "turned off again");
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn a_new_row_goes_to_the_end_and_a_parameter_row_has_its_steps_on() {
    let mut view = View::with_rows(3);
    view.add_row("Note");
    assert_eq!(view.pattern().rows[3].settings.kind, RowKind::note(39));
    assert_eq!(view.cursor(), Cursor { row: 3, step: 0 });
    assert!(!view.pattern().rows[3].note_steps()[0].on);
    view.view.cursor[0].row = 1;
    view.add_row("Parameter");
    assert_eq!(view.cursor(), Cursor { row: 4, step: 0 });
    let steps = view.pattern().rows[4].param_steps();
    assert_eq!(steps.len(), MAX_STEPS);
    assert!(
        steps
            .iter()
            .all(|step| step.on && step.value == Percent::ZERO)
    );
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn dragging_a_row_moves_it_with_the_cursor() {
    let mut view = View::with_rows(4);
    view.view.cursor[0] = Cursor { row: 1, step: 3 };
    view.frame(Vec::new());
    let notes = |view: &View| {
        let rows = view.pattern().rows.iter();
        rows.map(|row| match row.settings.kind {
            RowKind::Note { note, .. } => note,
            _ => 0,
        })
        .collect::<Vec<_>>()
    };
    let header = |view: &View, row: usize, down: f32| {
        let top = view.view.grid_top + RULER_HEIGHT + row_top(view.pattern(), row);
        pos2(view.view.grid_left + 40.0, top + down)
    };
    // Below the middle of the last row.
    let path = [header(&view, 0, 10.0), header(&view, 3, 30.0)];
    view.drag(&path, Modifiers::NONE);
    assert_eq!(notes(&view), [37, 38, 39, 36]);
    assert_eq!(view.cursor(), Cursor { row: 0, step: 3 });
    assert_eq!(view.view.take_change().unwrap(), "A row 1 moved to 4");
    // Above the middle of the second row.
    let path = [header(&view, 3, 10.0), header(&view, 1, 5.0)];
    view.drag(&path, Modifiers::NONE);
    assert_eq!(notes(&view), [37, 36, 38, 39]);
    // Back to its own place.
    let path = [
        header(&view, 1, 10.0),
        header(&view, 3, 10.0),
        header(&view, 1, 20.0),
    ];
    view.drag(&path, Modifiers::NONE);
    assert_eq!(notes(&view), [37, 36, 38, 39]);
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn a_fast_stroke_draws_every_step_between() {
    let mut view = View::with_rows(1);
    view.insert_param(1, CUTOFF);
    view.frame(Vec::new());
    // From the lowest value of step 1 to the highest of step 11.
    let path = [view.step_pos(1, 0, 0.0), view.step_pos(1, 10, 1.0)];
    view.drag(&path, Modifiers::SHIFT);
    let steps = view.pattern().rows[1].param_steps();
    let values: Vec<_> = steps[..12]
        .iter()
        .map(|step| step.value.percent().round() as i32)
        .collect();
    let line = [-100, -80, -60, -40, -20, 0, 20, 40, 60, 80, 100, 0];
    assert_eq!(values, line);
    assert!(steps[..11].iter().all(|step| step.on));
    assert!(!steps[11].on);
    assert_eq!(view.cursor(), Cursor { row: 1, step: 10 });
    assert_eq!(view.view.take_change().unwrap(), "A row 2: value drawn");

    // The other way, out of the row and past its start.
    let above = view.step_pos(1, 4, 0.5) - vec2(0.0, 90.0);
    let path = [view.step_pos(1, 4, 0.5), above, above - vec2(400.0, 0.0)];
    view.drag(&path, Modifiers::SHIFT);
    let steps = view.pattern().rows[1].param_steps();
    assert!(steps[..5].iter().all(|step| step.value == Percent::MAX));
    assert_eq!(view.pattern().rows[0].note_steps()[0], NoteStep::default());
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn velocities_are_drawn_only_on_notes() {
    let mut view = View::with_rows(1);
    view.view.shown = StepValue::Velocity;
    for step in [1, 4] {
        view.pattern_mut().rows[0].note_steps_mut()[step].on = true;
    }
    view.pattern_mut().rows[0].note_steps_mut()[4].length = StepLength::from_steps(3.0);
    view.host.played[0] = view.host.banks[0].clone();
    view.frame(Vec::new());
    let path = [view.step_pos(0, 0, 1.0), view.step_pos(0, 3, 1.0)];
    view.drag(&path, Modifiers::SHIFT);
    // Over the second step that the long note fills.
    let path = [view.step_pos(0, 5, 0.7)];
    view.drag(&path, Modifiers::SHIFT);
    let steps = view.pattern().rows[0].note_steps();
    let on: Vec<_> = (0..16).filter(|&step| steps[step].on).collect();
    assert_eq!(on, [1, 4]);
    assert_eq!((steps[0].velocity, steps[1].velocity), (100, 127));
    assert!((62..=66).contains(&steps[4].velocity), "{:?}", steps[4]);
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn every_setting_can_be_drawn_from_its_lowest_to_its_highest() {
    let settings = RowSettings::for_note(60);
    let drawn = |shown: StepValue, height| {
        let mut step = NoteStep::default();
        shown.draw(&settings, None, &mut step, height);
        shown.text(&settings, &step, false)
    };
    for (shown, low, high) in [
        (StepValue::Velocity, "1", "127"),
        (StepValue::Pitch, "C2", "C4"),
        (StepValue::Length, "0.06", "1"),
        (StepValue::Offset, "-50%", "+50%"),
        (StepValue::Repeat, "x1", "x8"),
        (StepValue::Chance, "0%", "100%"),
    ] {
        assert_eq!([drawn(shown, 0.0), drawn(shown, 1.0)], [low, high]);
    }
    let scale = Scale {
        root: 0,
        kind: ScaleKind::Major,
    };
    for height in 0..=20 {
        let mut step = NoteStep::default();
        let height = height as f32 / 20.0;
        StepValue::Pitch.draw(&settings, Some(scale), &mut step, height);
        assert!(scale.contains(step.note(60)));
    }
    // A bar ends where the pointer is.
    for velocity in [1, 40, 100, 127] {
        let mut step = NoteStep::default();
        StepValue::Velocity.draw(&settings, None, &mut step, bar_height(velocity));
        assert_eq!(step.velocity, velocity);
    }
}

#[test]
fn the_settings_of_every_kind_of_row_fit_a_small_window() {
    let mut view = View::with_rows(1);
    view.screen = vec2(900.0, 760.0);
    view.insert_param(1, CUTOFF);
    view.insert_param(2, PITCH);
    for row in 0..3 {
        view.view.cursor[0] = Cursor { row, step: 0 };
        view.frame(Vec::new());
        view.frame(Vec::new());
        assert!(view.right <= 900.0, "row {row} ends at {}", view.right);
    }
}

#[test]
fn a_click_finds_the_step_among_rows_of_both_heights() {
    let mut view = View::with_rows(1);
    view.insert_param(0, PAN);
    view.frame(Vec::new());
    view.click(1, 3);
    assert!(view.pattern().rows[1].note_steps()[3].on);
    view.click(0, 2);
    assert!(view.pattern().rows[0].param_steps()[2].on);
    assert_eq!(view.cursor(), Cursor { row: 0, step: 2 });
}

#[test]
fn a_row_only_known_to_play_forward_shows_what_it_starts_with() {
    let mut settings = RowSettings::for_param(ParamSettings::default());
    let mut steps = [ParamStep::default(); 4];
    assert_eq!(held_at_start(&settings, &steps), None);
    steps[1].on = true;
    steps[1].value = Percent::MAX;
    assert_eq!(held_at_start(&settings, &steps), Some(1.0));
    settings.direction = Direction::Random;
    assert_eq!(held_at_start(&settings, &steps), None);
}

#[test]
fn claimed_keys_leave_the_ones_that_play_notes() {
    let event = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let kept = [
        event(Key::A, Modifiers::NONE),
        event(Key::Z, Modifiers::COMMAND),
        event(Key::ArrowUp, Modifiers::COMMAND),
    ];
    let mut input = egui::RawInput::default();
    input.events.extend(kept.iter().cloned());
    input.events.extend([
        event(Key::ArrowUp, Modifiers::SHIFT),
        event(Key::Num1, Modifiers::NONE),
        event(Key::M, Modifiers::NONE),
        event(Key::Num7, Modifiers::NONE),
        egui::Event::Copy,
    ]);
    assert_eq!(
        take_keys(&mut input),
        [
            PatternKey::Change(1),
            PatternKey::Show(0),
            PatternKey::Mute,
            PatternKey::Slide,
            PatternKey::Copy,
        ]
    );
    assert_eq!(input.events, kept);
}

#[test]
fn chords_fill_an_empty_pattern_at_the_cursor() {
    let mut view = View::with_rows(0);
    view.keys(&[PatternKey::Record]);
    assert_eq!(view.host.recorded, [(0, true)]);
    view.host.playback[0].recording = true;
    view.chord(&[48, 52]);
    view.chord(&[48]);
    view.frame(Vec::new());
    let on = |view: &View, row: usize| {
        let steps = view.pattern().rows[row].note_steps().iter().enumerate();
        let on = steps.filter(|(_, step)| step.on);
        on.map(|(index, step)| (index, step.length.steps()))
            .collect::<Vec<_>>()
    };
    assert_eq!(on(&view, 0), [(0, 1.0), (1, 1.0)]);
    assert_eq!(on(&view, 1), [(0, 1.0)]);
    assert_eq!(view.cursor(), Cursor { row: 0, step: 2 });
    view.view.replace = true;
    view.keys(&[PatternKey::Step(-1)]);
    view.chord(&[52]);
    assert_eq!(on(&view, 0), [(0, 1.0)]);
    assert_eq!(view.played(), view.host.banks[0]);
}

#[test]
fn a_note_without_a_row_is_reported_until_the_next_one() {
    let mut view = View::with_rows(MAX_ROWS);
    for row in &mut view.pattern_mut().rows {
        row.settings.kind = RowKind::note(36);
    }
    view.host.playback[0].recording = true;
    view.chord(&[127]);
    assert!(view.view.lost_note);
    view.chord(&[36]);
    assert!(!view.view.lost_note);
    assert!(view.pattern().rows[0].note_steps()[1].on);
}

#[test]
fn the_largest_pattern_draws_only_what_is_visible() {
    let mut view = View::with_rows(MAX_ROWS);
    for row in &mut view.pattern_mut().rows {
        row.settings.step_count = MAX_STEPS as u8;
        row.note_steps_mut().fill(NoteStep {
            on: true,
            ..NoteStep::default()
        });
    }
    view.frame(Vec::new());
    let shapes = view.frame(Vec::new());
    let steps = MAX_ROWS * MAX_STEPS;
    assert!(shapes < steps / 2, "{shapes} shapes for {steps} steps");
}

/// Each drum has its row from the start, and is called by its name.
#[test]
fn a_drum_instrument_has_rows_with_names_and_records_into_them() {
    let mut view = View::with_rows(0);
    view.view = PatternView::for_drums();
    view.host.drums = [(36, "Kick"), (37, "Hat")]
        .map(|(note, name)| Drum {
            note,
            name: name.to_owned(),
        })
        .to_vec();
    view.host.banks[0].apply(BankEdit::Select {
        pattern: 0,
        now: false,
    });
    BankEditor {
        host: &mut view.host,
        layer: 0,
    }
    .add(1);
    view.keys(&[PatternKey::Pattern(1)]);
    view.chord(&[37]);
    view.add_row("Kick");
    let rows: Vec<_> = view.pattern().rows.iter().map(|row| row.settings).collect();
    assert_eq!(rows, [36, 37, 36].map(RowSettings::for_drum));
    assert!(view.pattern().rows[1].note_steps()[0].on);
    assert_eq!(view.played(), view.host.banks[0]);

    let texts = view.texts();
    for shown in ["Kick", "Hat", "Row 3: Kick", "Offset"] {
        assert!(texts.iter().any(|text| text == shown), "{shown}: {texts:?}");
    }
    for hidden in [
        "Length",
        "Scale",
        "Sequence",
        "Transpose",
        "Per pitch",
        "Fixed notes",
    ] {
        assert!(!texts.iter().any(|text| text == hidden), "{hidden}");
    }
    // Its length says nothing.
    let before = view.played();
    view.keys(&[PatternKey::Lengthen(1)]);
    assert_eq!(view.played(), before);
}

/// The editor of layer A, driven frame by frame.
struct View {
    ctx: egui::Context,
    view: PatternView,
    host: FakeHost,
    time: f64,
    screen: egui::Vec2,
    /// How far the last frame reached to the right.
    right: f32,
}

impl View {
    fn with_rows(count: usize) -> Self {
        let mut host = FakeHost::default();
        for row in 0..count {
            host.banks[0].selected_mut().apply(PatternEdit::InsertRow {
                row: row as u8,
                settings: RowSettings::for_note(36 + row as u8),
            });
        }
        host.played = host.banks.clone();
        Self {
            ctx: egui::Context::default(),
            // So that the places of the steps are known before the first frame.
            view: PatternView {
                fit: false,
                ..PatternView::default()
            },
            host,
            time: 0.0,
            screen: SCREEN,
            right: 0.0,
        }
    }

    /// Adds a parameter row, here and in what plays.
    fn insert_param(&mut self, row: u8, destination: ModDestinationIndex) {
        let settings = RowSettings::for_param(ParamSettings {
            target: ParamTarget::Destination(destination),
            ..ParamSettings::default()
        });
        let edit = PatternEdit::InsertRow { row, settings };
        self.host.played[0].selected_mut().apply(edit);
        self.pattern_mut().apply(edit);
    }

    /// Edits the patterns, here and in what plays.
    fn edit_bank(&mut self, edit: BankEdit) {
        self.host.played[0].apply(edit);
        self.host.banks[0].apply(edit);
    }

    fn pattern(&self) -> &Pattern {
        self.host.banks[0].selected()
    }

    fn pattern_mut(&mut self) -> &mut Pattern {
        self.host.banks[0].selected_mut()
    }

    fn cursor(&self) -> Cursor {
        self.view.cursor[0].within(self.pattern()).unwrap()
    }

    fn keys(&mut self, keys: &[PatternKey]) {
        for key in keys {
            self.view.handle_key(*key, &mut self.host, 0);
        }
    }

    /// Presses and releases these keys while the pattern is stopped.
    fn chord(&mut self, notes: &[u8]) {
        let press = notes.iter().map(|&note| KeyEvent::Press {
            note,
            velocity: 100,
            place: None,
        });
        let release = notes
            .iter()
            .map(|&note| KeyEvent::Release { note, tick: 0 });
        for key in press.chain(release) {
            self.view.record_key(&mut self.host, 0, key);
        }
    }

    fn played(&self) -> PatternBank {
        self.host.played[0].clone()
    }

    /// Draws a frame and returns how many shapes it has.
    fn frame(&mut self, events: Vec<egui::Event>) -> usize {
        self.frame_with(events, Modifiers::NONE).shapes.len()
    }

    fn frame_with(&mut self, events: Vec<egui::Event>, modifiers: Modifiers) -> egui::FullOutput {
        self.time += 0.35;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, self.screen)),
            modifiers,
            time: Some(self.time),
            events,
            ..Default::default()
        };
        self.ctx.run_ui(input, |ui| {
            self.view.show(ui, &mut self.host, 0);
            self.right = self.view.right;
        })
    }

    fn texts(&mut self) -> Vec<String> {
        let output = self.frame_with(Vec::new(), Modifiers::NONE);
        let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(it) => Some(it.galley.text().to_owned()),
            _ => None,
        });
        texts.collect()
    }

    /// A place in a step, from its lowest value at 0 to its highest at 1.
    fn step_pos(&self, row: usize, step: usize, height: f32) -> egui::Pos2 {
        let pattern = self.pattern();
        let range = row_height(&pattern.rows[row]) - 2.0 * DRAW_MARGIN;
        let bottom = row_top(pattern, row) + DRAW_MARGIN + range;
        pos2(
            self.view.grid_left + HEADER_WIDTH + (step as f32 + 0.5) * self.view.zoom,
            self.view.grid_top + RULER_HEIGHT + bottom - height * range,
        )
    }

    fn click(&mut self, row: usize, step: usize) {
        self.click_at(self.step_pos(row, step, 0.5));
    }

    fn click_at(&mut self, pos: egui::Pos2) {
        self.drag(&[pos], Modifiers::NONE);
    }

    /// Presses at the first of `path`, goes to the others, a frame each, and
    /// releases at the last.
    fn drag(&mut self, path: &[egui::Pos2], modifiers: Modifiers) {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        let (first, last) = (path[0], path[path.len() - 1]);
        // Held before the press, as egui looks up what is under the pointer
        // in the frame before.
        self.frame_with(vec![egui::Event::PointerMoved(first)], modifiers);
        self.frame_with(vec![button(first, true)], modifiers);
        for &pos in &path[1..] {
            self.frame_with(vec![egui::Event::PointerMoved(pos)], modifiers);
        }
        self.frame_with(vec![button(last, false)], modifiers);
        self.frame(Vec::new());
    }

    /// Adds a row with the button and an entry of its menu.
    fn add_row(&mut self, kind: &str) {
        self.frame(Vec::new());
        for text in ["+", kind] {
            let output = self.frame_with(Vec::new(), Modifiers::NONE);
            // The first "+" adds a pattern.
            let place = output
                .shapes
                .iter()
                .rev()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(it) if it.galley.text() == text => {
                        Some(it.visual_bounding_rect().center())
                    }
                    _ => None,
                });
            self.click_at(place.expect(text));
        }
    }
}
