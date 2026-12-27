//! The list of stored programs.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, LABEL, ON, PANEL, SECOND, TEXT},
    },
    nav::patches::{ConfirmWords, ProgramList},
    widgets::{
        chrome::{bottom_rule, header, scrollbar},
        switch::{chip, value_chip},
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
    pub list: &'a ProgramList,
    /// The bank the filter shows, from 0; `None` for every bank.
    pub bank: Option<usize>,
    /// The rows from [`first_row`] on, at most [`VISIBLE_ROWS`].
    pub rows: &'a [PatchRow<'a>],
    /// The row under the cursor, counted over the whole list.
    pub cursor: usize,
    /// Rows of the whole list.
    pub total: usize,
    /// Whether the program under the cursor can be saved over.
    pub save: bool,
    /// Whether the host stores programs, so that starting again from the init
    /// patch and playing are offered.
    pub actions: bool,
    /// Whether the sequencer runs, for the Play button of an instrument that
    /// has one.
    pub playing: Option<bool>,
    /// The save waiting for an answer.
    pub confirm: Option<Confirm<'a>>,
}

/// The program a save would write over.
#[derive(Clone, Copy, Debug)]
pub struct Confirm<'a> {
    pub bank: &'a str,
    /// From 1.
    pub program: u8,
    /// What is stored there now.
    pub name: &'a str,
}

impl Patches<'_> {
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let bank = self.bank.and_then(|bank| self.list.banks.get(bank));
        let filter = bank.map_or(self.list.all, |bank| bank.filter);
        header(canvas, "PATCHES", Some(format_args!("{filter}")));
        let top = first_row(self.cursor, self.total);
        for (n, row) in self.rows.iter().take(VISIBLE_ROWS).enumerate() {
            let y = FIRST_ROW_Y + n as i32 * ROW_PITCH;
            row.draw(canvas, self.list, y, top + n == self.cursor);
        }

        scrollbar(canvas, top, self.total, VISIBLE_ROWS);

        bottom_rule(canvas);
        if let Some(confirm) = &self.confirm {
            confirm.draw(canvas, &self.list.confirm);
            chip(canvas, 0, format_args!("Cancel"), false);
            chip(canvas, 1, format_args!("Save"), true);
            return;
        }
        // The bank is turned, not pushed: it is not a button.
        value_chip(canvas, 0, format_args!("{filter}"));
        if self.save {
            chip(canvas, 1, format_args!("Save"), false);
        }
        if self.actions {
            chip(canvas, 2, format_args!("Init"), false);
            if let Some(playing) = self.playing {
                let play = if playing { "Stop" } else { "Play" };
                chip(canvas, 3, format_args!("{play}"), playing);
            }
        }
    }
}

impl Confirm<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, words: &ConfirmWords)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        const X: i32 = 36;
        const Y: i32 = 70;
        const WIDTH: i32 = 248;
        const HEIGHT: i32 = 92;
        canvas.fill(X, Y, WIDTH, HEIGHT, PANEL);
        canvas.outline(X, Y, WIDTH, HEIGHT, ACCENT);
        let middle = X + WIDTH / 2;
        let title = format_args!("{}", words.title);
        canvas.text(Font::Bold, title, middle, Y + 18, Align::Center, TEXT);
        let slot = format_args!("{}  {:03}", self.bank, self.program);
        canvas.text(Font::Small, slot, middle, Y + 40, Align::Center, LABEL);
        let name = format_args!("{}", self.name);
        canvas.text(Font::Bold, name, middle, Y + 58, Align::Center, TEXT);
        let with = format_args!("{}", words.detail);
        canvas.text(Font::Small, with, middle, Y + 78, Align::Center, SECOND);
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
    /// The mark of its bank.
    pub bank: &'a str,
    /// From 1.
    pub program: u8,
    pub name: &'a str,
    /// Set on the program that plays.
    pub mark: Option<Mark>,
}

impl PatchRow<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, list: &ProgramList, y: i32, selected: bool)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        if selected {
            canvas.fill(0, y - 8, 312, 16, ACCENT);
        }
        let color = |plain| if selected { BACKGROUND } else { plain };
        let bank = format_args!("{}", self.bank);
        canvas.text(Font::Small, bank, 8, y, Align::Left, color(LABEL));
        let program = format_args!("{:03}", self.program);
        canvas.text(
            Font::Small,
            program,
            list.number_x,
            y,
            Align::Left,
            color(LABEL),
        );
        let name = format_args!("{}", self.name);
        canvas.text(Font::Bold, name, list.name_x, y, Align::Left, color(TEXT));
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
    use crate::views::patches::first_row;

    #[test]
    fn the_list_scrolls_with_four_rows_above_the_cursor() {
        assert_eq!(first_row(2, 128), 0);
        assert_eq!(first_row(40, 128), 36);
        assert_eq!(first_row(127, 128), 118);
        assert_eq!(first_row(3, 5), 0);
    }
}
