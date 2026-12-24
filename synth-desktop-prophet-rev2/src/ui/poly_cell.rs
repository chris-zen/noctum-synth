//! The note and velocity cells of the polyphonic sequencer grid.
//!
//! A cell's widget id comes from its address alone, so scrolling the grid never
//! hands one cell's edit to another. The text being typed is applied when the
//! cell is left, by whatever means; only Escape discards it.

use eframe::egui;

use synth_desktop_core::note_name::NoteNaming;
use synth_prophet::rev2::{
    LayerId, LayerTarget, Patch, PolyLaneStep, PolyNote, PolyVelocity, SequenceUpdate,
    sequencer::model::POLY_LANE_COUNT,
};

use crate::engine::SynthEngineControl;

const NOTE_DRAG_SPEED: f32 = 0.2;
const VELOCITY_DRAG_SPEED: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Event,
    Velocity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    pub layer: LayerId,
    pub lane: usize,
    pub step: usize,
    pub field: Field,
}

impl Cell {
    pub fn id(self) -> egui::Id {
        let layer = self.layer == LayerId::B;
        let velocity = self.field == Field::Velocity;
        egui::Id::new(("poly_cell", layer, self.lane, self.step, velocity))
    }

    /// The next enabled cell above (`delta` -1) or below (`delta` 1) in the
    /// same step.
    fn neighbor(self, patch: &Patch, delta: isize) -> Option<Self> {
        let rows = POLY_LANE_COUNT as isize * 2;
        let mut row = self.lane as isize * 2 + isize::from(self.field == Field::Velocity);
        loop {
            row += delta;
            if !(0..rows).contains(&row) {
                return None;
            }
            let cell = Self {
                lane: row as usize / 2,
                field: if row % 2 == 0 {
                    Field::Event
                } else {
                    Field::Velocity
                },
                ..self
            };
            if cell.enabled(lane_step(patch, cell)) {
                return Some(cell);
            }
        }
    }

    fn enabled(self, lane: PolyLaneStep) -> bool {
        self.field == Field::Event || has_velocity(lane)
    }

    fn label(self, lane: PolyLaneStep) -> String {
        match self.field {
            Field::Event => event_label(lane),
            Field::Velocity => velocity_label(lane),
        }
    }

    fn parse(self, current: PolyLaneStep, text: &str) -> Option<PolyLaneStep> {
        match self.field {
            Field::Event => parse_event(current, text),
            Field::Velocity => parse_velocity(current, text),
        }
    }
}

/// The cell being edited and its text.
pub(crate) struct CellEdit {
    cell: Cell,
    text: String,
    /// The text the cell started with: leaving it untouched changes nothing.
    original: String,
}

pub(crate) struct CellEditor<'a> {
    pub edit: &'a mut Option<CellEdit>,
    pub patch: &'a mut Patch,
    pub engine: &'a SynthEngineControl,
}

