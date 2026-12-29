//! The settings around the grid: of the pattern, of what is shown, and of the
//! row and the step at the cursor.

use std::ops::RangeInclusive;

use eframe::egui;

use noctum_core::sequencer::{
    Direction, MAX_STEPS, NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternEdit,
    Percent, Rate, RowKind, RowSettings, RowSteps, RunMode, Scale, ScaleKind, ScaleSettings,
    StepLength, StepOffset, Swing, Transpose,
    pattern::{MAX_LOOP_LENGTH, MAX_REPEATS},
};

use crate::{
    note_name::NoteNaming,
    sequencer::{
        SequencerHost,
        view::{
            Cursor, PITCH_INCREMENT, PatternEditor, PatternView, ZOOM, switch,
            values::{
                ParamValue, StepValue, full_semitones, glide_text, note_name, played_note,
                row_name, target_name,
            },
        },
    },
    widgets::segmented::{segment, segmented},
};

/// Space between the lines of settings of the row and the step.
const SETTING_GAP: f32 = 8.0;
const ROOT_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
impl PatternView {
    /// What of the pattern is shown, and how. None of it changes the pattern.
    pub(super) fn view_options(
        &mut self,
        ui: &mut egui::Ui,
        editor: &PatternEditor<'_, impl SequencerHost>,
    ) {
        let help = "What the steps show. Hold Shift and drag over them to draw it";
        let cursor = self.cursor[editor.layer].within(editor.pattern());
        let on_param_row = cursor
            .is_some_and(|cursor| editor.pattern().rows[cursor.row].settings.param().is_some());
        segmented(ui, |ui| {
            if on_param_row {
                let count = ParamValue::ALL.len();
                for (index, value) in ParamValue::ALL.into_iter().enumerate() {
                    let button = switch(self.shown_param == value, value.name());
                    let button = segment(ui, button, index, count);
                    if ui.add(button).on_hover_text(help).clicked() {
                        self.shown_param = value;
                    }
                }
            } else {
                let values = StepValue::all(self.drums);
                let count = values.len();
                for (index, &value) in values.iter().enumerate() {
                    let button = switch(self.shown == value, value.name());
                    let button = segment(ui, button, index, count);
                    if ui.add(button).on_hover_text(help).clicked() {
                        self.shown = value;
                    }
                }
            }
        });
        ui.separator();
        ui.label("Zoom");
        ui.add(egui::Slider::new(&mut self.zoom, ZOOM).show_value(false));
        if ui
            .button("Fit")
            .on_hover_text("Show the whole pattern")
            .clicked()
        {
            self.fit = true;
        }
        ui.checkbox(&mut self.follow, "Follow")
            .on_hover_text("Scroll with the playback");
    }
}

/// What makes the pattern play, and what played keys do to it.
pub(super) fn playback_settings(
    ui: &mut egui::Ui,
    editor: &mut PatternEditor<'_, impl SequencerHost>,
) {
    let mut keys = editor.pattern().keys;
    let key_start = match keys.run {
        RunMode::KeyStart { .. } => keys.run,
        _ => RunMode::KeyStart { rewind: true },
    };
    let blocked = editor.host.arp_takes_keys(editor.layer);
    segmented(ui, |ui| {
        let modes = [RunMode::Free, key_start, RunMode::KeyStep];
        for (index, mode) in modes.into_iter().enumerate() {
            let enabled = !(blocked && matches!(mode, RunMode::KeyStart { .. }));
            let button = switch(keys.run == mode, run_name(mode));
            let button = segment(ui, button, index, modes.len());
            if ui
                .add_enabled(enabled, button)
                .on_hover_text(run_help(mode))
                .on_disabled_hover_text("The arpeggiator has the keys. Turn it off to use this")
                .clicked()
            {
                keys.run = mode;
            }
        }
    });
    if let RunMode::KeyStart { rewind } = &mut keys.run {
        toggle(
            ui,
            rewind,
            "Retrigger",
            "A new key starts again. Off, it goes on with the next step",
        );
    }
    let mut transposes = keys.transpose == Transpose::On;
    let by = if editor.pattern().scale.scale.is_some() {
        "notes of the scale"
    } else {
        "semitones"
    };
    let help =
        format!("Keys move the notes by {by} and do not sound themselves. Middle C is no change");
    toggle(ui, &mut transposes, "Transpose", &help);
    keys.transpose = if transposes {
        Transpose::On
    } else {
        Transpose::Off
    };
    // Neither the loop nor its length matter to a step for each key.
    if keys.run != RunMode::KeyStep {
        loop_settings(ui, editor);
    }
    if keys != editor.pattern().keys {
        editor.apply(PatternEdit::SetKeys(keys));
    }
}

