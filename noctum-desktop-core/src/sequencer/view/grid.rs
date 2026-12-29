//! Draws the ruler and the steps of the rows, and takes the clicks on them.

use std::ops::Range;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2,
};

use noctum_core::sequencer::{
    Direction, NoteStep, ParamStep, Pattern, PatternEdit, PatternPosition, PatternRow, RowKind,
    RowSettings, RowSteps, RunMode, pattern::MAX_LOOP_LENGTH,
};

use crate::{
    sequencer::{
        SequencerHost,
        view::{
            ADD_ROW_HEIGHT, CURSOR_HOLD_SECONDS, Cursor, HEADER_WIDTH, LOOP_GRIP, NOTE_ROW_HEIGHT,
            PANEL_HEIGHT, PatternEditor, PatternView, ROW_GAP, RULER_HEIGHT, ZOOM,
            values::{bar_height, full_semitones, is_on, note_steps},
        },
    },
    theme,
};

const PARAM_ROW_HEIGHT: f32 = 64.0;
const CELL_GAP: f32 = 2.0;
const SCROLL_BAR_HEIGHT: f32 = 14.0;
/// What is below the grid: the line that adds a row, and the settings.
const BELOW_GRID: f32 = ADD_ROW_HEIGHT + PANEL_HEIGHT + ROW_GAP + 38.0;
/// Height of the rows that the grid shows even in a low window.
const MIN_ROWS_HEIGHT: f32 = 120.0;
/// Steps narrower than this carry no text.
const TEXT_WIDTH: f32 = 30.0;
/// Size of the arrowhead on a step that slides.
const SLIDE_MARK: egui::Vec2 = vec2(6.0, 8.0);