impl CellEditor<'_> {
    /// Applies the edit of a cell that no longer has focus.
    pub fn finish_if_left(&mut self, ctx: &egui::Context) {
        let Some(edit) = self.edit.as_ref() else {
            return;
        };
        if ctx.memory(|memory| memory.has_focus(edit.cell.id())) {
            return;
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            *self.edit = None;
        } else {
            self.commit();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cell: Cell, size: egui::Vec2) {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        if self.edit.as_ref().is_some_and(|edit| edit.cell == cell) {
            self.show_editing(ui, cell, rect);
        } else {
            self.show_idle(ui, cell, rect);
        }
    }

    fn show_idle(&mut self, ui: &mut egui::Ui, cell: Cell, rect: egui::Rect) {
        let lane = lane_step(self.patch, cell);
        let enabled = cell.enabled(lane);
        let sense = if enabled {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::hover()
        };
        let response = ui.interact(rect, cell.id(), sense);
        paint(ui, &response, cell, lane);
        if !enabled {
            return;
        }
        if has_velocity(lane) {
            self.drag(ui, cell, lane, &response);
        }
        // Focus arrives without a click when Tab moves it.
        if response.clicked() || response.gained_focus() {
            self.start(ui.ctx(), cell);
        }
    }

    /// Dragging sideways or up and down changes a note or a velocity.
    fn drag(&mut self, ui: &egui::Ui, cell: Cell, lane: PolyLaneStep, response: &egui::Response) {
        let response = response
            .clone()
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let (PolyNote::Note(note), PolyVelocity::Velocity(velocity)) = (lane.note, lane.velocity)
        else {
            return;
        };
        if !response.dragged() {
            return;
        }
        let (current, minimum, speed) = match cell.field {
            Field::Event => (note, 0.0, NOTE_DRAG_SPEED),
            Field::Velocity => (velocity, 1.0, VELOCITY_DRAG_SPEED),
        };
        let delta = response.drag_delta();
        let exact = ui.data_mut(|data| {
            let exact = data.get_temp_mut_or(cell.id(), f32::from(current));
            if response.drag_started() {
                *exact = f32::from(current);
            }
            *exact = (*exact + (delta.x - delta.y) * speed).clamp(minimum, 127.0);
            *exact
        });
        let next = exact.round() as u8;
        if next == current {
            return;
        }
        let value = match cell.field {
            Field::Event => PolyLaneStep {
                note: PolyNote::Note(next),
                ..lane
            },
            Field::Velocity => PolyLaneStep {
                velocity: PolyVelocity::Velocity(next),
                ..lane
            },
        };
        self.write(cell, value);
    }

    fn show_editing(&mut self, ui: &mut egui::Ui, cell: Cell, rect: egui::Rect) {
        let id = cell.id();
        let vertical = ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                Some(-1)
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                Some(1)
            } else {
                None
            }
        });
        if let Some(delta) = vertical {
            self.commit();
            let target = cell.neighbor(self.patch, delta).unwrap_or(cell);
            self.start(ui.ctx(), target);
            ui.ctx().request_repaint();
            if target != cell {
                let lane = lane_step(self.patch, cell);
                let response = ui.interact(rect, id, egui::Sense::hover());
                paint(ui, &response, cell, lane);
                return;
            }
        }
        if self.selected_whole(ui.ctx())
            && let Some(erase) = consume_erase(ui)
        {
            match erase {
                Erase::Step => clear_step(self.patch, self.engine, cell.layer, cell.step),
                Erase::Lane => self.write(cell, PolyLaneStep::default()),
            }
            if let Some(edit) = self.edit.as_mut() {
                edit.text.clear();
                edit.original.clear();
            }
        }
        let Some(edit) = self.edit.as_mut() else {
            return;
        };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(
            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        ));
        let response = child.add(
            egui::TextEdit::singleline(&mut edit.text)
                .id(id)
                .margin(egui::Margin::symmetric(2, 0))
                .min_size(rect.size())
                .desired_width(rect.width() - 4.0)
                .horizontal_align(egui::Align::Center)
                .vertical_align(egui::Align::Center),
        );
        if response.lost_focus() {
            self.finish_if_left(ui.ctx());
        }
    }

    /// Starts editing `cell` with its contents selected.
    fn start(&mut self, ctx: &egui::Context, cell: Cell) {
        self.commit();
        let text = cell.label(lane_step(self.patch, cell));
        let mut state = egui::TextEdit::load_state(ctx, cell.id()).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::default(),
                egui::text::CCursor::new(text.chars().count()),
            )));
        state.store(ctx, cell.id());
        ctx.memory_mut(|memory| memory.request_focus(cell.id()));
        *self.edit = Some(CellEdit {
            cell,
            original: text.clone(),
            text,
        });
    }

    fn commit(&mut self) {
        let Some(edit) = self.edit.take() else {
            return;
        };
        if edit.text == edit.original {
            return;
        }
        let current = lane_step(self.patch, edit.cell);
        if let Some(value) = edit.cell.parse(current, &edit.text) {
            self.write(edit.cell, value);
        }
    }

    /// Whether the cell's contents are selected, so an erase key acts on the
    /// cell rather than on its text. Text erased while typing does not count.
    fn selected_whole(&self, ctx: &egui::Context) -> bool {
        let Some(edit) = self.edit.as_ref() else {
            return false;
        };
        let length = edit.text.chars().count();
        if length == 0 {
            return edit.original.is_empty();
        }
        egui::TextEdit::load_state(ctx, edit.cell.id())
            .and_then(|state| state.cursor.char_range())
            .is_some_and(|range| {
                range.primary.index.min(range.secondary.index) == 0
                    && range.primary.index.max(range.secondary.index) >= length
            })
    }

    fn write(&mut self, cell: Cell, value: PolyLaneStep) {
        write_lane(
            self.patch,
            self.engine,
            cell.layer,
            cell.step,
            cell.lane,
            value,
        );
    }
}

