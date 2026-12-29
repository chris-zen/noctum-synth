//! Drawing a setting over the steps of a row with the pointer.

use eframe::egui::{self, CursorIcon, Rect};

use noctum_core::sequencer::{RowKind, RowSteps};

use crate::sequencer::{
    SequencerHost,
    view::{
        CURSOR_HOLD_SECONDS, Cursor, PatternEditor, PatternView,
        grid::{row_height, row_top, visible_rows},
        values::{full_semitones, note_over},
    },
};

/// Space above and below the values that are drawn.
pub(super) const DRAW_MARGIN: f32 = 2.0;

impl PatternView {
    /// Draws the setting that is shown over the steps of the row where the
    /// pointer was pressed, wherever it goes until it is released.
    pub(super) fn draw(
        &mut self,
        ui: &egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        response: &egui::Response,
        viewport: Rect,
    ) {
        if response.hovered() || self.drawing.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        let (pressed, down, released, pointer) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.primary_pressed(),
                pointer.primary_down(),
                pointer.primary_released(),
                pointer.latest_pos(),
            )
        });
        let Some(pointer) = pointer else {
            return;
        };
        let mut at = pointer - response.rect.min;
        if pressed && response.is_pointer_button_down_on() {
            let row = visible_rows(editor.pattern(), egui::Rangef::point(at.y)).next();
            self.drawing = row
                .filter(|&row| at.x < self.row_width(&editor.pattern().rows[row]))
                .map(|row| Drawing { row, last: at });
        }
        // Released while the section was not shown.
        if !down && !released {
            self.drawing = None;
        }
        let Some(drawing) = self.drawing else {
            return;
        };
        // Steps out of sight stay as they are.
        at.x = at.x.clamp(viewport.left(), viewport.right() - 1.0);
        let text = self.draw_to(editor, drawing, at);
        if let Some(text) = text {
            let anchor = egui::PopupAnchor::Pointer;
            let id = response.id.with("drawn");
            egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), id, anchor)
                .gap(16.0)
                .show(|ui| ui.label(text));
        }
        self.drawing = down.then_some(Drawing {
            last: at,
            ..drawing
        });
        self.hold_until = ui.input(|input| input.time) + CURSOR_HOLD_SECONDS;
        if !down && let Some(row) = editor.pattern().rows.get(drawing.row) {
            let name = match row.settings.kind {
                RowKind::Param(_) => self.shown_param.name(),
                RowKind::Note { .. } | RowKind::Gate => self.shown.name(),
            };
            self.done = Some(format!(
                "{} row {}: {} drawn",
                editor.host.layer_names()[editor.layer],
                drawing.row + 1,
                name.to_lowercase()
            ));
        }
    }

    /// Draws a line from the last place of `drawing` to `to`. Returns what the
    /// step there now shows.
    fn draw_to(
        &mut self,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        drawing: Drawing,
        to: egui::Vec2,
    ) -> Option<String> {
        let Drawing { row, last: from } = drawing;
        let settings = editor.pattern().rows.get(row)?.settings;
        let full = full_semitones(editor.host, &settings);
        let scale = editor.pattern().scale.scale;
        let top = row_top(editor.pattern(), row) + DRAW_MARGIN;
        let height = row_height(&editor.pattern().rows[row]) - 2.0 * DRAW_MARGIN;
        let width = settings.rate.sixteenths() * self.zoom;
        let last_step = usize::from(settings.step_count) - 1;
        let step_at = |x: f32| ((x / width).max(0.0) as usize).min(last_step);
        let (first, end) = (step_at(from.x), step_at(to.x));
        // From where the pointer was to where it is, in either direction.
        let steps = (0..=first.abs_diff(end)).map(|far| {
            if first <= end {
                first + far
            } else {
                first - far
            }
        });
        let (shown, shown_param) = (self.shown, self.shown_param);
        for step in steps {
            let y = if step == end {
                to.y
            } else {
                // Where the line crosses the middle of the step.
                let middle = (step as f32 + 0.5) * width;
                let way = ((middle - from.x) / (to.x - from.x)).clamp(0.0, 1.0);
                from.y + way * (to.y - from.y)
            };
            let height = (1.0 - (y - top) / height).clamp(0.0, 1.0);
            // A note is drawn over all steps that it fills.
            let step = note_over(&editor.pattern().rows[row], step, self.drums).unwrap_or(step);
            editor.change_step(
                Cursor { row, step },
                |step| {
                    if step.on {
                        shown.draw(&settings, scale, step, height);
                    }
                },
                |step| {
                    step.on = true;
                    shown_param.draw(full, step, height);
                },
            );
        }
        self.cursor[editor.layer] = Cursor { row, step: end };
        match &editor.pattern().rows[row].steps {
            RowSteps::Notes(steps) => {
                let step = note_over(&editor.pattern().rows[row], end, self.drums)?;
                Some(shown.text(&settings, &steps[step], self.drums))
            }
            RowSteps::Params(steps) => Some(shown_param.text(full, &steps[end])),
        }
    }
}

/// The setting of a row that is being drawn with the pointer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Drawing {
    row: usize,
    /// Where the pointer was, from the top left of the steps.
    last: egui::Vec2,
}