/// When the pattern starts over.
pub(super) fn loop_settings(ui: &mut egui::Ui, editor: &mut PatternEditor<'_, impl SequencerHost>) {
    let mut repeat = editor.pattern().repeat;
    ui.label("Loop");
    ui.add(
        egui::DragValue::new(&mut repeat.length)
            .range(1..=MAX_LOOP_LENGTH)
            .speed(0.1),
    )
    .on_hover_text("Length in sixteenth notes: 16 is a bar");
    toggle(
        ui,
        &mut repeat.restart_rows,
        "Restart",
        "Every row goes back to its start when the loop ends",
    );
    if repeat != editor.pattern().repeat {
        editor.apply(PatternEdit::SetLoop(repeat));
    }
}

/// A [`switch`] that turns `on` over.
fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str, help: &str) {
    if ui.add(switch(*on, label)).on_hover_text(help).clicked() {
        *on = !*on;
    }
}

/// The scale that the notes are fitted to.
pub(super) fn scale_settings(
    ui: &mut egui::Ui,
    editor: &mut PatternEditor<'_, impl SequencerHost>,
) {
    ui.label("Scale");
    let scale = editor.pattern().scale.scale;
    let mut root = scale.map_or(0, |scale| scale.root);
    let mut kind = scale.map(|scale| scale.kind);
    if kind.is_some() {
        egui::ComboBox::from_id_salt("pattern_scale_root")
            .width(48.0)
            .selected_text(ROOT_NAMES[usize::from(root)])
            .show_ui(ui, |ui| {
                for (value, name) in ROOT_NAMES.into_iter().enumerate() {
                    ui.selectable_value(&mut root, value as u8, name);
                }
            });
    }
    egui::ComboBox::from_id_salt("pattern_scale_kind")
        .width(150.0)
        .height(360.0)
        .selected_text(kind.map_or("None", ScaleKind::name))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut kind, None, "None");
            for option in ScaleKind::ALL {
                ui.selectable_value(&mut kind, Some(option), option.name());
            }
        })
        .response
        .on_hover_text("Notes play as the nearest one of the scale");
    let settings = ScaleSettings {
        scale: kind.map(|kind| Scale { root, kind }),
    };
    if settings != editor.pattern().scale {
        editor.apply(PatternEdit::SetScale(settings));
    }
}

const fn run_name(run: RunMode) -> &'static str {
    match run {
        RunMode::Free => "Sequence",
        RunMode::KeyStart { .. } => "Key",
        RunMode::KeyStep => "Step",
    }
}

const fn run_help(run: RunMode) -> &'static str {
    match run {
        RunMode::Free => "Play and Stop, or MIDI Start and Stop start it",
        RunMode::KeyStart { .. } => "It plays while a key is held",
        RunMode::KeyStep => "Every key plays the next step of all rows",
    }
}