/// Empties all lanes of one step.
pub(crate) fn clear_step(
    patch: &mut Patch,
    engine: &SynthEngineControl,
    layer: LayerId,
    step: usize,
) {
    for lane in 0..POLY_LANE_COUNT {
        write_lane(patch, engine, layer, step, lane, PolyLaneStep::default());
    }
}

/// Writes one lane of one step to the patch, the engine and the MIDI output.
pub(crate) fn write_lane(
    patch: &mut Patch,
    engine: &SynthEngineControl,
    layer: LayerId,
    step: usize,
    lane: usize,
    value: PolyLaneStep,
) {
    let current = &mut patch.layer_mut(layer).sequence.poly.steps[step].lanes[lane];
    if *current == value {
        return;
    }
    *current = value;
    engine.set_sequence(
        LayerTarget::Explicit(layer.into()),
        SequenceUpdate::PolyLaneStep {
            step: step as u8,
            lane: lane as u8,
            value,
        },
    );
}

fn lane_step(patch: &Patch, cell: Cell) -> PolyLaneStep {
    patch.layer(cell.layer).sequence.poly.steps[cell.step].lanes[cell.lane]
}

/// What an erase key empties: Backspace the whole step, Delete the one lane.
enum Erase {
    Step,
    Lane,
}

fn consume_erase(ui: &egui::Ui) -> Option<Erase> {
    ui.input_mut(|input| {
        if input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace) {
            Some(Erase::Step)
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Delete) {
            Some(Erase::Lane)
        } else {
            None
        }
    })
}

fn paint(ui: &egui::Ui, response: &egui::Response, cell: Cell, lane: PolyLaneStep) {
    let visuals = ui.visuals();
    let widget = ui.style().interact(response);
    let enabled = cell.enabled(lane);
    // Velocity rows are darker than note rows, filled or not.
    let fill = if enabled && cell.field == Field::Event {
        widget.weak_bg_fill
    } else {
        visuals.gray_out(visuals.widgets.inactive.weak_bg_fill)
    };
    let stroke = if enabled {
        widget.bg_stroke
    } else {
        egui::Stroke::NONE
    };
    ui.painter().rect(
        response.rect,
        widget.corner_radius,
        fill,
        stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        response.rect.center(),
        egui::Align2::CENTER_CENTER,
        cell.label(lane),
        egui::TextStyle::Button.resolve(ui.style()),
        widget.text_color(),
    );
}

/// Whether a lane holds a note that plays, and so has a velocity to edit.
fn has_velocity(lane: PolyLaneStep) -> bool {
    matches!(
        lane,
        PolyLaneStep {
            note: PolyNote::Note(_),
            velocity: PolyVelocity::Velocity(_),
        }
    )
}

fn event_label(lane: PolyLaneStep) -> String {
    match (lane.note, lane.velocity) {
        (_, PolyVelocity::Reset) => String::new(),
        // Factory programs store a tie with the same velocity byte as a rest.
        (PolyNote::Tie, _) => "=".to_owned(),
        (_, PolyVelocity::Rest) => "-".to_owned(),
        (PolyNote::Note(note), PolyVelocity::Velocity(_)) => {
            NoteNaming::Panel.name(i32::from(note))
        }
    }
}

fn velocity_label(lane: PolyLaneStep) -> String {
    match lane.velocity {
        PolyVelocity::Velocity(velocity) if has_velocity(lane) => velocity.to_string(),
        _ => String::new(),
    }
}

