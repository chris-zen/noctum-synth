//! The pattern editor: the patterns of the layer, one line of steps per row of
//! the selected one, and the settings of the row and the step at the cursor.
//!
//! The mouse and the keyboard share the cursor, and every edit is a
//! [`BankEdit`] that changes the patch here and the patterns that play.

use std::ops::{Range, RangeInclusive};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, Sense, Stroke, StrokeKind,
    pos2, vec2,
};

use synth_core::sequencer::{
    BankEdit, Direction, KeySettings, MAX_PATTERNS, MAX_ROWS, MAX_STEPS, NoteStep, ParamSettings,
    ParamStep, ParamTarget, Pattern, PatternBank, PatternEdit, PatternLoop, PatternPosition,
    PatternRecorder, PatternRow, Percent, Rate, RecordCursor, RecordMode, RowKind, RowSettings,
    RowSteps, RunMode, Scale, ScaleKind, ScaleSettings, StepLength, StepOffset, Swing, Transpose,
    pattern::MAX_REPEATS,
};
use synth_desktop_core::note_name::NoteNaming;
use synth_prophet::rev2::{
    LayerId, ModDestination, Program, RecordedKey, SequencerType,
    sequencer::convert::kind_of,
    units::{SEQUENCED_PITCH_SEMITONES, pattern_glide_seconds},
};

use crate::{
    engine::{SequencerPlaybackStatus, SynthEngineControl},
    ui::params::layer_index,
};

const PATTERN_WIDTH: f32 = 36.0;
const HEADER_WIDTH: f32 = 200.0;
const MUTE_WIDTH: f32 = 28.0;
const RULER_HEIGHT: f32 = 20.0;
const NOTE_ROW_HEIGHT: f32 = 36.0;
const PARAM_ROW_HEIGHT: f32 = 64.0;
const ROW_GAP: f32 = 4.0;
const CELL_GAP: f32 = 2.0;
const SCROLL_BAR_HEIGHT: f32 = 14.0;
const PANEL_HEIGHT: f32 = 112.0;
/// The row buttons and the panels below the grid, and the line of keys.
const BELOW_GRID: f32 = PANEL_HEIGHT + 90.0;
/// Height of the rows that the grid shows even in a low window.
const MIN_ROWS_HEIGHT: f32 = 120.0;
/// Width of a sixteenth note.
const ZOOM: RangeInclusive<f32> = 12.0..=100.0;
/// Steps narrower than this carry no text.
const TEXT_WIDTH: f32 = 30.0;
/// Size of the arrowhead on a step that slides.
const SLIDE_MARK: egui::Vec2 = vec2(6.0, 8.0);
/// How long the view stays with a cursor that moved before it follows playback
/// again.
const CURSOR_HOLD_SECONDS: f64 = 3.0;
const ROOT_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];
/// Note of the first row.
const FIRST_NOTE: u8 = 48;
/// What Shift with an arrow key changes.
const VELOCITY_INCREMENT: i16 = 5;
const LENGTH_INCREMENT: f32 = 0.25;
const OFFSET_INCREMENT: f32 = 5.0;
const CHANCE_INCREMENT: i16 = 5;
const VALUE_INCREMENT: f32 = 5.0;
/// The same for a pitch, in semitones.
const PITCH_INCREMENT: f32 = 0.5;
/// Glide time of a new parameter row, in percent. Its steps only glide when
/// they are told to.
const FIRST_GLIDE: f32 = 40.0;

const NOTE_COLOR: Color32 = Color32::from_rgb(0x5f, 0xb0, 0xe6);
const NOTE_SHADE: Color32 = Color32::from_rgb(0x2c, 0x56, 0x73);
const PARAM_COLOR: Color32 = Color32::from_rgb(0xbb, 0xa2, 0xee);
const PARAM_SHADE: Color32 = Color32::from_rgb(0x4a, 0x3d, 0x6b);
const PARAM_ZERO: Color32 = Color32::from_gray(0x58);
const NOTE_PLAYING: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf4);
const NOTE_TEXT: Color32 = Color32::from_rgb(0x10, 0x14, 0x18);
const CELL_ON_BEAT: Color32 = Color32::from_gray(0x33);
const CELL_OFF_BEAT: Color32 = Color32::from_gray(0x29);
const CELL_PLAYING: Color32 = Color32::from_gray(0x68);
const HEADER_FILL: Color32 = Color32::from_gray(0x2b);
const SELECTED_FILL: Color32 = Color32::from_rgb(0x00, 0x5c, 0x80);
const RECORDING: Color32 = Color32::from_rgb(0xa0, 0x20, 0x20);
const TEXT: Color32 = Color32::from_gray(0xe4);
/// The name of a row whose note is not in the scale.
const OUTSIDE_SCALE: Color32 = Color32::from_rgb(0xe8, 0xa0, 0x60);
const FAINT_TEXT: Color32 = Color32::from_gray(0xb0);

pub struct PatternView {
    /// One per layer. It may lie outside the pattern, see [`Cursor::within`].
    cursor: [Cursor; 2],
    /// The setting that the steps show and that Shift with up and down changes,
    /// of note rows and of parameter rows.
    shown: StepValue,
    shown_param: ParamValue,
    zoom: f32,
    /// Set the zoom so that the whole pattern fits.
    fit: bool,
    /// Scroll with the playback.
    follow: bool,
    /// The cursor moved since the grid was last drawn.
    cursor_moved: bool,
    /// Do not follow the playback before this time.
    hold_until: f64,
    copied: Option<CopiedStep>,
    recorders: [PatternRecorder; 2],
    /// Recorded notes take the place of the ones before.
    replace: bool,
    /// Recorded notes go exactly on the steps.
    on_grid: bool,
    /// The last recorded note found no row.
    lost_note: bool,
}

impl Default for PatternView {
    fn default() -> Self {
        Self {
            cursor: [Cursor::default(); 2],
            shown: StepValue::Pitch,
            shown_param: ParamValue::Value,
            zoom: 48.0,
            fit: false,
            follow: true,
            cursor_moved: false,
            hold_until: 0.0,
            copied: None,
            recorders: Default::default(),
            replace: false,
            on_grid: false,
            lost_note: false,
        }
    }
}

impl PatternView {
    /// Writes a key that the engine recorded into its pattern.
    pub fn record_key(
        &mut self,
        RecordedKey { layer, key }: RecordedKey,
        patch: &mut Program,
        engine: &SynthEngineControl,
    ) {
        self.record(patch, layer, engine, |recorder, bank, cursor, send| {
            recorder.handle_key(key, bank, cursor, send);
        });
    }

    /// Records with `write` at the cursor, which follows.
    fn record(
        &mut self,
        patch: &mut Program,
        layer: LayerId,
        engine: &SynthEngineControl,
        write: impl FnOnce(
            &mut PatternRecorder,
            &mut PatternBank,
            &mut RecordCursor,
            &mut dyn FnMut(BankEdit),
        ),
    ) {
        let bank = patch.patterns.layer_mut(layer);
        let index = layer_index(layer);
        let recorder = &mut self.recorders[index];
        recorder.replace = self.replace;
        recorder.on_grid = self.on_grid;
        let before = self.cursor[index];
        // Without rows the cursor counts the steps of the row to come.
        let before = before.within(bank.selected()).unwrap_or(before);
        let mut cursor = RecordCursor {
            row: before.row as u8,
            step: before.step as u8,
        };
        write(recorder, bank, &mut cursor, &mut |edit| {
            engine.edit_pattern(layer, edit);
        });
        self.lost_note = recorder.take_lost_note();
        let cursor = Cursor {
            row: cursor.row.into(),
            step: cursor.step.into(),
        };
        if cursor != before {
            self.move_cursor(layer, cursor);
        }
    }

    fn toggle_recording(
        &mut self,
        patch: &Program,
        layer: LayerId,
        engine: &SynthEngineControl,
        playback: SequencerPlaybackStatus,
    ) {
        if !playback.recording {
            let index = layer_index(layer);
            self.recorders[index].start();
            self.lost_note = false;
            if patch.patterns.layer(layer).selected().rows.is_empty() {
                self.cursor[index] = Cursor::default();
            }
        }
        engine.record_pattern(layer, !playback.recording);
    }

    pub fn record_button(
        &mut self,
        ui: &mut egui::Ui,
        patch: &Program,
        layer: LayerId,
        engine: &SynthEngineControl,
        playback: SequencerPlaybackStatus,
    ) {
        let mut button = switch(playback.recording, "Record");
        if playback.recording {
            button = button.fill(RECORDING);
        }
        let response = ui.add(button).on_hover_text(
            "Stopped, each key or chord fills the step at the cursor. While the pattern plays, \
             notes go where you play them. Keys neither run nor transpose the pattern (R)",
        );
        if response.clicked() {
            self.toggle_recording(patch, layer, engine, playback);
        }
    }

