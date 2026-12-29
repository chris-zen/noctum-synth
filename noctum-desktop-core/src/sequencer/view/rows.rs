//! The names of the rows beside the grid: selecting, muting, dragging and
//! adding rows.

use eframe::egui::{
    self, Align2, CursorIcon, FontId, Key, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use noctum_core::sequencer::{
    MAX_ROWS, ParamSettings, ParamStep, Pattern, PatternEdit, Percent, RowKind, RowSettings,
    place_after_move,
};

use crate::{
    icons::{Icon, menu_item},
    sequencer::{
        SequencerHost,
        view::{
            Cursor, HEADER_WIDTH, MUTE_WIDTH, NOTE_ROW_HEIGHT, PatternEditor, PatternView, ROW_GAP,
            ROW_NAME_WIDTH, RULER_HEIGHT,
            grid::{row_height, row_top, visible_rows},
            values::{percent_text, row_name, target_name},
        },
    },
    theme,
};

/// Note of the first row.
const FIRST_NOTE: u8 = 48;
/// A dragged row scrolls the others this close to their top or bottom.
const SCROLL_EDGE: f32 = 14.0;
/// Points per second.
const DRAG_SCROLL_SPEED: f32 = 400.0;
/// Glide time of a new parameter row, in percent. Its steps only glide when
/// they are told to.
const FIRST_GLIDE: f32 = 40.0;

impl PatternView {
    /// The names of the rows, which stay in place when the steps scroll
    /// sideways. Dragging one moves its row. Returns how far that scrolls them.
    pub(super) fn headers(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        area: Rect,
        height: f32,
        offset: f32,
    ) -> f32 {
        let column = Rect::from_min_size(
            area.min + vec2(0.0, RULER_HEIGHT),
            vec2(HEADER_WIDTH, height),
        );
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column));
        ui.shrink_clip_rect(column);
        let layer = editor.layer;
        let cursor = self.cursor[layer].within(editor.pattern());
        let rows = egui::Rangef::new(offset, offset + height);
        let visible: Vec<_> = visible_rows(editor.pattern(), rows).collect();
        for index in visible {
            let row = &editor.pattern().rows[index];
            let settings = row.settings;
            let row_height = row_height(row);
            let top = column.top() + row_top(editor.pattern(), index) - offset;
            let line = Rect::from_min_size(
                pos2(column.left(), top),
                vec2(HEADER_WIDTH - 8.0, row_height),
            );
            let mute = line.with_min_x(line.right() - MUTE_WIDTH);
            let header = line.with_max_x(line.left() + ROW_NAME_WIDTH);

            let id = ui.id().with(("pattern_row", layer, index));
            let response = ui.interact(header, id, Sense::click_and_drag());
            if response.drag_started_by(egui::PointerButton::Primary) {
                self.dragged_row = Some(index);
            }
            let selected = cursor.is_some_and(|cursor| cursor.row == index);
            let visuals = ui.visuals();
            let text = theme::grid_text(visuals);
            let faint_text = theme::grid_faint_text(visuals);
            let header_fill = theme::row_header(visuals);
            let outside_scale = theme::outside_scale(visuals);
            let (muted_fill, muted_text) =
                (theme::row_muted(visuals), theme::row_muted_text(visuals));
            let fill = if selected {
                theme::row_selected(visuals)
            } else {
                header_fill
            };
            ui.painter().rect_filled(header, 4.0, fill);
            if response.hovered() || self.dragged_row == Some(index) {
                let stroke = Stroke::new(1.0_f32, faint_text);
                ui.painter()
                    .rect_stroke(header, 4.0, stroke, StrokeKind::Inside);
            }
            let faint = if selected { text } else { faint_text };
            let label = |at, align, shown: String, size, color| {
                let painter = ui
                    .painter()
                    .with_clip_rect(ui.clip_rect().intersect(header.shrink2(vec2(4.0, 0.0))));
                painter.text(at, align, shown, FontId::proportional(size), color);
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
                    let scale = editor.pattern().scale.scale;
                    let in_scale = scale.is_none_or(|scale| scale.contains(note));
                    let color = if in_scale { text } else { outside_scale };
                    let shown = row_name(editor.host, note);
                    label(name, Align2::LEFT_CENTER, shown, 13.0, color);
                }
                RowKind::Param(param) => {
                    let target = target_name(editor.host, param.target);
                    label(name, Align2::LEFT_CENTER, target, 13.0, text);
                    let amount = percent_text(param.amount.percent());
                    let at = pos2(name.x, second_line);
                    label(at, Align2::LEFT_CENTER, amount, 12.0, faint);
                }
                RowKind::Gate => {
                    label(name, Align2::LEFT_CENTER, "Gate".to_owned(), 13.0, text);
                }
            }
            let right = pos2(header.right() - 8.0, second_line);
            label(right, Align2::RIGHT_CENTER, steps, 12.0, faint);
            if response.clicked() {
                let step = cursor.map_or(0, |cursor| cursor.step);
                self.move_cursor(layer, Cursor { row: index, step });
            }
            let (fill, color) = if settings.muted {
                (muted_fill, muted_text)
            } else {
                (header_fill, text)
            };
            let button = egui::Button::new(egui::RichText::new("M").color(color)).fill(fill);
            if ui.put(mute, button).on_hover_text("Mute").clicked() {
                editor.change_row(index, |row| row.muted = !row.muted);
            }
        }
        self.drag_row(&ui, editor, column, offset)
    }

    /// Shows where the dragged row goes, and moves it there when it is released.
    /// Returns how far to scroll to bring other places into view.
    fn drag_row(
        &mut self,
        ui: &egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        column: Rect,
        offset: f32,
    ) -> f32 {
        let Some(row) = self.dragged_row else {
            return 0.0;
        };
        let pointer = ui.ctx().pointer_latest_pos();
        let (down, cancelled, time) = ui.input(|input| {
            let down = input.pointer.primary_down();
            // Or released while the section was not shown.
            let lost = !down && !input.pointer.primary_released();
            (
                down,
                lost || input.key_pressed(Key::Escape),
                input.stable_dt,
            )
        });
        let Some(pointer) = pointer.filter(|_| !cancelled && row < editor.pattern().rows.len())
        else {
            self.dragged_row = None;
            return 0.0;
        };
        let gap = row_gap_at(editor.pattern(), pointer.y - column.top() + offset);
        if down {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let y = column.top() + row_top(editor.pattern(), gap) - offset - ROW_GAP / 2.0;
            let y = y.clamp(column.top() + 1.5, column.bottom() - 1.5);
            let mark = Rect::from_x_y_ranges(column.x_range(), y - 1.5..=y + 1.5);
            ui.painter()
                .rect_filled(mark, 1.0, theme::drop_mark(ui.visuals()));
            let step = DRAG_SCROLL_SPEED * time.min(0.1);
            return if pointer.y < column.top() + SCROLL_EDGE {
                -step
            } else if pointer.y > column.bottom() - SCROLL_EDGE {
                step
            } else {
                0.0
            };
        }
        self.dragged_row = None;
        // Its own place is empty once it is taken away.
        let to = gap - usize::from(gap > row);
        if to != row {
            let (from, place) = (row as u8, to as u8);
            editor.apply(PatternEdit::MoveRow {
                row: from,
                to: place,
            });
            if let Some(cursor) = self.cursor[editor.layer].within(editor.pattern()) {
                let row = place_after_move(cursor.row as u8, from, place).into();
                self.move_cursor(editor.layer, Cursor { row, ..cursor });
            }
            self.done = Some(format!(
                "{} row {} moved to {}",
                editor.host.layer_names()[editor.layer],
                row + 1,
                to + 1
            ));
        }
        0.0
    }

    /// A button as wide as a row header. It asks for the kind of a new row, which
    /// goes after the last one.
    pub(super) fn add_row_menu(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        size: egui::Vec2,
    ) {
        let button = egui::Button::new("+")
            .fill(theme::row_header(ui.visuals()))
            .corner_radius(4.0);
        // Sized from outside, which centres the sign.
        let button = ui
            .add_enabled_ui(!editor.pattern().rows.is_full(), |ui| {
                ui.add_sized(size, button)
            })
            .inner
            .on_hover_text("Add a row")
            .on_disabled_hover_text(format!("A pattern has up to {MAX_ROWS} rows"));
        if self.drums {
            self.add_drum_row(&button, editor);
            return;
        }
        let has_gate = editor.pattern().gate_row().is_some();
        let chosen = egui::Popup::menu(&button).show(|ui| {
            let note = menu_item(ui, Icon::Note, "Note", true).on_hover_text("A row of notes");
            let param = menu_item(ui, Icon::Parameter, "Parameter", true)
                .on_hover_text("A row that moves a parameter");
            let gate = menu_item(ui, Icon::Gate, "Gate", !has_gate)
                .on_hover_text("Held keys sound together while a step of this row is on")
                .on_disabled_hover_text("A pattern has one gate row");
            [note, param, gate].map(|item| item.clicked())
        });
        let Some([note, param, gate]) = chosen.map(|chosen| chosen.inner) else {
            return;
        };

        let above = &editor.pattern().rows;
        let kind = if note {
            let scale = editor.pattern().scale.scale;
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
            kind.unwrap_or(RowKind::note(FIRST_NOTE))
        } else if param {
            param_row()
        } else if gate {
            RowKind::Gate
        } else {
            return;
        };
        self.add_row(editor, kind);
    }

    /// The menu of a new row where each drum has rows of its own.
    fn add_drum_row(
        &mut self,
        button: &egui::Response,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
    ) {
        let drums = editor.host.drums();
        let chosen = egui::Popup::menu(button).show(|ui| {
            let param = menu_item(ui, Icon::Parameter, "Parameter", true)
                .on_hover_text("A row that moves a parameter");
            let mut kind = param.clicked().then(param_row);
            ui.separator();
            for drum in &drums {
                if menu_item(ui, Icon::Note, &drum.name, true).clicked() {
                    kind = Some(RowKind::Note {
                        note: drum.note,
                        fixed: true,
                    });
                }
            }
            kind
        });
        if let Some(kind) = chosen.and_then(|chosen| chosen.inner) {
            self.add_row(editor, kind);
        }
    }

    /// Adds a row after the last one, which it is like.
    fn add_row(&mut self, editor: &mut PatternEditor<'_, impl SequencerHost>, kind: RowKind) {
        let above = &editor.pattern().rows;
        let row = above.len();
        let like = above.last().map(|row| row.settings).unwrap_or_default();
        editor.apply(PatternEdit::InsertRow {
            row: row as u8,
            settings: RowSettings {
                kind,
                muted: false,
                ..like
            },
        });
        // At 0 they leave the parameter where it is. A step that is off would
        // hold the value of the one before.
        editor.apply(PatternEdit::FillParamRow {
            row: row as u8,
            value: ParamStep {
                on: true,
                ..ParamStep::default()
            },
        });
        self.move_cursor(editor.layer, Cursor { row, step: 0 });
    }
}

fn param_row() -> RowKind {
    RowKind::Param(ParamSettings {
        glide: Percent::from_percent(FIRST_GLIDE),
        ..ParamSettings::default()
    })
}

/// The place between the rows that is nearest to `y`: above the row of that
/// index, or below the last one.
fn row_gap_at(pattern: &Pattern, y: f32) -> usize {
    let middle = |index| row_top(pattern, index) + row_height(&pattern.rows[index]) / 2.0;
    (0..pattern.rows.len())
        .take_while(|&index| y > middle(index))
        .count()
}