pub(super) fn row_panel(
    ui: &mut egui::Ui,
    editor: &mut PatternEditor<'_, impl SequencerHost>,
    row: usize,
) {
    let before = editor.pattern().rows[row].settings;
    let mut settings = before;
    let mut remove = false;
    let drums = editor.host.drums();
    ui.horizontal(|ui| {
        match &mut settings.kind {
            RowKind::Note { note, .. } => {
                let name = row_name(editor.host, *note);
                ui.strong(format!("Row {}: {name}", row + 1));
            }
            RowKind::Param(param) => {
                ui.strong(format!("Row {} moves", row + 1));
                target_combo(ui, editor.host, editor.pattern(), row, &mut param.target);
            }
            RowKind::Gate => {
                ui.strong(format!("Row {}: gate for the held keys", row + 1));
            }
        }
        remove = ui.button("Remove").clicked();
    });
    header_gap(ui);
    egui::Grid::new("pattern_row_settings")
        .num_columns(4)
        .spacing([12.0, SETTING_GAP])
        .show(ui, |ui| {
            match &mut settings.kind {
                RowKind::Note { note, .. } if !drums.is_empty() => {
                    ui.label("Drum");
                    egui::ComboBox::from_id_salt("pattern_row_drum")
                        .width(110.0)
                        .selected_text(row_name(editor.host, *note))
                        .show_ui(ui, |ui| {
                            for drum in &drums {
                                ui.selectable_value(note, drum.note, &drum.name);
                            }
                        });
                }
                RowKind::Note { note, .. } => {
                    ui.label("Note");
                    ui.add(
                        egui::DragValue::new(note)
                            .range(0..=127)
                            .speed(0.2)
                            .custom_formatter(|note, _| note_name(note as u8))
                            .custom_parser(|text| NoteNaming::Keyboard.parse(text).map(f64::from)),
                    );
                }
                RowKind::Param(param) => {
                    ui.label("Amount");
                    let mut amount = param.amount.percent();
                    let value = egui::DragValue::new(&mut amount)
                        .range(-100.0..=100.0)
                        .speed(0.5)
                        .max_decimals(1)
                        .suffix(" %");
                    if ui
                        .add(value)
                        .on_hover_text("How far the steps move it. Below 0 turns them over")
                        .changed()
                    {
                        param.amount = Percent::from_percent(amount);
                    }
                }
                RowKind::Gate => {
                    ui.label("");
                    ui.label("");
                }
            }
            ui.label("Rate");
            egui::ComboBox::from_id_salt("pattern_row_rate")
                .width(130.0)
                .selected_text(settings.rate.name())
                .show_ui(ui, |ui| {
                    for rate in Rate::all() {
                        ui.selectable_value(&mut settings.rate, rate, rate.name());
                    }
                });
            ui.end_row();

            ui.label("Steps");
            ui.add(
                egui::DragValue::new(&mut settings.step_count)
                    .range(1..=MAX_STEPS)
                    .speed(0.1),
            );
            ui.label("Direction");
            egui::ComboBox::from_id_salt("pattern_row_direction")
                .width(130.0)
                .selected_text(settings.direction.name())
                .show_ui(ui, |ui| {
                    for direction in Direction::ALL {
                        let name = direction.name();
                        ui.selectable_value(&mut settings.direction, direction, name);
                    }
                });
            ui.end_row();

            ui.label("Swing");
            let mut swing = settings.swing.percent();
            let slider = egui::DragValue::new(&mut swing)
                .range(Swing::NONE.percent()..=Swing::MAX.percent())
                .speed(0.1)
                .max_decimals(1)
                .suffix(" %");
            if ui.add(slider).changed() {
                settings.swing = Swing::from_percent(swing);
            }
            match &mut settings.kind {
                // Neither changes a drum.
                RowKind::Note { .. } if !drums.is_empty() => {}
                RowKind::Note { fixed, .. } => {
                    ui.label("");
                    ui.checkbox(fixed, "Fixed notes")
                        .on_hover_text("Keys and the scale do not change them, as for drums");
                }
                RowKind::Param(param) => {
                    ui.label("Glide time");
                    glide_time(ui, editor.host, param);
                }
                RowKind::Gate => {}
            }
            ui.end_row();
        });
    if remove {
        editor.apply(PatternEdit::RemoveRow { row: row as u8 });
    } else if settings != before {
        editor.change_row(row, |row| *row = settings);
    }
}