    /// Does what a key from [`take_keys`] stands for. Returns a text for the
    /// clipboard, if any.
    pub fn handle_key(
        &mut self,
        key: PatternKey,
        patch: &mut Program,
        layer: LayerId,
        engine: &SynthEngineControl,
        playback: SequencerPlaybackStatus,
    ) -> Option<String> {
        match key {
            PatternKey::Record => {
                self.toggle_recording(patch, layer, engine, playback);
                return None;
            }
            PatternKey::Rest | PatternKey::Tie => {
                if playback.recording && playback.pattern.is_none() {
                    self.record(patch, layer, engine, |recorder, bank, cursor, send| {
                        if key == PatternKey::Rest {
                            recorder.rest(bank, cursor, send);
                        } else {
                            recorder.tie(bank, cursor, send);
                        }
                    });
                }
                return None;
            }
            _ => {}
        }
        let bank = patch.patterns.layer_mut(layer);
        if let PatternKey::Pattern(delta) = key {
            let last = bank.patterns().len() - 1;
            let pattern = usize::from(bank.selected_index()).saturating_add_signed(delta.into());
            BankEditor {
                bank,
                layer,
                engine,
            }
            .select(pattern.min(last) as u8, false);
            return None;
        }
        let mut editor = PatternEditor::new(bank, layer, engine);
        let scale = editor.pattern.scale.scale;
        let cursor = self.cursor[layer_index(layer)].within(editor.pattern)?;
        let mut copied = None;
        match key {
            PatternKey::Row(delta) => {
                self.move_cursor(layer, cursor.other_row(editor.pattern, delta));
            }
            PatternKey::Step(delta) => {
                self.move_cursor(layer, cursor.other_step(editor.pattern, delta));
            }
            PatternKey::Toggle => {
                editor.change_step(cursor, |step| step.on = !step.on, |step| step.on = !step.on);
            }
            PatternKey::Clear => editor.change_step(
                cursor,
                |step| *step = NoteStep::default(),
                |step| *step = ParamStep::default(),
            ),
            PatternKey::Show(index) => {
                let index = usize::from(index);
                match editor.pattern.rows[cursor.row].settings.kind {
                    RowKind::Note { .. } | RowKind::Gate => {
                        self.shown = *StepValue::ALL.get(index).unwrap_or(&self.shown);
                    }
                    RowKind::Param(_) => {
                        self.shown_param = *ParamValue::ALL.get(index).unwrap_or(&self.shown_param);
                    }
                }
            }
            PatternKey::Change(delta) => {
                let (shown, shown_param) = (self.shown, self.shown_param);
                let settings = editor.pattern.rows[cursor.row].settings;
                editor.change_step(
                    cursor,
                    |step| match (shown, settings.kind, scale) {
                        (StepValue::Pitch, RowKind::Note { note, fixed: false }, Some(scale)) => {
                            let next = scale.next(step.note(note), delta > 0);
                            step.pitch = (i16::from(next) - i16::from(note)) as i8;
                        }
                        _ => shown.change(step, delta),
                    },
                    |step| shown_param.change(&settings, step, delta),
                );
            }
            PatternKey::Lengthen(delta) => {
                editor.change_step(cursor, |step| StepValue::Length.change(step, delta), |_| {});
            }
            PatternKey::Slide => editor.change_step(
                cursor,
                |step| step.slide = !step.slide,
                |step| step.glide = !step.glide,
            ),
            PatternKey::Mute => editor.change_row(cursor.row, |row| row.muted = !row.muted),
            PatternKey::Copy => {
                self.copied = Some(match &editor.pattern.rows[cursor.row].steps {
                    RowSteps::Notes(steps) => CopiedStep::Note(steps[cursor.step]),
                    RowSteps::Params(steps) => CopiedStep::Param(steps[cursor.step]),
                });
                // The clipboard must hold something, or the window system
                // reports no paste.
                copied = Some(format!("Noctum step {}", cursor.step + 1));
            }
            PatternKey::Paste => match self.copied {
                // A step fits only rows of its own kind.
                Some(CopiedStep::Note(copied)) => {
                    editor.change_step(cursor, |step| *step = copied, |_| {});
                }
                Some(CopiedStep::Param(copied)) => {
                    editor.change_step(cursor, |_| {}, |step| *step = copied);
                }
                None => {}
            },
            PatternKey::Pattern(_) | PatternKey::Record | PatternKey::Rest | PatternKey::Tie => {}
        }
        copied
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        patch: &mut Program,
        layer: LayerId,
        engine: &SynthEngineControl,
        playback: SequencerPlaybackStatus,
    ) {
        let position = playback.pattern;
        let bank = patch.patterns.layer_mut(layer);
        let mut patterns = BankEditor {
            bank,
            layer,
            engine,
        };
        pattern_bar(ui, &mut patterns, position);
        let mut editor = PatternEditor::new(bank, layer, engine);
        // Another pattern may play until the selected one takes over.
        let position = position.filter(|position| position.pattern == editor.index);
        key_bar(ui, &mut editor);
        self.view_bar(ui, &mut editor);
        self.record_bar(ui, patch, layer, engine, playback);
        let bank = patch.patterns.layer_mut(layer);
        let mut editor = PatternEditor::new(bank, layer, engine);
        ui.add_space(8.0);
        if editor.pattern.rows.is_empty() {
            ui.label("Empty pattern. Add a row or record to start.");
        } else {
            self.grid(ui, &mut editor, position);
        }
        ui.add_space(4.0);
        self.row_buttons(ui, &mut editor);
        ui.add_space(4.0);
        if let Some(cursor) = self.cursor[layer_index(layer)].within(editor.pattern) {
            ui.horizontal_top(|ui| {
                row_panel(ui, &mut editor, cursor.row);
                step_panel(ui, &mut editor, cursor);
            });
            // The panel of the row may have removed it.
            let row = editor.pattern.rows.get(cursor.row);
            ui.label(if row.is_some_and(|row| row.settings.param().is_some()) {
                "Arrows: move · Enter: step on or off · Backspace: clear step · 1-2: choose what \
                 the steps show · Shift + up/down: change it · 7: glide · M: mute row · \
                 Page up/down: other pattern · Space: play · R: record"
            } else {
                "Arrows: move · Enter: step on or off · Backspace: clear step · 1-6: choose what \
                 the steps show · Shift + up/down: change it · Shift + left/right: length · \
                 7: slide · M: mute row · Page up/down: other pattern · Space: play · R: record"
            });
        }
    }

    fn view_bar(&mut self, ui: &mut egui::Ui, editor: &mut PatternEditor<'_>) {
        ui.horizontal_wrapped(|ui| {
            let PatternLoop {
                mut length,
                mut restart_rows,
            } = editor.pattern.repeat;
            let loops = editor.pattern.keys.run != RunMode::KeyStep;
            let unused = "Not used while each key plays a step";
            ui.label("Loop");
            let length_changed = ui
                .add_enabled(
                    loops,
                    egui::DragValue::new(&mut length)
                        .range(1..=synth_core::sequencer::pattern::MAX_LOOP_LENGTH)
                        .speed(0.1)
                        .suffix(" /16"),
                )
                .on_hover_text("Length in sixteenth notes: 16 is a bar")
                .on_disabled_hover_text(unused)
                .changed();
            let restart_changed = ui
                .add_enabled(
                    loops,
                    egui::Checkbox::new(&mut restart_rows, "Restart rows"),
                )
                .on_hover_text("Every row goes back to its start when the loop ends")
                .on_disabled_hover_text(unused)
                .changed();
            if length_changed || restart_changed {
                editor.apply(PatternEdit::SetLoop(PatternLoop {
                    length,
                    restart_rows,
                }));
            }
            ui.separator();
            ui.label("Zoom");
            ui.add(egui::Slider::new(&mut self.zoom, ZOOM).show_value(false));
            if ui.button("Show all").clicked() {
                self.fit = true;
            }
            ui.checkbox(&mut self.follow, "Follow");
        });
    }

    /// How notes are recorded.
    fn record_bar(
        &mut self,
        ui: &mut egui::Ui,
        patch: &mut Program,
        layer: LayerId,
        engine: &SynthEngineControl,
        playback: SequencerPlaybackStatus,
    ) {
        ui.horizontal_wrapped(|ui| {
            let mut editor = PatternEditor::new(patch.patterns.layer_mut(layer), layer, engine);
            let mut mode = editor.pattern.record;
            ui.label("Record as");
            egui::ComboBox::from_id_salt("pattern_record_mode")
                .width(150.0)
                .selected_text(record_name(mode))
                .show_ui(ui, |ui| {
                    for option in [RecordMode::RowPerNote, RecordMode::Mono, RecordMode::Chord] {
                        ui.selectable_value(&mut mode, option, record_name(option))
                            .on_hover_text(record_help(option));
                    }
                })
                .response
                .on_hover_text(record_help(mode));
            if mode != editor.pattern.record {
                editor.apply(PatternEdit::SetRecordMode(mode));
            }
            ui.checkbox(&mut self.replace, "Replace").on_hover_text(
                "Stopped, a new note takes the place of what was in the step. While the pattern \
                 plays, the first new note clears the old ones. Off, notes are added",
            );
            ui.checkbox(&mut self.on_grid, "On the grid")
                .on_hover_text("Puts notes exactly on the steps, however they were played");
            let stopped = playback.recording && playback.pattern.is_none();
            let mut button = |label: &str, help: &str| {
                ui.add_enabled(stopped, egui::Button::new(label))
                    .on_hover_text(help)
                    .on_disabled_hover_text("For recording while the pattern is stopped")
                    .clicked()
            };
            let rest = button("Rest", "Leaves the step empty (-)");
            let tie = button("Tie", "Has the last notes sound for another step (=)");
            for (clicked, key) in [(rest, PatternKey::Rest), (tie, PatternKey::Tie)] {
                if clicked {
                    self.handle_key(key, patch, layer, engine, playback);
                }
            }
            if stopped {
                let cursor = self.cursor[layer_index(layer)];
                let pattern = patch.patterns.layer(layer).selected();
                let step = cursor.within(pattern).unwrap_or(cursor).step + 1;
                ui.label(format!("Next: step {step}"));
            }
            if self.lost_note {
                ui.colored_label(ui.visuals().warn_fg_color, "No row for the last note");
            }
        });
    }