impl PatternView {
    pub(super) fn grid(
        &mut self,
        ui: &mut egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        position: Option<PatternPosition>,
    ) {
        let rows_height = row_top(editor.pattern(), editor.pattern().rows.len());
        let room = self.bottom - ui.cursor().top() - RULER_HEIGHT - SCROLL_BAR_HEIGHT - BELOW_GRID;
        let height = rows_height.min(room.max(MIN_ROWS_HEIGHT));
        let steps_width = ui.available_width() - HEADER_WIDTH;
        let scrolls =
            !self.fit && pattern_sixteenths(editor.pattern()) * self.zoom > steps_width + 0.5;
        let scroll_bar = if scrolls { SCROLL_BAR_HEIGHT } else { 0.0 };
        let size = vec2(ui.available_width(), RULER_HEIGHT + height + scroll_bar);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        #[cfg(test)]
        {
            self.grid_top = area.top();
            self.grid_left = area.left();
        }
        let cells = Rect::from_min_max(area.min + vec2(HEADER_WIDTH, RULER_HEIGHT), area.max);
        let sixteenths = pattern_sixteenths(editor.pattern());
        if std::mem::take(&mut self.fit) {
            self.zoom = (cells.width() / sixteenths).clamp(*ZOOM.start(), *ZOOM.end());
        }

        let content = vec2(sixteenths * self.zoom, rows_height);
        let layer = editor.layer;
        let draws = self.drawing.is_some() || ui.input(|input| input.modifiers.shift_only());
        // Otherwise dragging scrolls.
        let sense = if draws {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let mut cells_ui = ui.new_child(egui::UiBuilder::new().max_rect(cells));
        let output = egui::ScrollArea::both()
            .id_salt(("pattern_grid", layer))
            .auto_shrink(false)
            .show_viewport(&mut cells_ui, |ui, viewport| {
                let (rect, response) = ui.allocate_exact_size(content, sense);
                self.scroll(ui, editor.pattern(), layer, rect, viewport, position);
                if draws {
                    self.draw(ui, editor, &response, viewport);
                } else if let Some(pointer) = response.interact_pointer_pos()
                    && response.clicked()
                {
                    self.click(editor, pointer - rect.min);
                }
                self.paint_rows(ui, editor, rect, viewport, position);
            });
        // Drawn after the cells, to stay level with them while they scroll.
        let mut state = output.state;
        self.ruler(ui, editor, area, state.offset.x, position);
        let scrolled = self.headers(ui, editor, area, cells.height(), state.offset.y);
        if scrolled != 0.0 {
            let lowest = (rows_height - output.inner_rect.height()).max(0.0);
            state.offset.y = (state.offset.y + scrolled).clamp(0.0, lowest);
            state.store(ui.ctx(), output.id);
            ui.ctx().request_repaint();
        }
    }

    /// Keeps the cursor in view when it moves, and otherwise the playback.
    fn scroll(
        &mut self,
        ui: &egui::Ui,
        pattern: &Pattern,
        layer: usize,
        content: Rect,
        viewport: Rect,
        position: Option<PatternPosition>,
    ) {
        let now = ui.input(|input| input.time);
        if std::mem::take(&mut self.cursor_moved) {
            self.hold_until = now + CURSOR_HOLD_SECONDS;
            if let Some(cursor) = self.cursor[layer].within(pattern) {
                let step = self.step_rect(pattern, content.min, cursor.row, cursor.step);
                ui.scroll_to_rect(step, None);
            }
        } else if let Some(position) = position
            && self.follow
            && now >= self.hold_until
            && pattern.keys.run != RunMode::KeyStep
        {
            let x = followed_sixteenth(pattern, position) * self.zoom;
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
    pub(super) fn click(
        &mut self,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        at: egui::Vec2,
    ) {
        let at_y = egui::Rangef::point(at.y);
        let Some(row) = visible_rows(editor.pattern(), at_y).next() else {
            return;
        };
        let settings = editor.pattern().rows[row].settings;
        let step = (at.x / (settings.rate.sixteenths() * self.zoom)) as usize;
        if step >= usize::from(settings.step_count) {
            return;
        }
        let cursor = Cursor { row, step };
        let was_here = self.cursor[editor.layer].within(editor.pattern());
        let on = is_on(&editor.pattern().rows[row], step);
        if !on || was_here == Some(cursor) {
            editor.change_step(cursor, |step| step.on = !on, |step| step.on = !on);
        }
        self.move_cursor(editor.layer, cursor);
    }

    pub(super) fn row_width(&self, row: &PatternRow) -> f32 {
        f32::from(row.settings.step_count) * row.settings.rate.sixteenths() * self.zoom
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
        editor: &PatternEditor<'_, impl SequencerHost>,
        content: Rect,
        viewport: Rect,
        position: Option<PatternPosition>,
    ) {
        let pattern = editor.pattern();
        let cursor = self.cursor[editor.layer].within(pattern);
        for index in visible_rows(pattern, viewport.y_range()) {
            let row = &pattern.rows[index];
            let playing = position.and_then(|position| position.steps[index]);
            let selected = cursor
                .filter(|cursor| cursor.row == index)
                .map(|cursor| cursor.step);
            let full = full_semitones(editor.host, &row.settings);
            self.paint_row(ui, pattern, index, content, viewport, playing, full);
            if let Some(step) = selected {
                let rect = self.step_rect(pattern, content.min, index, step);
                let rect = match &row.steps {
                    RowSteps::Notes(steps) if steps[step].on => {
                        rect.with_max_x(rect.left() + self.note_width(row, steps, step))
                    }
                    _ => rect,
                };
                let stroke = Stroke::new(1.5_f32, theme::cursor(ui.visuals()));
                ui.painter()
                    .rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(
        &self,
        ui: &egui::Ui,
        pattern: &Pattern,
        index: usize,
        content: Rect,
        viewport: Rect,
        playing: Option<u8>,
        full: Option<f32>,
    ) {
        let (painter, visuals) = (ui.painter(), ui.visuals());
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
                theme::step_playing(visuals)
            } else if on_beat {
                theme::step_on_beat(visuals)
            } else {
                theme::step_off_beat(visuals)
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
                        let note = NoteCell {
                            rect,
                            playing,
                            opacity: opacity(step),
                        };
                        self.paint_note(painter, visuals, row, steps, step, note);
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
                        full,
                        before,
                        is_playing: is_playing(step),
                        opacity: opacity(step),
                    };
                    self.paint_value(painter, visuals, value, cell);
                }
            }
        }
    }

    fn paint_note(
        &self,
        painter: &egui::Painter,
        visuals: &egui::Visuals,
        row: &PatternRow,
        steps: &[NoteStep],
        step: usize,
        note: NoteCell,
    ) {
        let NoteCell {
            rect,
            playing,
            opacity,
        } = note;
        let value = &steps[step];
        painter.rect_filled(
            rect,
            3.0,
            theme::note_shade(visuals).gamma_multiply(opacity),
        );
        let sounding = playing.is_some_and(|playing| {
            let playing = usize::from(playing);
            let reached = step + note_steps(steps, step, self.drums);
            (step..reached).contains(&playing)
                && !steps[step + 1..=playing.max(step)]
                    .iter()
                    .any(|later| later.on)
        });
        let color = if sounding {
            theme::note_playing(visuals)
        } else {
            theme::note(visuals)
        };
        let bright = rect.shrink(1.0);
        let height = bright.height() * bar_height(value.velocity);
        let bright = bright.with_min_y(bright.bottom() - height);
        painter.rect_filled(bright, 2.0, color.gamma_multiply(opacity));
        let ink = theme::note_ink(visuals).gamma_multiply(opacity);
        let mut corner = rect.left_bottom() + vec2(4.0, -2.0);
        if value.slide {
            painter.add(slide_mark(corner - vec2(1.0, 7.0), ink));
            corner.x += SLIDE_MARK.x + 2.0;
        }
        if row.settings.rate.sixteenths() * self.zoom >= TEXT_WIDTH {
            let text = self.shown.text(&row.settings, value, self.drums);
            step_text(painter, rect, corner, Align2::LEFT_BOTTOM, text, ink);
        }
    }

    /// A bar from the middle up or down to the value, or a line where the value
    /// before stays.
    fn paint_value(
        &self,
        painter: &egui::Painter,
        visuals: &egui::Visuals,
        step: &ParamStep,
        cell: ParamCell,
    ) {
        let ParamCell {
            rect,
            full,
            before,
            is_playing,
            opacity,
        } = cell;
        let inner = rect.shrink(2.0);
        let y_of = |value: f32| inner.center().y - value * inner.height() / 2.0;
        if step.on {
            painter.rect_filled(
                rect,
                3.0,
                theme::param_shade(visuals).gamma_multiply(opacity),
            );
        }
        let zero = Stroke::new(1.0_f32, theme::param_zero(visuals).gamma_multiply(opacity));
        painter.hline(rect.x_range(), y_of(0.0), zero);
        if !step.on {
            if let Some(value) = before {
                let faded = theme::param(visuals).gamma_multiply(0.6 * opacity);
                let stroke = Stroke::new(2.0_f32, faded);
                painter.hline(rect.x_range(), y_of(value), stroke);
            }
            return;
        }
        let color = if is_playing {
            theme::note_playing(visuals)
        } else {
            theme::param(visuals)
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
            let text = self.shown_param.text(full, step);
            step_text(
                painter,
                rect,
                corner,
                align,
                text,
                theme::grid_text(visuals).gamma_multiply(opacity),
            );
        }
    }

    fn note_width(&self, row: &PatternRow, steps: &[NoteStep], step: usize) -> f32 {
        let steps = &steps[..usize::from(row.settings.step_count)];
        note_steps(steps, step, self.drums) as f32 * row.settings.rate.sixteenths() * self.zoom
            - CELL_GAP
    }

    /// Dragging the end of the loop changes its length.
    fn drag_loop(
        &mut self,
        ui: &egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        ruler: Rect,
        offset: f32,
    ) {
        let response = ui.interact(ruler, ui.id().with("loop_end"), Sense::drag());
        if editor.pattern().keys.run == RunMode::KeyStep {
            self.dragging_loop = false;
            return;
        }
        let length = editor.pattern().repeat.length;
        let end = ruler.left() + f32::from(length) * self.zoom - offset;
        let near = |at: Option<egui::Pos2>| at.is_some_and(|at| (at.x - end).abs() <= LOOP_GRIP);
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.dragging_loop = near(ui.input(|input| input.pointer.press_origin()));
        }
        if self.dragging_loop || near(response.hover_pos()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if self.dragging_loop
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let sixteenth = ((pointer.x - ruler.left() + offset) / self.zoom).round();
            let mut repeat = editor.pattern().repeat;
            repeat.length = sixteenth.clamp(1.0, f32::from(MAX_LOOP_LENGTH)) as u16;
            if repeat.length != length {
                editor.apply(PatternEdit::SetLoop(repeat));
            }
        }
        if !response.dragged() {
            self.dragging_loop = false;
        }
    }

    fn ruler(
        &mut self,
        ui: &egui::Ui,
        editor: &mut PatternEditor<'_, impl SequencerHost>,
        area: Rect,
        offset: f32,
        position: Option<PatternPosition>,
    ) {
        let rect = Rect::from_min_max(
            pos2(area.left() + HEADER_WIDTH, area.top()),
            pos2(area.right(), area.top() + RULER_HEIGHT),
        );
        self.drag_loop(ui, editor, rect, offset);
        let pattern = editor.pattern();
        let painter = ui.painter_at(rect);
        let visuals = ui.visuals();
        let x_of = |sixteenth: f32| rect.left() + sixteenth * self.zoom - offset;
        let end = x_of(f32::from(pattern.repeat.length));
        painter.rect_filled(
            Rect::from_x_y_ranges(x_of(0.0)..=end, rect.y_range()),
            CornerRadius::ZERO,
            theme::step_on_beat(visuals),
        );
        self.bar_lines(&painter, visuals, pattern, rect, offset);
        let loop_end = Stroke::new(2.0_f32, theme::grid_text(visuals));
        painter.vline(end - 1.0, rect.y_range(), loop_end);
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
                pos2(x_of(sixteenth as f32) + 10.0, rect.center().y),
                Align2::LEFT_CENTER,
                format!("{bar}.{beat}"),
                FontId::proportional(12.0),
                theme::grid_faint_text(visuals),
            );
        }
        if pattern.keys.run != RunMode::KeyStep {
            // Triangles that point into the loop, from its start and from the line
            // at its end.
            for (x, inward) in [(x_of(0.0), 1.0), (end - 2.0, -1.0)] {
                let y = rect.center().y;
                let points = vec![
                    pos2(x, y - 6.0),
                    pos2(x + 8.0 * inward, y),
                    pos2(x, y + 6.0),
                ];
                let color = theme::grid_text(visuals);
                painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
            }
        }
        if let Some(position) = position
            && pattern.keys.run != RunMode::KeyStep
        {
            let x = x_of(f32::from(position.sixteenth));
            painter.vline(
                x + 1.5,
                rect.y_range(),
                Stroke::new(3.0_f32, theme::cursor(visuals)),
            );
        }
    }

    /// A line at the start of every bar, and a short one at every other beat
    /// unless they are too narrow.
    fn bar_lines(
        &self,
        painter: &egui::Painter,
        visuals: &egui::Visuals,
        pattern: &Pattern,
        ruler: Rect,
        offset: f32,
    ) {
        let every = if self.zoom * 4.0 >= 8.0 { 4 } else { 16 };
        let last = pattern_sixteenths(pattern) as usize;
        for sixteenth in (0..=last).step_by(every) {
            let x = ruler.left() + sixteenth as f32 * self.zoom - offset;
            let (top, color) = if sixteenth.is_multiple_of(16) {
                (ruler.top(), theme::bar_line(visuals))
            } else {
                (ruler.center().y, theme::beat_line(visuals))
            };
            if ruler.x_range().contains(x) {
                painter.vline(x + 0.5, top..=ruler.bottom(), Stroke::new(1.0_f32, color));
            }
        }
    }
}

