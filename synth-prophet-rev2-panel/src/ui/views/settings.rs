//! A page of settings: tabs on top, a column of up to four items, a QR code
//! where the page has one, and the Apply button.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, LABEL, PANEL, TEXT},
    },
    views::parameters::Parameters,
    widgets::{
        COLUMNS,
        chrome::bottom_rule,
        column::{Column, LONG_LIST},
        switch::{Toggle, chip},
    },
};

const CODE_TOP: i32 = 62;
const CODE_ROOM: i32 = 148;
const LABEL_Y: i32 = 52;
const QUIET_MODULES: i32 = 2;
const COLUMN_WIDTH: i32 = 80;

#[derive(Clone, Copy, Debug)]
pub struct Settings<'a> {
    pub tabs: &'a [&'a str],
    pub tab: usize,
    pub columns: [Option<Column<'a>>; COLUMNS],
    /// A QR code from this column to the right edge.
    pub qr: Option<(usize, QrCode<'a>)>,
    /// The chip above each value encoder's switch: a button, or Apply.
    pub toggles: [Option<Toggle<'a>>; COLUMNS],
    /// A button waiting to be confirmed.
    pub dialog: Option<Dialog<'a>>,
}

/// What a button asks before it does it.
#[derive(Clone, Copy, Debug)]
pub struct Dialog<'a> {
    /// The button's name: the question's title and its answer.
    pub button: &'a str,
    /// What the player should know first.
    pub question: &'a str,
}

impl Dialog<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        const X: i32 = 36;
        const Y: i32 = 80;
        const WIDTH: i32 = 248;
        const HEIGHT: i32 = 72;
        canvas.fill(X, Y, WIDTH, HEIGHT, PANEL);
        canvas.outline(X, Y, WIDTH, HEIGHT, ACCENT);
        let middle = X + WIDTH / 2;
        let title = format_args!("{}?", self.button);
        canvas.text(Font::Bold, title, middle, Y + 26, Align::Center, TEXT);
        let question = format_args!("{}", self.question);
        canvas.text(Font::Small, question, middle, Y + 50, Align::Center, LABEL);
    }
}

impl Settings<'_> {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        Parameters {
            tabs: self.tabs,
            tab: self.tab,
            columns: [None; COLUMNS],
            toggles: [None; COLUMNS],
            graph: None,
        }
        .draw_tabs(canvas);
        for (index, column) in self.columns.iter().enumerate() {
            if let Some(column) = column {
                column.draw(canvas, index, LONG_LIST);
            }
        }
        if let Some((column, code)) = self.qr {
            code.draw(canvas, column);
        }
        bottom_rule(canvas);
        if let Some(dialog) = &self.dialog {
            dialog.draw(canvas);
            chip(canvas, 0, format_args!("Cancel"), false);
            chip(canvas, 1, format_args!("{}", dialog.button), true);
            return;
        }
        for (index, toggle) in self.toggles.iter().enumerate() {
            if let Some(toggle) = toggle {
                toggle.draw(canvas, index);
            }
        }
    }
}

/// A QR code as the project gives it.
#[derive(Clone, Copy, Debug)]
pub struct QrCode<'a> {
    /// Above the code, like the label of a column.
    pub label: &'a str,
    /// Modules a side; 0 for no code yet.
    pub size: u8,
    /// Row by row, most significant bit first.
    pub modules: &'a [u8],
}

impl QrCode<'_> {
    /// Draws the code, black on white with its quiet zone, centred in the room
    /// from `column` to the right edge.
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, column: usize)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let left = column as i32 * COLUMN_WIDTH;
        let room = 4 * COLUMN_WIDTH - left;
        let size = i32::from(self.size);
        if size == 0 {
            return;
        }
        canvas.text(
            Font::Small,
            format_args!("{}", self.label),
            left + room / 2,
            LABEL_Y,
            Align::Center,
            LABEL,
        );
        let modules = size + 2 * QUIET_MODULES;
        let scale = ((room - 4) / modules).min(CODE_ROOM / modules).max(1);
        let side = modules * scale;
        let x = left + (room - side) / 2;
        let y = CODE_TOP + (CODE_ROOM - side) / 2;
        canvas.fill(x, y, side, side, TEXT);
        let origin = (x + QUIET_MODULES * scale, y + QUIET_MODULES * scale);
        for row in 0..size {
            if !canvas.shows(origin.1 + row * scale, origin.1 + (row + 1) * scale) {
                continue;
            }
            let mut column = 0;
            while column < size {
                if !self.dark(row, column) {
                    column += 1;
                    continue;
                }
                // A run of dark modules is one rectangle.
                let start = column;
                while column < size && self.dark(row, column) {
                    column += 1;
                }
                canvas.fill(
                    origin.0 + start * scale,
                    origin.1 + row * scale,
                    (column - start) * scale,
                    scale,
                    BACKGROUND,
                );
            }
        }
    }

    fn dark(&self, row: i32, column: i32) -> bool {
        let index = (row * i32::from(self.size) + column) as usize;
        self.modules
            .get(index / 8)
            .is_some_and(|byte| byte >> (7 - index % 8) & 1 == 1)
    }
}