    fn grid(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut PatternEditor<'_>,
        position: Option<PatternPosition>,
    ) {
        let rows_height = row_top(editor.pattern, editor.pattern.rows.len());
        let room = ui.available_height() - RULER_HEIGHT - SCROLL_BAR_HEIGHT - BELOW_GRID;
        let height = rows_height.min(room.max(MIN_ROWS_HEIGHT));
        let size = vec2(
            ui.available_width(),
            RULER_HEIGHT + height + SCROLL_BAR_HEIGHT,
        );
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let cells = Rect::from_min_max(area.min + vec2(HEADER_WIDTH, RULER_HEIGHT), area.max);
        let sixteenths = pattern_sixteenths(editor.pattern);
        if std::mem::take(&mut self.fit) {
            self.zoom = (cells.width() / sixteenths).clamp(*ZOOM.start(), *ZOOM.end());
        }

        let content = vec2(sixteenths * self.zoom, rows_height);
        let layer = editor.layer;
        let mut cells_ui = ui.new_child(egui::UiBuilder::new().max_rect(cells));
        let output = egui::ScrollArea::both()
            .id_salt(("pattern_grid", layer_index(layer)))
            .auto_shrink(false)
            .show_viewport(&mut cells_ui, |ui, viewport| {
                let (rect, response) = ui.allocate_exact_size(content, Sense::click());
                self.scroll(ui, editor.pattern, layer, rect, viewport, position);
                if let Some(pointer) = response.interact_pointer_pos()
                    && response.clicked()
                {
                    self.click(editor, pointer - rect.min);
                }
                self.paint_rows(ui, editor.pattern, layer, rect, viewport, position);
            });
        // Drawn after the cells, to stay level with them while they scroll.
        let offset = output.state.offset;
        self.ruler(ui, editor.pattern, area, offset.x, position);
        self.headers(ui, editor, area, height, offset.y);
    }

    /// Keeps the cursor in view when it moves, and otherwise the playback.
    fn scroll(
        &mut self,
        ui: &egui::Ui,
        pattern: &Pattern,
        layer: LayerId,
        content: Rect,
        viewport: Rect,
        position: Option<PatternPosition>,
    ) {
        let now = ui.input(|input| input.time);
        if std::mem::take(&mut self.cursor_moved) {
            self.hold_until = now + CURSOR_HOLD_SECONDS;
            if let Some(cursor) = self.cursor[layer_index(layer)].within(pattern) {
                let step = self.step_rect(pattern, content.min, cursor.row, cursor.step);
                ui.scroll_to_rect(step, None);
            }
        } else if let Some(position) = position
            && self.follow
            && now >= self.hold_until
            && pattern.keys.run != RunMode::KeyStep
        {
            let x = f32::from(position.sixteenth) * self.zoom;
            if x < viewport.left() || x + self.zoom > viewport.right() {
                let left = content.left() + x;
                // As high as the view, so that it scrolls only sideways.
                let target = Rect::from_x_y_ranges(
                    left..=left + viewport.width(),
                    content.top() + viewport.top()..=content.top() + viewport.bottom(),
                );
                ui.scroll_to_rect(target, None);
            }
        }
    }

    /// A click turns a step on. On a step that is on it moves the cursor there,
    /// and a second one turns the step off.
    fn click(&mut self, editor: &mut PatternEditor<'_>, at: egui::Vec2) {
        let at_y = egui::Rangef::point(at.y);
        let Some(row) = visible_rows(editor.pattern, at_y).next() else {
            return;
        };
        let settings = editor.pattern.rows[row].settings;
        let step = (at.x / (settings.rate.sixteenths() * self.zoom)) as usize;
        if step >= usize::from(settings.step_count) {
            return;
        }
        let cursor = Cursor { row, step };
        let was_here = self.cursor[layer_index(editor.layer)].within(editor.pattern);
        let on = is_on(&editor.pattern.rows[row], step);
        if !on || was_here == Some(cursor) {
            editor.change_step(cursor, |step| step.on = !on, |step| step.on = !on);
        }
        self.move_cursor(editor.layer, cursor);
    }

    fn move_cursor(&mut self, layer: LayerId, cursor: Cursor) {
        self.cursor[layer_index(layer)] = cursor;
        self.cursor_moved = true;
    }

    fn step_rect(&self, pattern: &Pattern, origin: egui::Pos2, row: usize, step: usize) -> Rect {
        let width = pattern.rows[row].settings.rate.sixteenths() * self.zoom;
        Rect::from_min_size(
            origin + vec2(step as f32 * width, row_top(pattern, row)),
            vec2(width - CELL_GAP, row_height(&pattern.rows[row])),
        )
    }

