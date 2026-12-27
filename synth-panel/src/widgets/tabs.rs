//! The names of the pages across the top, with the open one lit.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, LABEL, TEXT},
    },
    widgets::chrome::top_rule,
};

/// Widest run of tabs shown at once.
const TAB_ROOM: i32 = 300;
const TAB_PADDING: i32 = 6;
const TAB_TOP: i32 = 21;
const TAB_HEIGHT: i32 = 17;
const TAB_TEXT_Y: i32 = 30;

#[derive(Clone, Copy, Debug)]
pub struct Tabs<'a> {
    pub names: &'a [&'a str],
    pub open: usize,
}

impl Tabs<'_> {
    /// Draws the tabs around the open one, with an arrow where there are more.
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        top_rule(canvas);
        if !canvas.shows(TAB_TOP, TAB_TOP + TAB_HEIGHT) {
            return;
        }
        let first = self.first_tab();
        let end = self.end_of_run(first);
        let mut x = 10;
        for (index, name) in self.names.iter().enumerate().take(end).skip(first) {
            let width = tab_width(name);
            let color = if index == self.open {
                canvas.fill(x, TAB_TOP, width, TAB_HEIGHT, ACCENT);
                BACKGROUND
            } else {
                LABEL
            };
            canvas.text(
                Font::Bold,
                format_args!("{name}"),
                x + TAB_PADDING,
                TAB_TEXT_Y,
                Align::Left,
                color,
            );
            x += width;
        }
        let mut arrow = |mark: &str, x| {
            canvas.text(
                Font::Bold,
                format_args!("{mark}"),
                x,
                TAB_TEXT_Y,
                Align::Left,
                TEXT,
            );
        };
        if first > 0 {
            arrow("<", 2);
        }
        if end < self.names.len() {
            arrow(">", 313);
        }
    }

    /// The leftmost tab shown: two before the open one, or earlier where the
    /// last tabs leave room.
    fn first_tab(&self) -> usize {
        let count = self.names.len();
        let mut first = self.open.saturating_sub(2);
        while first > 0 {
            let end = self.end_of_run(first - 1);
            if end < count || end <= self.open {
                break;
            }
            first -= 1;
        }
        first
    }

    /// One past the last tab that fits from `first` on.
    fn end_of_run(&self, first: usize) -> usize {
        let mut width = 0;
        first
            + self
                .names
                .iter()
                .skip(first)
                .take_while(|name| {
                    width += tab_width(name);
                    width <= TAB_ROOM
                })
                .count()
    }
}

/// With the room at both sides.
fn tab_width(name: &str) -> i32 {
    Font::Bold.width(format_args!("{name}")) + 2 * TAB_PADDING
}