/// Where and how a note is drawn.
struct NoteCell {
    rect: Rect,
    /// The step of the row that plays.
    playing: Option<u8>,
    opacity: f32,
}

/// Where and how a step of a parameter row is drawn.
struct ParamCell {
    rect: Rect,
    /// What a full value of the row moves a pitch by.
    full: Option<f32>,
    /// The value that the row holds when the step comes, if it is known.
    before: Option<f32>,
    is_playing: bool,
    opacity: f32,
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

/// What to keep in view while the pattern plays, in sixteenth notes: the place in the
/// loop, or the step of the longest row if that one runs on past the loop.
pub(super) fn followed_sixteenth(pattern: &Pattern, position: PatternPosition) -> f32 {
    let width =
        |row: &PatternRow| f32::from(row.settings.step_count) * row.settings.rate.sixteenths();
    let longest = pattern
        .rows
        .iter()
        .zip(position.steps)
        .max_by(|(a, _), (b, _)| width(a).total_cmp(&width(b)));
    match longest {
        Some((row, Some(step)))
            if !pattern.repeat.restart_rows && width(row) > f32::from(pattern.repeat.length) =>
        {
            f32::from(step) * row.settings.rate.sixteenths()
        }
        _ => f32::from(position.sixteenth),
    }
}

/// The value that a parameter row holds when it comes to its first step again.
/// Only a row that plays forward has one that is known.
pub(super) fn held_at_start(settings: &RowSettings, steps: &[ParamStep]) -> Option<f32> {
    if settings.direction != Direction::Forward {
        return None;
    }
    let last = steps.iter().rev().find(|step| step.on)?;
    Some(last.value.share())
}

pub(super) fn row_height(row: &PatternRow) -> f32 {
    match row.settings.kind {
        RowKind::Note { .. } | RowKind::Gate => NOTE_ROW_HEIGHT,
        RowKind::Param(_) => PARAM_ROW_HEIGHT,
    }
}

/// How far down row `index` starts, or the end of the rows for their number.
pub(super) fn row_top(pattern: &Pattern, index: usize) -> f32 {
    let above = pattern.rows[..index].iter();
    above.map(|row| row_height(row) + ROW_GAP).sum()
}

/// The rows that `range` touches.
pub(super) fn visible_rows(pattern: &Pattern, range: egui::Rangef) -> impl Iterator<Item = usize> {
    (0..pattern.rows.len()).filter(move |&index| {
        range.max >= row_top(pattern, index) && range.min < row_top(pattern, index + 1)
    })
}

/// The items of `size` that `range` touches, out of `count`.
pub(super) fn visible(range: egui::Rangef, size: f32, count: usize) -> Range<usize> {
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