    fn paint_rows(
        &self,
        ui: &egui::Ui,
        pattern: &Pattern,
        layer: LayerId,
        content: Rect,
        viewport: Rect,
        position: Option<PatternPosition>,
    ) {
        let cursor = self.cursor[layer_index(layer)].within(pattern);
        for index in visible_rows(pattern, viewport.y_range()) {
            let row = &pattern.rows[index];
            let playing = position.and_then(|position| position.steps[index]);
            let selected = cursor
                .filter(|cursor| cursor.row == index)
                .map(|cursor| cursor.step);
            self.paint_row(ui, pattern, index, content, viewport, playing);
            if let Some(step) = selected {
                let rect = self.step_rect(pattern, content.min, index, step);
                let rect = match &row.steps {
                    RowSteps::Notes(steps) if steps[step].on => {
                        rect.with_max_x(rect.left() + self.note_width(row, steps, step))
                    }
                    _ => rect,
                };
                let stroke = Stroke::new(1.5_f32, Color32::WHITE);
                ui.painter()
                    .rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);
            }
        }
    }

    fn paint_row(
        &self,
        ui: &egui::Ui,
        pattern: &Pattern,
        index: usize,
        content: Rect,
        viewport: Rect,
        playing: Option<u8>,
    ) {
        let painter = ui.painter();
        let row = &pattern.rows[index];
        let rate = row.settings.rate.sixteenths();
        let width = rate * self.zoom;
        let step_count = usize::from(row.settings.step_count);
        let visible = visible(viewport.x_range(), width, step_count);
        let is_playing = |step: usize| playing.is_some_and(|playing| usize::from(playing) == step);
        let opacity = |step: usize| {
            // Steps that the loop never reaches.
            let unreached = pattern.repeat.restart_rows
                && step as f32 * rate >= f32::from(pattern.repeat.length);
            match (row.settings.muted, unreached) {
                (false, false) => 1.0,
                (true, false) => 0.4,
                (false, true) => 0.35,
                (true, true) => 0.2,
            }
        };
        for step in visible.clone() {
            let on_beat = ((step as f32 * rate) as usize / 4).is_multiple_of(2);
            let fill = if is_playing(step) {
                CELL_PLAYING
            } else if on_beat {
                CELL_ON_BEAT
            } else {
                CELL_OFF_BEAT
            };
            let rect = self.step_rect(pattern, content.min, index, step);
            painter.rect_filled(rect, 3.0, fill.gamma_multiply(opacity(step)));
        }
        match &row.steps {
            RowSteps::Notes(steps) => {
                let steps = &steps[..step_count];
                // A long note may start before the visible steps.
                for step in 0..visible.end {
                    let rect = self.step_rect(pattern, content.min, index, step);
                    let rect = rect.with_max_x(rect.left() + self.note_width(row, steps, step));
                    if steps[step].on && rect.right() >= content.left() + viewport.left() {
                        self.paint_note(painter, row, steps, step, rect, playing, opacity(step));
                    }
                }
            }
            RowSteps::Params(steps) => {
                let steps = &steps[..step_count];
                let mut held = held_at_start(&row.settings, steps);
                for (step, value) in steps[..visible.end].iter().enumerate() {
                    let before = held;
                    if value.on {
                        held = Some(value.value.share());
                    }
                    if step < visible.start {
                        continue;
                    }
                    let rect = self.step_rect(pattern, content.min, index, step);
                    let cell = ParamCell {
                        rect,
                        before,
                        is_playing: is_playing(step),
                        opacity: opacity(step),
                    };
                    self.paint_value(painter, &row.settings, value, cell);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_note(
        &self,
        painter: &egui::Painter,
        row: &PatternRow,
        steps: &[NoteStep],
        step: usize,
        rect: Rect,
        playing: Option<u8>,
        opacity: f32,
    ) {
        let value = &steps[step];
        painter.rect_filled(rect, 3.0, NOTE_SHADE.gamma_multiply(opacity));
        let sounding = playing.is_some_and(|playing| {
            let playing = usize::from(playing);
            let reached = step + note_steps(steps, step);
            (step..reached).contains(&playing)
                && !steps[step + 1..=playing.max(step)]
                    .iter()
                    .any(|later| later.on)
        });
        let color = if sounding { NOTE_PLAYING } else { NOTE_COLOR };
        let bright = rect.shrink(1.0);
        let height = bright.height() * (0.4 + 0.6 * f32::from(value.velocity) / 127.0);
        let bright = bright.with_min_y(bright.bottom() - height);
        painter.rect_filled(bright, 2.0, color.gamma_multiply(opacity));
        let ink = NOTE_TEXT.gamma_multiply(opacity);
        let mut corner = rect.left_bottom() + vec2(4.0, -2.0);
        if value.slide {
            painter.add(slide_mark(corner - vec2(1.0, 7.0), ink));
            corner.x += SLIDE_MARK.x + 2.0;
        }
        if row.settings.rate.sixteenths() * self.zoom >= TEXT_WIDTH {
            let text = self.shown.text(&row.settings, value);
            step_text(painter, rect, corner, Align2::LEFT_BOTTOM, text, ink);
        }
    }

    /// A bar from the middle up or down to the value, or a line where the value
    /// before stays.
    fn paint_value(
        &self,
        painter: &egui::Painter,
        settings: &RowSettings,
        step: &ParamStep,
        cell: ParamCell,
    ) {
        let ParamCell {
            rect,
            before,
            is_playing,
            opacity,
        } = cell;
        let inner = rect.shrink(2.0);
        let y_of = |value: f32| inner.center().y - value * inner.height() / 2.0;
        if step.on {
            painter.rect_filled(rect, 3.0, PARAM_SHADE.gamma_multiply(opacity));
        }
        let zero = Stroke::new(1.0_f32, PARAM_ZERO.gamma_multiply(opacity));
        painter.hline(rect.x_range(), y_of(0.0), zero);
        if !step.on {
            if let Some(value) = before {
                let stroke = Stroke::new(2.0_f32, PARAM_COLOR.gamma_multiply(0.6 * opacity));
                painter.hline(rect.x_range(), y_of(value), stroke);
            }
            return;
        }
        let color = if is_playing {
            NOTE_PLAYING
        } else {
            PARAM_COLOR
        };
        let value = step.value.share();
        let bar =
            Rect::from_x_y_ranges(inner.x_range(), y_of(value.max(0.0))..=y_of(value.min(0.0)));
        if step.glide {
            painter.rect_filled(bar, 0.0, color.gamma_multiply(0.35 * opacity));
            let line = [
                pos2(inner.left(), y_of(before.unwrap_or(0.0))),
                pos2(inner.right(), y_of(value)),
            ];
            let stroke = Stroke::new(3.0_f32, color.gamma_multiply(opacity));
            painter.line_segment(line, stroke);
        } else {
            painter.rect_filled(bar, 0.0, color.gamma_multiply(opacity));
            let stroke = Stroke::new(3.0_f32, color.gamma_multiply(opacity));
            painter.hline(inner.x_range(), y_of(value), stroke);
        }
        if rect.width() + CELL_GAP >= TEXT_WIDTH {
            // On the side of the middle that the bar leaves free.
            let (corner, align) = if value < 0.0 {
                (rect.left_top() + vec2(4.0, 2.0), Align2::LEFT_TOP)
            } else {
                (rect.left_bottom() + vec2(4.0, -2.0), Align2::LEFT_BOTTOM)
            };
            let text = self.shown_param.text(settings, step);
            step_text(
                painter,
                rect,
                corner,
                align,
                text,
                TEXT.gamma_multiply(opacity),
            );
        }
    }

    fn note_width(&self, row: &PatternRow, steps: &[NoteStep], step: usize) -> f32 {
        let steps = &steps[..usize::from(row.settings.step_count)];
        note_steps(steps, step) as f32 * row.settings.rate.sixteenths() * self.zoom - CELL_GAP
    }

    fn ruler(
        &self,
        ui: &egui::Ui,
        pattern: &Pattern,
        area: Rect,
        offset: f32,
        position: Option<PatternPosition>,
    ) {
        let rect = Rect::from_min_max(
            pos2(area.left() + HEADER_WIDTH, area.top()),
            pos2(area.right(), area.top() + RULER_HEIGHT),
        );
        let painter = ui.painter_at(rect);
        let x_of = |sixteenth: f32| rect.left() + sixteenth * self.zoom - offset;
        let end = x_of(f32::from(pattern.repeat.length));
        painter.rect_filled(
            Rect::from_x_y_ranges(x_of(0.0)..=end, rect.y_range()),
            CornerRadius::ZERO,
            CELL_ON_BEAT,
        );
        painter.vline(end - 1.0, rect.y_range(), Stroke::new(2.0_f32, TEXT));
        // A number on every beat, or on every bar when the beats are narrow.
        let every = if self.zoom * 4.0 >= TEXT_WIDTH * 2.0 {
            4
        } else {
            16
        };
        let first = (offset / self.zoom) as usize / every;
        let last = ((offset + rect.width()) / self.zoom) as usize / every;
        for mark in first..=last {
            let sixteenth = mark * every;
            if sixteenth as f32 >= pattern_sixteenths(pattern) {
                break;
            }
            let (bar, beat) = (sixteenth / 16 + 1, sixteenth % 16 / 4 + 1);
            painter.text(
                pos2(x_of(sixteenth as f32) + 5.0, rect.center().y),
                Align2::LEFT_CENTER,
                format!("{bar}.{beat}"),
                FontId::proportional(12.0),
                FAINT_TEXT,
            );
        }
        if let Some(position) = position
            && pattern.keys.run != RunMode::KeyStep
        {
            let x = x_of(f32::from(position.sixteenth));
            painter.vline(
                x + 1.5,
                rect.y_range(),
                Stroke::new(3.0_f32, Color32::WHITE),
            );
        }
    }

    /// The names of the rows, which stay in place when the steps scroll
    /// sideways.
    fn headers(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut PatternEditor<'_>,
        area: Rect,
        height: f32,
        offset: f32,
    ) {
        let column = Rect::from_min_size(
            area.min + vec2(0.0, RULER_HEIGHT),
            vec2(HEADER_WIDTH, height),
        );
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column));
        ui.shrink_clip_rect(column);
        let layer = editor.layer;
        let cursor = self.cursor[layer_index(layer)].within(editor.pattern);
        let rows = egui::Rangef::new(offset, offset + height);
        let visible: Vec<_> = visible_rows(editor.pattern, rows).collect();
        for index in visible {
            let row = &editor.pattern.rows[index];
            let settings = row.settings;
            let row_height = row_height(row);
            let top = column.top() + row_top(editor.pattern, index) - offset;
            let line = Rect::from_min_size(
                pos2(column.left(), top),
                vec2(HEADER_WIDTH - 8.0, row_height),
            );
            let mute = line.with_min_x(line.right() - MUTE_WIDTH);
            let header = line.with_max_x(mute.left() - 4.0);

            let id = ui.id().with(("pattern_row", layer_index(layer), index));
            let response = ui.interact(header, id, Sense::click());
            let selected = cursor.is_some_and(|cursor| cursor.row == index);
            let fill = if selected { SELECTED_FILL } else { HEADER_FILL };
            ui.painter().rect_filled(header, 4.0, fill);
            if response.hovered() {
                let stroke = Stroke::new(1.0_f32, FAINT_TEXT);
                ui.painter()
                    .rect_stroke(header, 4.0, stroke, StrokeKind::Inside);
            }
            let faint = if selected { TEXT } else { FAINT_TEXT };
            let label = |at, align, text: String, size, color| {
                let painter = ui
                    .painter()
                    .with_clip_rect(ui.clip_rect().intersect(header.shrink2(vec2(4.0, 0.0))));
                painter.text(at, align, text, FontId::proportional(size), color);
            };
            let steps = format!("{} x {}", settings.step_count, settings.rate.name());
            let number = header.left_top() + vec2(8.0, NOTE_ROW_HEIGHT / 2.0);
            let name = number + vec2(20.0, 0.0);
            label(
                number,
                Align2::LEFT_CENTER,
                format!("{}", index + 1),
                12.0,
                faint,
            );
            let second_line = header.bottom() - NOTE_ROW_HEIGHT / 2.0;
            match settings.kind {
                RowKind::Note { note, .. } => {
                    let scale = editor.pattern.scale.scale;
                    let in_scale = scale.is_none_or(|scale| scale.contains(note));
                    let color = if in_scale { TEXT } else { OUTSIDE_SCALE };
                    label(name, Align2::LEFT_CENTER, note_name(note), 13.0, color);
                }
                RowKind::Param(param) => {
                    let target = target_name(param.target);
                    label(name, Align2::LEFT_CENTER, target, 13.0, TEXT);
                    let amount = percent_text(param.amount.percent());
                    let at = pos2(name.x, second_line);
                    label(at, Align2::LEFT_CENTER, amount, 12.0, faint);
                }
                RowKind::Gate => {
                    label(name, Align2::LEFT_CENTER, "Gate".to_owned(), 13.0, TEXT);
                }
            }
            let right = pos2(header.right() - 8.0, second_line);
            label(right, Align2::RIGHT_CENTER, steps, 12.0, faint);
            if response.clicked() {
                let step = cursor.map_or(0, |cursor| cursor.step);
                self.move_cursor(layer, Cursor { row: index, step });
            }
            let (fill, color) = if settings.muted {
                (TEXT, NOTE_TEXT)
            } else {
                (HEADER_FILL, TEXT)
            };
            let button = egui::Button::new(egui::RichText::new("M").color(color)).fill(fill);
            if ui.put(mute, button).on_hover_text("Mute").clicked() {
                editor.change_row(index, |row| row.muted = !row.muted);
            }
        }
    }

    fn row_buttons(&mut self, ui: &mut egui::Ui, editor: &mut PatternEditor<'_>) {
        ui.horizontal_wrapped(|ui| {
            let full = editor.pattern.rows.is_full();
            let mut add_row = |label: &str| {
                ui.add_enabled(!full, egui::Button::new(label))
                    .on_disabled_hover_text(format!("A pattern has up to {MAX_ROWS} rows"))
                    .clicked()
            };
            let cursor = self.cursor[layer_index(editor.layer)].within(editor.pattern);
            let row = cursor.map_or(0, |cursor| cursor.row + 1);
            let above = &editor.pattern.rows[..row];
            let kind = if add_row("+ Note row") {
                let scale = editor.pattern.scale.scale;
                let next = |note: u8| match scale {
                    Some(scale) => scale.next(note, true),
                    None => (note + 1).min(127),
                };
                let kind = above.iter().rev().find_map(|row| match row.settings.kind {
                    RowKind::Note { note, fixed } => Some(RowKind::Note {
                        note: next(note),
                        fixed,
                    }),
                    RowKind::Param(_) | RowKind::Gate => None,
                });
                Some(kind.unwrap_or(RowKind::note(FIRST_NOTE)))
            } else if add_row("+ Parameter row") {
                Some(RowKind::Param(ParamSettings {
                    glide: Percent::from_percent(FIRST_GLIDE),
                    ..ParamSettings::default()
                }))
            } else if ui
                .add_enabled(
                    !full && editor.pattern.gate_row().is_none(),
                    egui::Button::new("+ Gate row"),
                )
                .on_hover_text("Held keys sound together while a step of this row is on")
                .on_disabled_hover_text("A pattern has one gate row")
                .clicked()
            {
                Some(RowKind::Gate)
            } else {
                None
            };
            if let Some(kind) = kind {
                let like = above.last().map(|row| row.settings).unwrap_or_default();
                editor.apply(PatternEdit::InsertRow {
                    row: row as u8,
                    settings: RowSettings {
                        kind,
                        muted: false,
                        ..like
                    },
                });
                self.move_cursor(editor.layer, Cursor { row, step: 0 });
            }
            if editor.pattern.rows.is_empty() {
                return;
            }
            ui.add_space(16.0);
            ui.label("Show");
            let cursor = self.cursor[layer_index(editor.layer)].within(editor.pattern);
            let on_param_row = cursor
                .is_some_and(|cursor| editor.pattern.rows[cursor.row].settings.param().is_some());
            if on_param_row {
                for value in ParamValue::ALL {
                    ui.selectable_value(&mut self.shown_param, value, value.name());
                }
            } else {
                for value in StepValue::ALL {
                    ui.selectable_value(&mut self.shown, value, value.name());
                }
            }
        });
    }
}

/// Chooses the pattern to edit and play.
fn pattern_bar(
    ui: &mut egui::Ui,
    patterns: &mut BankEditor<'_>,
    position: Option<PatternPosition>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Pattern");
        let selected = patterns.bank.selected_index();
        let playing = position.map(|position| position.pattern);
        for pattern in 0..patterns.bank.patterns().len() as u8 {
            let mut name = pattern_name(patterns.bank, pattern);
            if playing == Some(pattern) {
                name.push_str(" ▶");
            }
            let waits = pattern == selected && playing.is_some_and(|playing| playing != selected);
            if waits {
                name.push_str(" …");
            }
            let button = switch(pattern == selected, &name).min_size(vec2(PATTERN_WIDTH, 0.0));
            let response = ui.add(button).on_hover_text(if waits {
                "Waits for the end of the loop, or for a key if each plays a step. Click again \
                 to play it now"
            } else {
                "Plays when the loop of the current pattern ends"
            });
            if response.clicked() {
                patterns.select(pattern, waits);
            }
        }
        ui.separator();
        let full = patterns.bank.is_full();
        let mut add = |label: &str| {
            ui.add_enabled(!full, egui::Button::new(label))
                .on_disabled_hover_text(format!("A layer has up to {MAX_PATTERNS} patterns"))
                .clicked()
        };
        let next = selected + 1;
        if add("+ Pattern") {
            patterns.apply(BankEdit::Insert { pattern: next });
            patterns.select(next, false);
        }
        if add("Duplicate") {
            patterns.apply(BankEdit::Duplicate { pattern: selected });
            patterns.select(next, false);
        }
        let several = patterns.bank.patterns().len() > 1;
        if ui
            .add_enabled(several, egui::Button::new("Remove pattern"))
            .clicked()
        {
            let pattern = patterns.bank.selected_index();
            patterns.apply(BankEdit::Remove { pattern });
        }
    });
}

