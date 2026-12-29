//! The pattern editor: the patterns of the layer, one line of steps per row of
//! the selected one, and the settings of the row and the step at the cursor.
//!
//! The mouse and the keyboard share the cursor, and every edit is a
//! [`BankEdit`] that changes the host's patterns and is sent on to what plays
//! them.

mod grid;
mod keys;
mod panels;
mod record;
mod rows;
mod stroke;
#[cfg(test)]
mod tests;
mod values;

use std::ops::RangeInclusive;

use eframe::egui::{self, vec2};

use noctum_core::sequencer::{
    BankEdit, NoteStep, ParamStep, Pattern, PatternEdit, PatternRecorder, RowSettings, RowSteps,
};

use crate::sequencer::{
    MAX_LAYERS, SequencerHost,
    list::{self, BankEditor},
    view::{
        keys::CopiedStep,
        panels::{loop_settings, playback_settings, row_panel, scale_settings, step_panel},
        stroke::Drawing,
        values::{ParamValue, StepValue},
    },
};

pub use crate::sequencer::view::keys::{PatternKey, take_keys};

const HEADER_WIDTH: f32 = 200.0;
const MUTE_WIDTH: f32 = 28.0;
/// Width of a row header without its mute button and the gaps.
const ROW_NAME_WIDTH: f32 = HEADER_WIDTH - 8.0 - MUTE_WIDTH - 4.0;
/// How close to the end of the loop a drag on the ruler takes it.
const LOOP_GRIP: f32 = 10.0;
const RULER_HEIGHT: f32 = 20.0;
const NOTE_ROW_HEIGHT: f32 = 36.0;
/// Height of the button that adds a row.
const ADD_ROW_HEIGHT: f32 = 22.0;
/// Height of the line under the rows.
const BAR_HEIGHT: f32 = 30.0;
const ROW_GAP: f32 = 4.0;
/// Height of the settings of the row and the step.
const PANEL_HEIGHT: f32 = 98.0;
/// Wide enough for a row of any kind, so that the step beside it stays in place.
const ROW_PANEL_WIDTH: f32 = 336.0;
/// Width of the names of the parts of the section.
const LABEL_WIDTH: f32 = 72.0;
/// Width of a sixteenth note.
const ZOOM: RangeInclusive<f32> = 12.0..=100.0;
/// How long the view stays with a cursor that moved before it follows playback
/// again.
const CURSOR_HOLD_SECONDS: f64 = 3.0;
/// The same for a pitch, in semitones.
const PITCH_INCREMENT: f32 = 0.5;

pub struct PatternView {
    /// One per layer. It may lie outside the pattern, see [`Cursor::within`].
    cursor: [Cursor; MAX_LAYERS],
    /// The setting that the steps show and that Shift with up and down changes,
    /// of note rows and of parameter rows.
    shown: StepValue,
    shown_param: ParamValue,
    /// For a [`SequencerHost`] with drums, whose notes have no length.
    drums: bool,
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
    copied_pattern: Option<Pattern>,
    drawing: Option<Drawing>,
    dragged_row: Option<usize>,
    /// The end of the loop is being dragged on the ruler.
    dragging_loop: bool,
    /// What was drawn or moved, for the history.
    done: Option<String>,
    /// Where the section would end if it filled the window without scrolling.
    bottom: f32,
    /// Where the grid was last drawn.
    #[cfg(test)]
    grid_top: f32,
    #[cfg(test)]
    grid_left: f32,
    /// How far the settings of the row and the step reach.
    #[cfg(test)]
    right: f32,
    recorders: [PatternRecorder; MAX_LAYERS],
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
            cursor: [Cursor::default(); MAX_LAYERS],
            shown: StepValue::Pitch,
            shown_param: ParamValue::Value,
            drums: false,
            zoom: 48.0,
            fit: true,
            follow: true,
            cursor_moved: false,
            hold_until: 0.0,
            copied: None,
            copied_pattern: None,
            drawing: None,
            dragged_row: None,
            dragging_loop: false,
            done: None,
            bottom: 0.0,
            #[cfg(test)]
            grid_top: 0.0,
            #[cfg(test)]
            grid_left: 0.0,
            #[cfg(test)]
            right: 0.0,
            recorders: Default::default(),
            replace: false,
            on_grid: false,
            lost_note: false,
        }
    }
}

impl PatternView {
    /// For an instrument that has [`SequencerHost::drums`]. Its notes have neither length
    /// nor a scale, and its keys leave the pattern alone.
    pub fn for_drums() -> Self {
        Self {
            shown: StepValue::Velocity,
            drums: true,
            ..Self::default()
        }
    }

    /// Whether the user is drawing. All of it is one change for the history.
    pub fn is_drawing(&self, ctx: &egui::Context) -> bool {
        (self.drawing.is_some() || self.dragging_loop)
            && ctx.input(|input| input.pointer.primary_down() || input.pointer.primary_released())
    }

