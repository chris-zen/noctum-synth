//! The menu of views, over whichever one is open.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::draw::{
    canvas::{Align, Canvas, Font},
    theme::{ACCENT, BACKGROUND, LABEL, PANEL, TEXT},
};

const TOP: i32 = 58;
const ITEM_PITCH: i32 = 27;

#[derive(Clone, Copy, Debug)]
pub struct Menu<'a> {
    /// At most six.
    pub items: &'a [&'a str],
    pub selected: usize,
}

impl Menu<'_> {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let height = 34 + self.items.len() as i32 * ITEM_PITCH;
        canvas.fill(70, TOP, 180, height, PANEL);
        canvas.outline(70, TOP, 180, height, LABEL);
        canvas.text(
            Font::Bold,
            format_args!("VIEW"),
            160,
            72,
            Align::Center,
            LABEL,
        );
        for (n, item) in self.items.iter().enumerate() {
            let y = 96 + n as i32 * ITEM_PITCH;
            let color = if n == self.selected {
                canvas.fill(80, y - 12, 160, 24, ACCENT);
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