/// The number of a pattern and which of the Rev2's two sequencers it is like.
fn pattern_name(bank: &PatternBank, pattern: u8) -> String {
    let number = pattern + 1;
    match bank.patterns().get(usize::from(pattern)).and_then(kind_of) {
        Some(SequencerType::Gated) => format!("{number} Gated"),
        Some(SequencerType::Polyphonic) => format!("{number} Polyphonic"),
        None => number.to_string(),
    }
}

/// What played keys do to the pattern, and its scale.
fn key_bar(ui: &mut egui::Ui, editor: &mut PatternEditor<'_>) {
    ui.horizontal_wrapped(|ui| {
        let KeySettings {
            mut run,
            mut transpose,
        } = editor.pattern.keys;
        ui.label("Plays");
        egui::ComboBox::from_id_salt("pattern_run_mode")
            .width(150.0)
            .selected_text(run_name(run))
            .show_ui(ui, |ui| {
                let key_start = match run {
                    RunMode::KeyStart { .. } => run,
                    _ => RunMode::KeyStart { rewind: true },
                };
                for mode in [RunMode::Free, key_start, RunMode::KeyStep] {
                    ui.selectable_value(&mut run, mode, run_name(mode));
                }
            });
        if let RunMode::KeyStart { rewind } = &mut run {
            ui.checkbox(rewind, "New keys restart it")
                .on_hover_text("Off, a new key goes on with the next step");
        }
        ui.label("Keys");
        egui::ComboBox::from_id_salt("pattern_transpose")
            .width(170.0)
            .selected_text(transpose_name(transpose))
            .show_ui(ui, |ui| {
                for option in [Transpose::Off, Transpose::Semitones, Transpose::InScale] {
                    ui.selectable_value(&mut transpose, option, transpose_name(option));
                }
            })
            .response
            .on_hover_text("Middle C is no change. Keys that transpose do not sound");
        let keys = KeySettings { run, transpose };
        if keys != editor.pattern.keys {
            editor.apply(PatternEdit::SetKeys(keys));
        }

        ui.separator();
        ui.label("Scale");
        let ScaleSettings { mut scale, mut fit } = editor.pattern.scale;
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
            });
        scale = kind.map(|kind| Scale { root, kind });
        ui.add_enabled(
            scale.is_some(),
            egui::Checkbox::new(&mut fit, "Fit to scale"),
        )
        .on_hover_text("Plays the nearest note of the scale. The steps stay as they are");
        let settings = ScaleSettings { scale, fit };
        if settings != editor.pattern.scale {
            editor.apply(PatternEdit::SetScale(settings));
        }
    });
}

const fn record_name(mode: RecordMode) -> &'static str {
    match mode {
        RecordMode::RowPerNote => "Drums or piano",
        RecordMode::Mono => "Mono line",
        RecordMode::Chord => "Chords",
    }
}

const fn record_help(mode: RecordMode) -> &'static str {
    match mode {
        RecordMode::RowPerNote => "Each pitch has a row of its own. A new pitch gets a new row",
        RecordMode::Mono => "The selected row plays all notes. The last key counts",
        RecordMode::Chord => "The rows are voices. The notes of a chord fill them from the first",
    }
}

const fn run_name(run: RunMode) -> &'static str {
    match run {
        RunMode::Free => "With the transport",
        RunMode::KeyStart { .. } => "While keys are held",
        RunMode::KeyStep => "One step per key",
    }
}

const fn transpose_name(transpose: Transpose) -> &'static str {
    match transpose {
        Transpose::Off => "Play normally",
        Transpose::Semitones => "Transpose it",
        Transpose::InScale => "Transpose in the scale",
    }
}

