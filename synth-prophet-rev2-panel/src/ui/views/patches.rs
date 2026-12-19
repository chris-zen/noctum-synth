//! The list of stored programs.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, LABEL, ON, SECOND, TEXT},
    },
    widgets::{
        chrome::{bottom_rule, header, scrollbar},
        switch::chip,
    },
};

/// Rows of the list.
pub const VISIBLE_ROWS: usize = 10;
/// Rows above the cursor while the list scrolls.
const ROWS_ABOVE_CURSOR: usize = 4;
const FIRST_ROW_Y: i32 = 49;
const ROW_PITCH: i32 = 17;

/// The first row shown of a list of `total` with the cursor on row `cursor`.
pub fn first_row(cursor: usize, total: usize) -> usize {
    cursor
        .saturating_sub(ROWS_ABOVE_CURSOR)
        .min(total.saturating_sub(VISIBLE_ROWS))
}

#[derive(Clone, Copy, Debug)]
pub struct Patches<'a> {
    /// The bank filter, from 1; `None` shows every bank.
    pub bank: Option<u8>,
    /// The rows from [`first_row`] on, at most [`VISIBLE_ROWS`].
    pub rows: &'a [PatchRow<'a>],
    /// The row under the cursor, counted over the whole list.
    pub cursor: usize,
    /// Rows of the whole list.
    pub total: usize,
}

impl Patches<'_> {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        match self.bank {
            Some(bank) => header(canvas, "PATCHES", Some(format_args!("Bank {bank}"))),
            None => header(canvas, "PATCHES", Some(format_args!("Bank All"))),
        }
        let top = first_row(self.cursor, self.total);
        for (n, row) in self.rows.iter().take(VISIBLE_ROWS).enumerate() {
            let y = FIRST_ROW_Y + n as i32 * ROW_PITCH;
            row.draw(canvas, y, top + n == self.cursor);
        }

        scrollbar(canvas, top, self.total, VISIBLE_ROWS);

        bottom_rule(canvas);
        match self.bank {
            Some(bank) => chip(canvas, 0, format_args!("Bank: {bank}"), false),
            None => chip(canvas, 0, format_args!("Bank: All"), false),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
    /// As stored.
    Loaded,
    /// Changed since it was loaded.
    Edited,
}

#[derive(Clone, Copy, Debug)]
pub struct PatchRow<'a> {
    /// From 1.
    pub bank: u8,
    /// From 1.
    pub program: u8,
    pub name: &'a str,
    /// Set on the program that plays.
    pub mark: Option<Mark>,
}

impl PatchRow<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, y: i32, selected: bool)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        if selected {
            canvas.fill(0, y - 8, 312, 16, ACCENT);
        }
        let color = |plain| if selected { BACKGROUND } else { plain };
        let bank = format_args!("{:02}", self.bank);
        canvas.text(Font::Small, bank, 8, y, Align::Left, color(LABEL));
        let program = format_args!("{:03}", self.program);
        canvas.text(Font::Small, program, 28, y, Align::Left, color(LABEL));
        let name = format_args!("{}", self.name);
        canvas.text(Font::Bold, name, 56, y, Align::Left, color(TEXT));
        if let Some(mark) = self.mark {
            let (word, own) = match mark {
                Mark::Loaded => ("LOADED", ON),
                Mark::Edited => ("EDITED", SECOND),
            };
            let word = format_args!("{word}");
            canvas.text(Font::Small, word, 306, y, Align::Right, color(own));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::views::patches::first_row;

    #[test]
    fn the_list_scrolls_with_four_rows_above_the_cursor() {
        assert_eq!(first_row(2, 128), 0);
        assert_eq!(first_row(40, 128), 36);
        assert_eq!(first_row(127, 128), 118);
        assert_eq!(first_row(3, 5), 0);
    }
}