/// Chooses what parameter row `row` moves.
fn target_combo(
    ui: &mut egui::Ui,
    host: &impl SequencerHost,
    pattern: &Pattern,
    row: usize,
    target: &mut ParamTarget,
) {
    egui::ComboBox::from_id_salt("pattern_row_target")
        .width(150.0)
        .height(360.0)
        .selected_text(target_name(host, *target))
        .show_ui(ui, |ui| {
            let destinations = std::iter::once(ParamTarget::Off)
                .chain(host.destinations().map(ParamTarget::Destination));
            let glide_times = pattern
                .rows
                .iter()
                .enumerate()
                .filter_map(|(other, settings)| {
                    let takes_one = settings.settings.param().is_some() && other != row;
                    takes_one.then_some(ParamTarget::GlideTime { row: other as u8 })
                });
            for option in destinations.chain(glide_times) {
                ui.selectable_value(target, option, target_name(host, option));
            }
        });
}

fn glide_time(ui: &mut egui::Ui, host: &impl SequencerHost, param: &mut ParamSettings) {
    ui.horizontal(|ui| {
        ui.spacing_mut().slider_width = 80.0;
        let mut time = param.glide.percent();
        let slider = exact_slider(&mut time, 0.0..=100.0).show_value(false);
        if ui
            .add(slider)
            .on_hover_text("How long the steps take that glide to their value")
            .changed()
        {
            param.glide = Percent::from_percent(time);
        }
        ui.label(glide_text(host, param.glide));
    });
}

pub(super) fn step_panel(
    ui: &mut egui::Ui,
    editor: &mut PatternEditor<'_, impl SequencerHost>,
    cursor: Cursor,
) {
    // Removed a moment ago by the panel of the row.
    let Some(row) = editor.pattern().rows.get(cursor.row) else {
        return;
    };
    let settings = row.settings;
    match &row.steps {
        RowSteps::Notes(steps) => {
            let drums = !editor.host.drums().is_empty();
            let step = note_step_panel(ui, &settings, cursor.step, steps[cursor.step], drums);
            editor.change_step(cursor, |value| *value = step, |_| {});
        }
        RowSteps::Params(steps) => {
            let before = steps[cursor.step];
            let full = full_semitones(editor.host, &settings);
            let mut step = param_step_panel(ui, full, cursor.step, before);
            // Another value turns the step on, but not the switch itself.
            step.on |= step != before && step.on == before.on;
            editor.change_step(cursor, |_| {}, |value| *value = step);
        }
    }
}

/// Returns the step as the panel leaves it.
fn param_step_panel(
    ui: &mut egui::Ui,
    full: Option<f32>,
    index: usize,
    mut step: ParamStep,
) -> ParamStep {
    ui.horizontal(|ui| {
        on_switch(ui, index, &mut step.on);
        let glide = ui
            .add(switch(step.glide, "Glide to it"))
            .on_hover_text("Move to the value over the row's glide time instead of at once");
        if glide.clicked() {
            step.glide = !step.glide;
        }
    });
    header_gap(ui);
    // What the name and the value leave.
    let slider_width = (ui.available_width() - 180.0).clamp(80.0, 220.0);
    egui::Grid::new("pattern_value_settings")
        .num_columns(2)
        .spacing([12.0, SETTING_GAP])
        .show(ui, |ui| {
            ui.spacing_mut().slider_width = slider_width;
            ui.label("Value");
            // A pitch in semitones, and anything else in percent.
            let scale = full.map_or(100.0, f32::abs);
            let mut value = step.value.share() * full.unwrap_or(100.0);
            let slider = match full {
                Some(_) => exact_slider(&mut value, -scale..=scale)
                    .step_by(f64::from(PITCH_INCREMENT))
                    .max_decimals(1)
                    .suffix(" semitones"),
                None => exact_slider(&mut value, -scale..=scale)
                    .step_by(1.0)
                    .suffix(" %"),
            };
            if ui.add(slider).changed() {
                step.value = Percent::from_percent(value * 100.0 / full.unwrap_or(100.0));
            }
            ui.end_row();
            ui.label("Chance");
            ui.add(egui::Slider::new(&mut step.chance, 0..=100).suffix(" %"));
            ui.end_row();
        });
    step
}