fn row_panel(ui: &mut egui::Ui, editor: &mut PatternEditor<'_>, row: usize) {
    panel(ui, 440.0, |ui| {
        let before = editor.pattern.rows[row].settings;
        let mut settings = before;
        let mut remove = false;
        ui.horizontal(|ui| {
            match &mut settings.kind {
                RowKind::Note { note, .. } => {
                    ui.strong(format!("Row {}: {}", row + 1, note_name(*note)));
                }
                RowKind::Param(param) => {
                    ui.strong(format!("Row {} moves", row + 1));
                    target_combo(ui, editor.pattern, row, &mut param.target);
                }
                RowKind::Gate => {
                    ui.strong(format!("Row {}: gate for the held keys", row + 1));
                }
            }
            remove = ui.button("Remove row").clicked();
        });
        egui::Grid::new("pattern_row_settings")
            .num_columns(4)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                match &mut settings.kind {
                    RowKind::Note { note, .. } => {
                        ui.label("Note");
                        ui.add(
                            egui::DragValue::new(note)
                                .range(0..=127)
                                .speed(0.2)
                                .custom_formatter(|note, _| note_name(note as u8))
                                .custom_parser(|text| {
                                    NoteNaming::Keyboard.parse(text).map(f64::from)
                                }),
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
                    RowKind::Note { fixed, .. } => {
                        ui.label("");
                        ui.checkbox(fixed, "Fixed notes")
                            .on_hover_text("Keys and the scale do not change them, as for drums");
                    }
                    RowKind::Param(param) => {
                        ui.label("Glide time");
                        glide_time(ui, param);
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
    });
}

/// Chooses what parameter row `row` moves.
fn target_combo(ui: &mut egui::Ui, pattern: &Pattern, row: usize, target: &mut ParamTarget) {
    egui::ComboBox::from_id_salt("pattern_row_target")
        .width(150.0)
        .height(360.0)
        .selected_text(target_name(*target))
        .show_ui(ui, |ui| {
            let destinations = ModDestination::ALL.map(|destination| match destination {
                ModDestination::Off => ParamTarget::Off,
                destination => ParamTarget::Destination(destination.into()),
            });
            let glide_times = pattern
                .rows
                .iter()
                .enumerate()
                .filter_map(|(other, settings)| {
                    let takes_one = settings.settings.param().is_some() && other != row;
                    takes_one.then_some(ParamTarget::GlideTime { row: other as u8 })
                });
            for option in destinations.into_iter().chain(glide_times) {
                ui.selectable_value(target, option, target_name(option));
            }
        });
}

fn glide_time(ui: &mut egui::Ui, param: &mut ParamSettings) {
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
        ui.label(glide_text(param.glide));
    });
}

fn step_panel(ui: &mut egui::Ui, editor: &mut PatternEditor<'_>, cursor: Cursor) {
    // Removed a moment ago by the panel of the row.
    let Some(row) = editor.pattern.rows.get(cursor.row) else {
        return;
    };
    let settings = row.settings;
    match &row.steps {
        RowSteps::Notes(steps) => {
            let step = note_step_panel(ui, &settings, cursor.step, steps[cursor.step]);
            editor.change_step(cursor, |value| *value = step, |_| {});
        }
        RowSteps::Params(steps) => {
            let step = param_step_panel(ui, &settings, cursor.step, steps[cursor.step]);
            editor.change_step(cursor, |_| {}, |value| *value = step);
        }
    }
}

/// Returns the step as the panel leaves it.
fn param_step_panel(
    ui: &mut egui::Ui,
    settings: &RowSettings,
    index: usize,
    mut step: ParamStep,
) -> ParamStep {
    panel(ui, 0.0, |ui| {
        ui.horizontal(|ui| {
            on_switch(ui, index, &mut step.on);
            let glide = ui
                .add(switch(step.glide, "Glide to it"))
                .on_hover_text("Move to the value over the row's glide time instead of at once");
            if glide.clicked() {
                step.glide = !step.glide;
            }
        });
        egui::Grid::new("pattern_value_settings")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.spacing_mut().slider_width = 220.0;
                ui.label("Value");
                // A pitch in semitones, and anything else in percent.
                let full = full_semitones(settings);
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
) -> NoteStep {
    panel(ui, 0.0, |ui| {
        ui.horizontal(|ui| {
            on_switch(ui, index, &mut step.on);
            let slide = ui
                .add(switch(step.slide, "Slide into it"))
                .on_hover_text("The note before moves to this pitch, if it lasts until here");
            if slide.clicked() {
                step.slide = !step.slide;
            }
        });
        egui::Grid::new("pattern_step_settings")
            .num_columns(4)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.spacing_mut().slider_width = 130.0;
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
                    ui.label(played_note(settings, &step));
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

                ui.label("Length");
                let mut length = step.length.steps();
                let longest = f32::from(settings.step_count).max(length);
                let slider = exact_slider(&mut length, StepLength::MIN.steps()..=longest)
                    .logarithmic(true)
                    .max_decimals(2)
                    .suffix(" steps");
                if ui.add(slider).changed() {
                    step.length = StepLength::from_steps(length);
                }
                ui.label("Chance");
                ui.add(egui::Slider::new(&mut step.chance, 0..=100).suffix(" %"));
                ui.end_row();
            });
    });
    step
}

/// A slider that rounds and limits only what the user enters, so that showing a
/// value does not change it.
fn exact_slider(value: &mut f32, range: RangeInclusive<f32>) -> egui::Slider<'_> {
    egui::Slider::new(value, range).clamping(egui::SliderClamping::Edits)
}

/// A button that is lit while `on`.
fn switch(on: bool, label: &str) -> egui::Button<'_> {
    egui::Button::selectable(on, label).frame_when_inactive(true)
}

fn panel(ui: &mut egui::Ui, width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let width = if width > 0.0 {
                width
            } else {
                ui.available_width()
            };
            ui.set_min_size(vec2(width, PANEL_HEIGHT));
            ui.vertical(add_contents);
        });
}

/// The patterns of a layer, with what an edit of them needs.
struct BankEditor<'a> {
    bank: &'a mut PatternBank,
    layer: LayerId,
    engine: &'a SynthEngineControl,
}

impl BankEditor<'_> {
    fn apply(&mut self, edit: BankEdit) {
        if self.bank.apply(edit) {
            self.engine.edit_pattern(self.layer, edit);
        }
    }

    fn select(&mut self, pattern: u8, now: bool) {
        if now || pattern != self.bank.selected_index() {
            self.apply(BankEdit::Select { pattern, now });
        }
    }
}

/// The selected pattern of a layer, with what an edit of it needs.
struct PatternEditor<'a> {
    pattern: &'a mut Pattern,
    /// Its place in the layer.
    index: u8,
    layer: LayerId,
    engine: &'a SynthEngineControl,
}

impl<'a> PatternEditor<'a> {
    fn new(bank: &'a mut PatternBank, layer: LayerId, engine: &'a SynthEngineControl) -> Self {
        Self {
            index: bank.selected_index(),
            pattern: bank.selected_mut(),
            layer,
            engine,
        }
    }

    fn apply(&mut self, edit: PatternEdit) {
        if self.pattern.apply(edit) {
            let pattern = self.index;
            self.engine
                .edit_pattern(self.layer, BankEdit::Pattern { pattern, edit });
        }
    }

    /// Changes the step at `cursor` with the function for its kind.
    fn change_step(
        &mut self,
        cursor: Cursor,
        change_note: impl FnOnce(&mut NoteStep),
        change_param: impl FnOnce(&mut ParamStep),
    ) {
        let (row, step) = (cursor.row as u8, cursor.step as u8);
        match &self.pattern.rows[cursor.row].steps {
            RowSteps::Notes(steps) => {
                let before = steps[cursor.step];
                let mut value = before;
                change_note(&mut value);
                if value != before {
                    self.apply(PatternEdit::SetNoteStep { row, step, value });
                }
            }
            RowSteps::Params(steps) => {
                let before = steps[cursor.step];
                let mut value = before;
                change_param(&mut value);
                if value != before {
                    self.apply(PatternEdit::SetParamStep { row, step, value });
                }
            }
        }
    }