/// An empty cell clears the lane. A note needs its octave.
fn parse_event(current: PolyLaneStep, text: &str) -> Option<PolyLaneStep> {
    let text = text.trim();
    if text.is_empty() {
        return Some(PolyLaneStep::default());
    }
    if text == "-" || text.eq_ignore_ascii_case("rest") {
        let note = match current.note {
            PolyNote::Tie => PolyNote::default(),
            note => note,
        };
        return Some(PolyLaneStep {
            note,
            velocity: PolyVelocity::Rest,
        });
    }
    let note = if text == "=" || text.eq_ignore_ascii_case("tie") {
        PolyNote::Tie
    } else if let Ok(number) = text.parse::<u8>() {
        PolyNote::Note((number <= 127).then_some(number)?)
    } else {
        PolyNote::Note(NoteNaming::Panel.parse(text)?)
    };
    let velocity = match current.velocity {
        PolyVelocity::Velocity(_) => current.velocity,
        PolyVelocity::Reset | PolyVelocity::Rest => PolyVelocity::Velocity(127),
    };
    Some(PolyLaneStep { note, velocity })
}

/// An empty cell clears the lane, note included.
fn parse_velocity(current: PolyLaneStep, text: &str) -> Option<PolyLaneStep> {
    let text = text.trim();
    if text.is_empty() {
        return Some(PolyLaneStep::default());
    }
    let velocity = text
        .parse::<u8>()
        .ok()
        .filter(|value| (1..=127).contains(value))?;
    has_velocity(current).then_some(PolyLaneStep {
        velocity: PolyVelocity::Velocity(velocity),
        ..current
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_show_nothing_for_empty_cells() {
        assert_eq!(event_label(PolyLaneStep::default()), "");
        assert_eq!(velocity_label(PolyLaneStep::default()), "");
        assert_eq!(event_label(note(0, 1)), "C0");
        assert_eq!(event_label(note(127, 1)), "G10");
        assert_eq!(velocity_label(note(60, 127)), "127");
        let rest = lane(PolyNote::Note(37), PolyVelocity::Rest);
        assert_eq!(event_label(rest), "-");
        assert_eq!(velocity_label(rest), "");
        let tie = lane(PolyNote::Tie, PolyVelocity::Velocity(91));
        assert_eq!(event_label(tie), "=");
        assert_eq!(velocity_label(tie), "");
    }

    #[test]
    fn event_text_accepts_notes_ties_rests_and_nothing() {
        let empty = PolyLaneStep::default();
        for (text, expected) in [
            ("C5", 60),
            ("c#5", 61),
            ("Db5", 61),
            ("G10", 127),
            ("127", 127),
        ] {
            assert_eq!(parse_event(empty, text), Some(note(expected, 127)));
        }
        assert_eq!(parse_event(note(60, 90), "D5"), Some(note(62, 90)));
        for text in ["C", "C#", "G#10", "C-1", "128", "<", "reset", "."] {
            assert_eq!(parse_event(empty, text), None, "{text}");
        }
        let tie = lane(PolyNote::Tie, PolyVelocity::Velocity(127));
        assert_eq!(parse_event(empty, "="), Some(tie));
        assert_eq!(parse_event(empty, "tie"), Some(tie));
        let rest = lane(PolyNote::Note(60), PolyVelocity::Rest);
        assert_eq!(parse_event(empty, "-"), Some(rest));
        assert_eq!(parse_event(tie, "rest"), Some(rest));
        assert_eq!(parse_event(note(60, 90), ""), Some(empty));
    }

    #[test]
    fn velocity_text_accepts_one_to_127_on_a_note() {
        let current = note(60, 100);
        assert_eq!(parse_velocity(current, "1"), Some(note(60, 1)));
        assert_eq!(parse_velocity(current, "127"), Some(note(60, 127)));
        assert_eq!(parse_velocity(current, ""), Some(PolyLaneStep::default()));
        for text in ["0", "128", "-", "="] {
            assert_eq!(parse_velocity(current, text), None, "{text}");
        }
        assert_eq!(parse_velocity(PolyLaneStep::default(), "100"), None);
    }

    fn note(note: u8, velocity: u8) -> PolyLaneStep {
        lane(PolyNote::Note(note), PolyVelocity::Velocity(velocity))
    }

    fn lane(note: PolyNote, velocity: PolyVelocity) -> PolyLaneStep {
        PolyLaneStep { note, velocity }
    }
}
