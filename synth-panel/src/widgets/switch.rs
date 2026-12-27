//! The box at the bottom of the screen for the push of one value encoder.

use core::fmt::Arguments;

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, DIM, LABEL, TEXT},
    },
    widgets::{COLUMN_WIDTH, COLUMNS},
};

const CHIP_Y: i32 = 219;

/// What pushing one value encoder flips.
#[derive(Clone, Copy, Debug)]
pub struct Toggle<'a> {
    pub label: &'a str,
    pub on: bool,
}

impl Toggle<'_> {
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>, index: usize)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        chip(canvas, index, format_args!("{}", self.label), self.on);
    }
}

/// The box of every value encoder that has one.
pub fn toggles<D>(canvas: &mut Canvas<'_, D>, toggles: &[Option<Toggle<'_>>; COLUMNS])
where
    D: DrawTarget<Color = Rgb565>,
{
    for (index, toggle) in toggles.iter().enumerate() {
        if let Some(toggle) = toggle {
            toggle.draw(canvas, index);
        }
    }
}

/// The words above encoder `index` for something its turning changes, with
/// no box: only what a push does is drawn as a button.
pub fn value_chip<D>(canvas: &mut Canvas<'_, D>, index: usize, label: Arguments)
where
    D: DrawTarget<Color = Rgb565>,
{
    let x = index as i32 * COLUMN_WIDTH + 4;
    canvas.text(
        Font::Bold,
        format_args!("< {label} >"),
        x + 36,
        CHIP_Y + 9,
        Align::Center,
        TEXT,
    );
}

/// The box above encoder `index` at the bottom of the screen.
pub fn chip<D>(canvas: &mut Canvas<'_, D>, index: usize, label: Arguments, on: bool)
where
    D: DrawTarget<Color = Rgb565>,
{
    let x = index as i32 * COLUMN_WIDTH + 4;
    let text_color = if on {
        canvas.fill(x, CHIP_Y, 72, 18, ACCENT);
        BACKGROUND
    } else {
        canvas.outline(x, CHIP_Y, 72, 18, DIM);
        LABEL
    };
    canvas.text(
        Font::Bold,
        label,
        x + 36,
        CHIP_Y + 9,
        Align::Center,
        text_color,
    );
}