    fn change_row(&mut self, row: usize, change: impl FnOnce(&mut RowSettings)) {
        let mut settings = self.pattern.rows[row].settings;
        change(&mut settings);
        self.apply(PatternEdit::SetRow {
            row: row as u8,
            settings,
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Cursor {
    row: usize,
    step: usize,
}

impl Cursor {
    /// The nearest place that `pattern` has, or `None` without rows.
    fn within(self, pattern: &Pattern) -> Option<Self> {
        let row = self.row.min(pattern.rows.len().checked_sub(1)?);
        let last = usize::from(pattern.rows[row].settings.step_count) - 1;
        Some(Self {
            row,
            step: self.step.min(last),
        })
    }

    /// The step of another row that plays at the same time.
    fn other_row(self, pattern: &Pattern, delta: i8) -> Self {
        let last = pattern.rows.len() - 1;
        let row = self.row.saturating_add_signed(delta.into()).min(last);
        let rate = |row: usize| pattern.rows[row].settings.rate.ticks();
        let step = self.step as u64 * rate(self.row) / rate(row);
        let last = usize::from(pattern.rows[row].settings.step_count) - 1;
        Self {
            row,
            step: (step as usize).min(last),
        }
    }

    fn other_step(self, pattern: &Pattern, delta: i8) -> Self {
        let count = i32::from(pattern.rows[self.row].settings.step_count);
        let step = (self.step as i32 + i32::from(delta)).rem_euclid(count);
        Self {
            step: step as usize,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum CopiedStep {
    Note(NoteStep),
    Param(ParamStep),
}

/// Where and how a step of a parameter row is drawn.
struct ParamCell {
    rect: Rect,
    /// The value that the row holds when the step comes, if it is known.
    before: Option<f32>,
    is_playing: bool,
    opacity: f32,
}

/// A setting of a note step, for the grid to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepValue {
    Velocity,
    Pitch,
    Length,
    Offset,
    Repeat,
    Chance,
}

impl StepValue {
    /// In the order of the number keys.
    const ALL: [Self; 6] = [
        Self::Velocity,
        Self::Pitch,
        Self::Length,
        Self::Offset,
        Self::Repeat,
        Self::Chance,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Pitch => "Pitch",
            Self::Length => "Length",
            Self::Offset => "Offset",
            Self::Repeat => "Repeat",
            Self::Chance => "Chance",
        }
    }

    fn text(self, settings: &RowSettings, step: &NoteStep) -> String {
        match self {
            Self::Velocity => step.velocity.to_string(),
            Self::Pitch => played_note(settings, step),
            Self::Length => format!("{}", (step.length.steps() * 100.0).round() / 100.0),
            Self::Offset => match step.offset.percent().round() as i32 {
                0 => "0".to_owned(),
                percent => format!("{percent:+}%"),
            },
            Self::Repeat => format!("x{}", step.repeats),
            Self::Chance => format!("{}%", step.chance),
        }
    }

    /// The pattern brings the result into range.
    fn change(self, step: &mut NoteStep, delta: i8) {
        match self {
            Self::Velocity => {
                let velocity = i16::from(step.velocity) + VELOCITY_INCREMENT * i16::from(delta);
                step.velocity = velocity.clamp(1, 127) as u8;
            }
            Self::Pitch => step.pitch = step.pitch.saturating_add(delta),
            Self::Length => {
                let length = next_multiple(step.length.steps(), LENGTH_INCREMENT, delta);
                step.length = StepLength::from_steps(length);
            }
            Self::Offset => {
                // Rounded, as an offset is not kept as an exact percentage.
                let percent = step.offset.percent().round();
                let percent = next_multiple(percent, OFFSET_INCREMENT, delta);
                step.offset = StepOffset::from_percent(percent);
            }
            Self::Repeat => step.repeats = step.repeats.saturating_add_signed(delta),
            Self::Chance => step.chance = changed_chance(step.chance, delta),
        }
    }
}

/// A setting of a step of a parameter row, for the grid to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParamValue {
    Value,
    Chance,
}

impl ParamValue {
    /// In the order of the number keys.
    const ALL: [Self; 2] = [Self::Value, Self::Chance];

    const fn name(self) -> &'static str {
        match self {
            Self::Value => "Value",
            Self::Chance => "Chance",
        }
    }

    fn text(self, settings: &RowSettings, step: &ParamStep) -> String {
        match self {
            Self::Value => match full_semitones(settings) {
                Some(full) => signed(step.value.share() * full),
                None => percent_text(step.value.percent()),
            },
            Self::Chance => format!("{}%", step.chance),
        }
    }

    fn change(self, settings: &RowSettings, step: &mut ParamStep, delta: i8) {
        match self {
            Self::Value => {
                let (full, increment) = match full_semitones(settings) {
                    Some(full) => (full, PITCH_INCREMENT),
                    None => (100.0, VALUE_INCREMENT),
                };
                // Rounded, as a value is not kept as an exact pitch.
                let value = (step.value.share() * full * 10.0).round() / 10.0;
                let value = next_multiple(value, increment, delta);
                step.value = Percent::from_percent(value / full * 100.0);
            }
            Self::Chance => step.chance = changed_chance(step.chance, delta),
        }
    }
}

fn changed_chance(chance: u8, delta: i8) -> u8 {
    let chance = i16::from(chance) + CHANCE_INCREMENT * i16::from(delta);
    chance.clamp(0, 100) as u8
}

/// The multiple of `increment` that lies `delta` of them from `value`, also
/// when `value` is between two.
fn next_multiple(value: f32, increment: f32, delta: i8) -> f32 {
    let units = value / increment;
    let units = if delta > 0 {
        units.floor()
    } else {
        units.ceil()
    };
    (units + f32::from(delta)) * increment
}

/// A key the pattern editor claims from the rest of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKey {
    /// Move by rows.
    Row(i8),
    /// Move by steps.
    Step(i8),
    Toggle,
    Clear,
    /// Show the setting with this place in the list of the row's kind.
    Show(u8),
    /// Raise or lower the setting shown.
    Change(i8),
    Lengthen(i8),
    Slide,
    Mute,
    Copy,
    Paste,
    /// Select the pattern this many places on.
    Pattern(i8),
    Record,
    Rest,
    Tie,
}

/// Removes the editor's keys from `input` before egui sees them, so they do not
/// also move focus or press the focused button. The keys that play notes stay.
pub fn take_keys(input: &mut egui::RawInput) -> Vec<PatternKey> {
    let mut keys = Vec::new();
    input.events.retain(|event| {
        let key = match event {
            egui::Event::Copy => PatternKey::Copy,
            egui::Event::Paste(_) => PatternKey::Paste,
            egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } => match pattern_key(*key, *modifiers) {
                Some(key) => {
                    // Held down, these would only flip back and forth.
                    if *repeat
                        && matches!(
                            key,
                            PatternKey::Toggle
                                | PatternKey::Slide
                                | PatternKey::Mute
                                | PatternKey::Record
                        )
                    {
                        return false;
                    }
                    key
                }
                None => return true,
            },
            _ => return true,
        };
        keys.push(key);
        false
    });
    keys
}

fn pattern_key(key: Key, modifiers: Modifiers) -> Option<PatternKey> {
    let shift = modifiers == Modifiers::SHIFT;
    if !shift && !modifiers.is_none() {
        return None;
    }
    Some(match (key, shift) {
        (Key::ArrowUp, false) => PatternKey::Row(-1),
        (Key::ArrowDown, false) => PatternKey::Row(1),
        (Key::ArrowLeft, false) => PatternKey::Step(-1),
        (Key::ArrowRight, false) => PatternKey::Step(1),
        (Key::ArrowUp, true) => PatternKey::Change(1),
        (Key::ArrowDown, true) => PatternKey::Change(-1),
        (Key::ArrowLeft, true) => PatternKey::Lengthen(-1),
        (Key::ArrowRight, true) => PatternKey::Lengthen(1),
        (Key::Enter, false) => PatternKey::Toggle,
        (Key::Backspace, false) => PatternKey::Clear,
        (Key::Num1, false) => PatternKey::Show(0),
        (Key::Num2, false) => PatternKey::Show(1),
        (Key::Num3, false) => PatternKey::Show(2),
        (Key::Num4, false) => PatternKey::Show(3),
        (Key::Num5, false) => PatternKey::Show(4),
        (Key::Num6, false) => PatternKey::Show(5),
        (Key::Num7, false) => PatternKey::Slide,
        (Key::M, false) => PatternKey::Mute,
        (Key::R, false) => PatternKey::Record,
        (Key::Minus, false) => PatternKey::Rest,
        (Key::Equals, false) => PatternKey::Tie,
        (Key::PageUp, false) => PatternKey::Pattern(-1),
        (Key::PageDown, false) => PatternKey::Pattern(1),
        _ => return None,
    })
}

/// An arrowhead that points right, with the middle of its back at `at`.
fn slide_mark(at: egui::Pos2, color: Color32) -> egui::Shape {
    let half = SLIDE_MARK.y / 2.0;
    let points = vec![
        at - vec2(0.0, half),
        at + vec2(SLIDE_MARK.x, 0.0),
        at + vec2(0.0, half),
    ];
    egui::Shape::convex_polygon(points, color, Stroke::NONE)
}

/// Sixteenth notes that the grid is wide: the loop or the longest row, in whole
/// beats.
fn pattern_sixteenths(pattern: &Pattern) -> f32 {
    let rows = pattern.rows.iter().map(|row| {
        let beats = f32::from(row.settings.step_count) * row.settings.rate.sixteenths() / 4.0;
        beats.ceil() * 4.0
    });
    rows.fold(f32::from(pattern.repeat.length), f32::max)
}

/// Steps that a note fills: its own and every other one it reaches into, up to
/// the last of `steps`.
fn note_steps(steps: &[NoteStep], step: usize) -> usize {
    (steps[step].length.steps().ceil() as usize).min(steps.len() - step)
}

fn is_on(row: &PatternRow, step: usize) -> bool {
    match &row.steps {
        RowSteps::Notes(steps) => steps[step].on,
        RowSteps::Params(steps) => steps[step].on,
    }
}

/// The value that a parameter row holds when it comes to its first step again.
/// Only a row that plays forward has one that is known.
fn held_at_start(settings: &RowSettings, steps: &[ParamStep]) -> Option<f32> {
    if settings.direction != Direction::Forward {
        return None;
    }
    let last = steps.iter().rev().find(|step| step.on)?;
    Some(last.value.share())
}

/// Semitones by which a full value of a row moves a pitch, or `None` if the row
/// moves something else or nothing.
fn full_semitones(settings: &RowSettings) -> Option<f32> {
    let param = settings.param()?;
    let ParamTarget::Destination(destination) = param.target else {
        return None;
    };
    let is_pitch = ModDestination::try_from(destination).is_ok_and(|it| it.is_oscillator_pitch());
    (is_pitch && param.amount != Percent::ZERO)
        .then(|| param.amount.share() * SEQUENCED_PITCH_SEMITONES)
}

fn row_height(row: &PatternRow) -> f32 {
    match row.settings.kind {
        RowKind::Note { .. } | RowKind::Gate => NOTE_ROW_HEIGHT,
        RowKind::Param(_) => PARAM_ROW_HEIGHT,
    }
}

/// How far down row `index` starts, or the end of the rows for their number.
fn row_top(pattern: &Pattern, index: usize) -> f32 {
    let above = pattern.rows[..index].iter();
    above.map(|row| row_height(row) + ROW_GAP).sum()
}

/// The rows that `range` touches.
fn visible_rows(pattern: &Pattern, range: egui::Rangef) -> impl Iterator<Item = usize> {
    (0..pattern.rows.len()).filter(move |&index| {
        range.max >= row_top(pattern, index) && range.min < row_top(pattern, index + 1)
    })
}

/// The items of `size` that `range` touches, out of `count`.
fn visible(range: egui::Rangef, size: f32, count: usize) -> Range<usize> {
    let first = (range.min / size).max(0.0) as usize;
    let end = (range.max / size).max(0.0).ceil() as usize;
    first.min(count)..end.min(count)
}

/// Text on a step, cut off where the step ends.
fn step_text(
    painter: &egui::Painter,
    step: Rect,
    at: egui::Pos2,
    align: Align2,
    text: String,
    color: Color32,
) {
    painter
        .with_clip_rect(painter.clip_rect().intersect(step))
        .text(at, align, text, FontId::proportional(12.0), color);
}

/// The name of the note that `step` plays, or how far it moves the keys.
fn played_note(settings: &RowSettings, step: &NoteStep) -> String {
    match settings.kind {
        RowKind::Note { note, .. } => note_name(step.note(note)),
        RowKind::Gate => signed(f32::from(step.pitch)),
        RowKind::Param(_) => String::new(),
    }
}

fn note_name(note: u8) -> String {
    NoteNaming::Keyboard.name(i32::from(note))
}

fn target_name(target: ParamTarget) -> String {
    match target {
        ParamTarget::Off => "No destination".to_owned(),
        ParamTarget::Destination(destination) => match ModDestination::try_from(destination) {
            Ok(destination) => destination.name().to_owned(),
            Err(_) => "Unknown destination".to_owned(),
        },
        ParamTarget::GlideTime { row } => format!("Glide time, row {}", row + 1),
    }
}

fn glide_text(glide: Percent) -> String {
    let seconds = if glide > Percent::ZERO {
        pattern_glide_seconds(glide.share())
    } else {
        0.0
    };
    if seconds < 1.0 {
        format!("{:.0} ms", seconds * 1_000.0)
    } else {
        format!("{seconds:.1} s")
    }
}

fn percent_text(percent: f32) -> String {
    signed(percent) + "%"
}

/// With a sign unless it is 0, and at most one decimal.
fn signed(value: f32) -> String {
    let tenths = (value * 10.0).round() / 10.0;
    if tenths == 0.0 {
        "0".to_owned()
    } else {
        format!("{tenths:+}")
    }
}

#[cfg(test)]
mod tests {
    use synth_core::sequencer::{KeyEvent, NoteValue, RateFeel};
    use synth_prophet::rev2::ControlMessage;