/// The number of the step, and a button that turns it on and off.
fn on_switch(ui: &mut egui::Ui, index: usize, on: &mut bool) {
    ui.strong(format!("Step {}", index + 1));
    let label = if *on { "On" } else { "Off" };
    if ui.add(switch(*on, label)).clicked() {
        *on = !*on;
    }
}

/// Returns the step as the panel leaves it.
fn note_step_panel(
    ui: &mut egui::Ui,
    settings: &RowSettings,
    index: usize,
    mut step: NoteStep,
    drums: bool,
) -> NoteStep {
    ui.horizontal(|ui| {
        on_switch(ui, index, &mut step.on);
        let slide = ui
            .add(switch(step.slide, "Slide into it"))
            .on_hover_text(if drums {
                "A drum that still rings moves to this pitch without a blow, if it can"
            } else {
                "The note before moves to this pitch, if it lasts until here"
            });
        if slide.clicked() {
            step.slide = !step.slide;
        }
    });
    header_gap(ui);
    // What the names and the values leave to each of the two columns.
    let slider_width = ((ui.available_width() - 270.0) / 2.0).clamp(60.0, 160.0);
    egui::Grid::new("pattern_step_settings")
        .num_columns(4)
        .spacing([12.0, SETTING_GAP])
        .show(ui, |ui| {
            ui.spacing_mut().slider_width = slider_width;
            ui.label("Velocity");
            ui.add(egui::Slider::new(&mut step.velocity, 1..=127));
            ui.label("Offset");
            let mut offset = step.offset.percent();
            let range = StepOffset::MIN.percent()..=StepOffset::MAX.percent();
            let slider = exact_slider(&mut offset, range).step_by(1.0).suffix(" %");
            if ui
                .add(slider)
                .on_hover_text("Earlier or later than its place, up to half a step")
                .changed()
            {
                step.offset = StepOffset::from_percent(offset);
            }
            ui.end_row();

            ui.label("Pitch");
            ui.horizontal(|ui| {
                ui.add(egui::Slider::new(&mut step.pitch, -64..=64));
                if !drums {
                    ui.label(played_note(settings, &step));
                }
            });
            ui.label("Repeat");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut step.repeats)
                        .range(1..=MAX_REPEATS)
                        .speed(0.05)
                        .prefix("x"),
                )
                .on_hover_text("Times the note plays in the step");
                ui.add_enabled(
                    step.repeats > 1,
                    egui::DragValue::new(&mut step.ramp)
                        .range(-100..=100)
                        .prefix("ramp ")
                        .suffix(" %"),
                )
                .on_hover_text("Below 0 the repeats fade out, above 0 they fade in");
            });
            ui.end_row();

            if drums {
                // Its length is the drum's own.
                ui.label("");
                ui.label("");
            } else {
                ui.label("Length");
                length_slider(ui, settings, &mut step);
            }
            ui.label("Chance");
            ui.add(egui::Slider::new(&mut step.chance, 0..=100).suffix(" %"));
            ui.end_row();
        });
    step
}

fn length_slider(ui: &mut egui::Ui, settings: &RowSettings, step: &mut NoteStep) {
    let mut length = step.length.steps();
    let longest = f32::from(settings.step_count).max(length);
    let slider = exact_slider(&mut length, StepLength::MIN.steps()..=longest)
        .logarithmic(true)
        .max_decimals(2)
        .suffix(" steps");
    if ui.add(slider).changed() {
        step.length = StepLength::from_steps(length);
    }
}

/// A slider that rounds and limits only what the user enters, so that showing a
/// value does not change it.
fn exact_slider(value: &mut f32, range: RangeInclusive<f32>) -> egui::Slider<'_> {
    egui::Slider::new(value, range).clamping(egui::SliderClamping::Edits)
}

/// Leaves as much below the first line of a panel as below the others.
fn header_gap(ui: &mut egui::Ui) {
    ui.add_space(SETTING_GAP - ui.spacing().item_spacing.y);
}
