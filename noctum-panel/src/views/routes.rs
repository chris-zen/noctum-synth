//! A list of modulation routes: from where to where, and how much.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    draw::{
        canvas::{Align, Canvas, Font},
        math::round,
        theme::{ACCENT, BACKGROUND, DIM, LABEL, TEXT},
    },
    widgets::{
        COLUMNS,
        chrome::{bottom_rule, header, scrollbar},
        switch::{Toggle, toggles},
    },
};

/// Rows of the list.
pub const VISIBLE_ROUTES: usize = 10;
const HEADING_Y: i32 = 50;
const FIRST_ROW_Y: i32 = 64;
const ROW_PITCH: i32 = 15;
/// Room for the rule between the free slots and the fixed sources.
const DIVIDER_GAP: i32 = 4;
const SOURCE_X: i32 = 20;
const DESTINATION_X: i32 = 90;
/// The right edge of the amounts.
const AMOUNT_X: i32 = 222;
/// The middle of the bars, and how far a full amount reaches from it.
const BAR_X: i32 = 272;
const BAR_REACH: i32 = 32;

/// Room for the rows of one screen.
pub type RouteRows<'a> = [RouteRow<'a>; VISIBLE_ROUTES];

pub const NO_ROUTES: RouteRows<'static> = [RouteRow {
    number: None,
    source: "",
    destination: "",
    amount: 0.0,
    text: "",
    enabled: false,
}; VISIBLE_ROUTES];

#[derive(Clone, Copy, Debug)]
pub struct Routes<'a> {
    pub title: &'a str,
    /// The rows from `top` on, at most [`VISIBLE_ROUTES`].
    pub rows: &'a [RouteRow<'a>],
    pub top: usize,
    /// The row under the cursor, counted over the whole list.
    pub cursor: usize,
    /// Rows of the whole list.
    pub total: usize,
    /// What the pushes do to the route under the cursor.
    pub toggles: [Option<Toggle<'a>>; COLUMNS],
}

impl Routes<'_> {
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        header(canvas, self.title, None);
        let heading = |canvas: &mut Canvas<'_, D>, name, x, align| {
            let name = format_args!("{name}");
            canvas.text(Font::Small, name, x, HEADING_Y, align, LABEL);
        };
        heading(canvas, "SOURCE", SOURCE_X, Align::Left);
        heading(canvas, "DESTINATION", DESTINATION_X, Align::Left);
        heading(canvas, "AMOUNT", AMOUNT_X, Align::Right);

        let mut y = FIRST_ROW_Y;
        let mut numbered = false;
        for (n, row) in self.rows.iter().take(VISIBLE_ROUTES).enumerate() {
            if numbered && row.number.is_none() {
                y += DIVIDER_GAP;
                canvas.fill(6, y - 10, 300, 1, DIM);
            }
            numbered = row.number.is_some();
            row.draw(canvas, y, self.top + n == self.cursor);
            y += ROW_PITCH;
        }
        // A list that fits has nothing to scroll.
        if self.total > VISIBLE_ROUTES {
            scrollbar(canvas, self.top, self.total, VISIBLE_ROUTES);
        }

        bottom_rule(canvas);
        toggles(canvas, &self.toggles);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RouteRow<'a> {
    /// The free slot, from 1; `None` for a fixed source.
    pub number: Option<u8>,
    pub source: &'a str,
    pub destination: &'a str,
    /// -1 to 1.
    pub amount: f32,
    /// The amount in words.
    pub text: &'a str,
    pub enabled: bool,
}

impl RouteRow<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, y: i32, selected: bool)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        if selected {
            canvas.fill(0, y - 7, 312, ROW_PITCH, ACCENT);
        }
        let color = |plain| if selected { BACKGROUND } else { plain };
        // A route that is off is dimmed.
        let words = color(if self.enabled { TEXT } else { LABEL });
        if let Some(number) = self.number {
            let number = format_args!("{number}");
            canvas.text(Font::Small, number, 14, y, Align::Right, color(LABEL));
        }
        let source = format_args!("{}", self.source);
        canvas.text(Font::Bold, source, SOURCE_X, y, Align::Left, words);
        let destination = format_args!("{}", self.destination);
        canvas.text(
            Font::Bold,
            destination,
            DESTINATION_X,
            y,
            Align::Left,
            words,
        );
        let amount = format_args!("{}", self.text);
        canvas.text(Font::Bold, amount, AMOUNT_X, y, Align::Right, words);

        let reach = round(self.amount * BAR_REACH as f32);
        if reach != 0 {
            let bar = color(if self.enabled { ACCENT } else { DIM });
            let left = BAR_X + reach.min(0) + i32::from(reach > 0);
            canvas.fill(left, y - 3, reach.abs(), 6, bar);
            canvas.fill(BAR_X, y - 5, 1, 11, color(DIM));
        }
    }
}