    /// The name of a change that was just made, if it has a special one.
    pub fn take_change(&mut self) -> Option<String> {
        self.done.take()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, host: &mut impl SequencerHost, layer: usize) {
        let available = ui.available_size();
        // The rows take the height that is left. In a low window even the least
        // of them does not leave enough for the rest.
        egui::ScrollArea::vertical()
            .id_salt("pattern_section")
            .auto_shrink(false)
            .show(ui, |ui| {
                self.bottom = ui.cursor().top() + available.y;
                egui::Frame::group(ui.style())
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        // Both margins and both borders, as the bars above.
                        ui.set_width((available.x - 22.0).max(0.0));
                        self.section(ui, host, layer);
                    });
            });
    }

    /// The parts of the section: the patterns, the settings of the selected
    /// one, how to record it, how it is shown, and its rows.
    fn section(&mut self, ui: &mut egui::Ui, host: &mut impl SequencerHost, layer: usize) {
        let position = host.playback(layer).pattern;
        let reload = ui.horizontal_top(|ui| {
            ui.horizontal(|ui| {
                ui.strong("Pattern");
                ui.separator();
            });
            let mut patterns = BankEditor {
                host: &mut *host,
                layer,
            };
            list::show(ui, &mut patterns, &mut self.copied_pattern, position)
        });
        if reload.inner {
            host.reload(layer);
        }
        ui.separator();
        let mut editor = PatternEditor::new(host, layer);
        part(ui, "Playback", |ui| {
            if self.drums {
                loop_settings(ui, &mut editor);
            } else {
                playback_settings(ui, &mut editor);
                scale_settings(ui, &mut editor);
            }
        });
        ui.separator();
        part(ui, "Recording", |ui| {
            self.record_settings(ui, host, layer);
        });
        ui.separator();
        let mut editor = PatternEditor::new(host, layer);
        // Another pattern may play until the selected one takes over.
        let position = position.filter(|position| position.pattern == editor.index);
        ui.add_space(4.0);
        if editor.pattern().rows.is_empty() {
            ui.horizontal(|ui| {
                self.add_row_menu(ui, &mut editor, vec2(ROW_NAME_WIDTH, ADD_ROW_HEIGHT));
                ui.label("Empty pattern. Add a row or record to start.");
            });
            return;
        }
        self.grid(ui, &mut editor, position);
        self.bottom_bar(ui, &mut editor);
        let Some(cursor) = self.cursor[layer].within(editor.pattern()) else {
            return;
        };
        ui.add_space(2.0);
        ui.separator();
        ui.add_space(2.0);
        let size = vec2(ui.available_width(), PANEL_HEIGHT);
        let layout = egui::Layout::left_to_right(egui::Align::Min);
        let _settings = ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.vertical(|ui| {
                ui.set_width(ROW_PANEL_WIDTH);
                row_panel(ui, &mut editor, cursor.row);
            });
            ui.add(egui::Separator::default().spacing(20.0));
            ui.vertical(|ui| step_panel(ui, &mut editor, cursor));
        });
        #[cfg(test)]
        {
            self.right = _settings.response.rect.right();
        }
    }

    /// The button that adds a row, under the names, and how the steps are shown,
    /// under the steps.
    fn bottom_bar(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
    ) {
        ui.horizontal_top(|ui| {
            // As wide as a row header with its mute button, and as high as the line.
            let size = vec2(HEADER_WIDTH - 8.0, BAR_HEIGHT);
            self.add_row_menu(ui, editor, size);
            ui.add_space(8.0 - ui.spacing().item_spacing.x);
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(BAR_HEIGHT);
                self.view_options(ui, editor);
            });
        });
    }

    fn move_cursor(&mut self, layer: usize, cursor: Cursor) {
        self.cursor[layer] = cursor;
        self.cursor_moved = true;
    }
}

/// A line of the section: its name, and what `add_contents` puts beside it.
fn part(ui: &mut egui::Ui, name: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        let height = ui.spacing().interact_size.y;
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(vec2(LABEL_WIDTH, height), layout, |ui| {
            ui.set_min_width(LABEL_WIDTH);
            ui.label(name);
        });
        ui.horizontal_wrapped(add_contents);
    });
}

/// A button that is lit while `on`.
fn switch(on: bool, label: &str) -> egui::Button<'_> {
    egui::Button::selectable(on, label).frame_when_inactive(true)
}

/// The selected pattern of a layer, with what an edit of it needs.
struct PatternEditor<'a, H> {
    host: &'a mut H,
    layer: usize,
    /// The place of the pattern in the layer.
    index: u8,
}

impl<'a, H: SequencerHost> PatternEditor<'a, H> {
    fn new(host: &'a mut H, layer: usize) -> Self {
        Self {
            index: host.bank(layer).selected_index(),
            host,
            layer,
        }
    }

    fn pattern(&self) -> &Pattern {
        self.host.bank(self.layer).selected()
    }

    fn apply(&mut self, edit: PatternEdit) {
        if self.host.bank_mut(self.layer).selected_mut().apply(edit) {
            let pattern = self.index;
            self.host
                .send_edit(self.layer, BankEdit::Pattern { pattern, edit });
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
        match &self.pattern().rows[cursor.row].steps {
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
        let mut settings = self.pattern().rows[row].settings;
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