    use crate::engine::{AudioCommand, SynthEngineAudio, SynthEngineBridge};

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
        assert_eq!(view.played(), view.patch.patterns.layer_a);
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

        view.insert_param(1, ModDestination::FilterCutoff);
        view.insert_param(2, ModDestination::Osc1Frequency);
        for row in [1, 2] {
            view.view.cursor[0] = Cursor { row, step: 0 };
            // The values of a gated track of the Rev2.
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
    fn patterns_are_named_after_the_sequencer_they_are_like() {
        let mut view = View::with_rows(1);
        let name = |view: &View| pattern_name(&view.patch.patterns.layer_a, 0);
        assert_eq!(name(&view), "1 Polyphonic");
        view.pattern_mut().rows.clear();
        assert_eq!(name(&view), "1");
        view.insert_param(0, ModDestination::Osc1Frequency);
        assert_eq!(name(&view), "1 Gated");
    }

    #[test]
    fn page_keys_select_another_pattern_and_stop_at_the_last() {
        let mut view = View::with_rows(1);
        view.edit_bank(BankEdit::Insert { pattern: 1 });
        view.keys(&[PatternKey::Pattern(1), PatternKey::Pattern(1)]);
        assert_eq!(view.patch.patterns.layer_a.selected_index(), 1);
        // The keys now edit that one, which has no rows.
        view.keys(&[PatternKey::Toggle, PatternKey::Pattern(-1)]);
        view.keys(&[PatternKey::Toggle]);
        assert!(view.pattern().rows[0].note_steps()[0].on);
        assert_eq!(view.played(), view.patch.patterns.layer_a);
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
        assert_eq!(view.played(), view.patch.patterns.layer_a);
    }

    #[test]
    fn keys_edit_the_value_of_a_parameter_step() {
        let mut view = View::with_rows(1);
        view.insert_param(1, ModDestination::FilterCutoff);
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
        assert_eq!(view.played(), view.patch.patterns.layer_a);
    }

    #[test]
    fn a_pitch_changes_and_shows_in_half_semitones() {
        for amount in [100.0, 50.0, -30.0] {
            let settings = RowSettings::for_param(ParamSettings {
                target: ParamTarget::Destination(ModDestination::Osc1Frequency.into()),
                amount: Percent::from_percent(amount),
                ..ParamSettings::default()
            });
            let mut step = ParamStep::default();
            let mut shown = Vec::new();
            for _ in 0..24 {
                ParamValue::Value.change(&settings, &mut step, 1);
                shown.push(ParamValue::Value.text(&settings, &step));
            }
            assert_eq!(shown[..3], ["+0.5", "+1", "+1.5"], "{amount} %");
            assert_eq!(shown[23], "+12", "{amount} %");
        }
    }

    #[test]
    fn a_click_finds_the_step_among_rows_of_both_heights() {
        let mut view = View::with_rows(1);
        view.insert_param(0, ModDestination::Pan);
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
    fn chords_rests_and_ties_fill_an_empty_pattern_at_the_cursor() {
        let mut view = View::with_rows(0);
        view.keys(&[PatternKey::Rest]);
        assert_eq!(view.view.cursor[0].step, 0, "not recording");
        view.keys(&[PatternKey::Record]);
        view.playback.recording = true;
        view.keys(&[PatternKey::Rest]);
        view.chord(&[48, 52]);
        view.keys(&[PatternKey::Tie]);
        view.chord(&[48]);
        view.frame(Vec::new());
        let on = |view: &View, row: usize| {
            let steps = view.pattern().rows[row].note_steps().iter().enumerate();
            let on = steps.filter(|(_, step)| step.on);
            on.map(|(index, step)| (index, step.length.steps()))
                .collect::<Vec<_>>()
        };
        assert_eq!(on(&view, 0), [(1, 2.0), (3, 1.0)]);
        assert_eq!(on(&view, 1), [(1, 2.0)]);
        assert_eq!(view.cursor(), Cursor { row: 0, step: 4 });
        view.view.replace = true;
        view.keys(&[PatternKey::Step(-1), PatternKey::Rest]);
        assert_eq!(on(&view, 0), [(1, 2.0)]);
        assert_eq!(view.played(), view.patch.patterns.layer_a);
    }

    #[test]
    fn a_note_without_a_row_is_reported_until_the_next_one() {
        let mut view = View::with_rows(MAX_ROWS);
        for row in &mut view.pattern_mut().rows {
            row.settings.kind = RowKind::note(36);
        }
        view.playback.recording = true;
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

    /// The editor of layer A, driven frame by frame.
    struct View {
        ctx: egui::Context,
        view: PatternView,
        patch: Program,
        audio: SynthEngineAudio,
        bridge: SynthEngineBridge,
        time: f64,
        /// The patterns of the engine, from the edits it was sent.
        played: PatternBank,
        playback: SequencerPlaybackStatus,
    }

    impl View {
        fn with_rows(count: usize) -> Self {
            let (audio, bridge) = crate::engine::create_synth_engine_bridge(1);
            let mut patch = Program::default();
            for row in 0..count {
                patch
                    .patterns
                    .layer_a
                    .selected_mut()
                    .apply(PatternEdit::InsertRow {
                        row: row as u8,
                        settings: RowSettings::for_note(36 + row as u8),
                    });
            }
            Self {
                ctx: egui::Context::default(),
                view: PatternView::default(),
                played: patch.patterns.layer_a.clone(),
                patch,
                audio,
                bridge,
                time: 0.0,
                playback: SequencerPlaybackStatus::default(),
            }
        }

        /// Adds a parameter row, here and in the engine.
        fn insert_param(&mut self, row: u8, destination: ModDestination) {
            let settings = RowSettings::for_param(ParamSettings {
                target: ParamTarget::Destination(destination.into()),
                ..ParamSettings::default()
            });
            let edit = PatternEdit::InsertRow { row, settings };
            self.played.selected_mut().apply(edit);
            self.pattern_mut().apply(edit);
        }

        /// Edits the patterns, here and in the engine.
        fn edit_bank(&mut self, edit: BankEdit) {
            self.played.apply(edit);
            self.patch.patterns.layer_a.apply(edit);
        }

        fn pattern(&self) -> &Pattern {
            self.patch.patterns.layer_a.selected()
        }

        fn pattern_mut(&mut self) -> &mut Pattern {
            self.patch.patterns.layer_a.selected_mut()
        }

        fn cursor(&self) -> Cursor {
            self.view.cursor[0].within(self.pattern()).unwrap()
        }

        fn keys(&mut self, keys: &[PatternKey]) {
            for key in keys {
                let control = &self.bridge.control;
                self.view
                    .handle_key(*key, &mut self.patch, LayerId::A, control, self.playback);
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
                let layer = LayerId::A;
                let control = &self.bridge.control;
                self.view
                    .record_key(RecordedKey { layer, key }, &mut self.patch, control);
            }
        }

        fn played(&mut self) -> PatternBank {
            let played = &mut self.played;
            self.audio.control.drain(|command| {
                if let AudioCommand::Control(ControlMessage::EditPattern { edit, .. }) = command {
                    played.apply(edit);
                }
            });
            played.clone()
        }

        /// Draws a frame and returns how many shapes it has.
        fn frame(&mut self, events: Vec<egui::Event>) -> usize {
            self.time += 0.35;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let output = self.ctx.run_ui(input, |ui| {
                let control = &self.bridge.control;
                self.view
                    .show(ui, &mut self.patch, LayerId::A, control, self.playback);
            });
            output.shapes.len()
        }

        fn click(&mut self, row: usize, step: usize) {
            // Below the four bars.
            let grid_top = 90.0 + RULER_HEIGHT;
            let pos = pos2(
                HEADER_WIDTH + (step as f32 + 0.5) * self.view.zoom,
                grid_top + row_top(self.pattern(), row) + NOTE_ROW_HEIGHT / 2.0,
            );
            for pressed in [true, false] {
                self.frame(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]);
            }
            self.frame(Vec::new());
        }
    }
}
