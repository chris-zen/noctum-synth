//! The menu of views, over whichever one is open.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    SCREEN_HEIGHT,
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, LABEL, PANEL, TEXT},
    },
    views::status_bar::STATUS_BAR_HEIGHT,
};

const ITEM_PITCH: i32 = 27;
const ITEM_HEIGHT: i32 = 24;
/// Entries that fit on the screen.
#[cfg(feature = "models")]
pub const PICKS: usize = 6;
/// Above the first item and below the last.
const PADDING: i32 = 10;

#[derive(Clone, Copy, Debug)]
pub struct Menu<'a> {
    /// At most six, which is what fits.
    pub items: &'a [&'a str],
    pub selected: usize,
}

impl Menu<'_> {
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let count = self.items.len() as i32;
        let height = count * ITEM_PITCH - (ITEM_PITCH - ITEM_HEIGHT) + 2 * PADDING;
        // Centred in the room below the status bar.
        let bar = STATUS_BAR_HEIGHT as i32;
        let top = bar + (SCREEN_HEIGHT as i32 - bar - height) / 2;
        canvas.fill(70, top, 180, height, PANEL);
        canvas.outline(70, top, 180, height, LABEL);
        for (n, item) in self.items.iter().enumerate() {
            let y = top + PADDING + ITEM_HEIGHT / 2 + n as i32 * ITEM_PITCH;
            let color = if n == self.selected {
                canvas.fill(80, y - ITEM_HEIGHT / 2, 160, ITEM_HEIGHT, ACCENT);
                BACKGROUND
            } else {
                TEXT
            };
            canvas.text(
                Font::Medium,
                format_args!("{item}"),
                160,
                y,
                Align::Center,
                color,
            );
        }
    }
}
