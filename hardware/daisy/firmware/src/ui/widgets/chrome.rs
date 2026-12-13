//! The title of a view and the two rules that bound the space of its columns.

use core::fmt::Arguments;

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    SCREEN_WIDTH,
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, DIM, TEXT},
    },
};

/// Rows of the two rules that bound the space of the columns.
const TOP_RULE_Y: i32 = 39;
const BOTTOM_RULE_Y: i32 = 212;

/// The title of a view without tabs.
pub(crate) fn header<D>(canvas: &mut Canvas<'_, D>, title: &str, note: Option<Arguments>)
where
    D: DrawTarget<Color = Rgb565>,
{
    canvas.text(
        Font::Bold,
        format_args!("{title}"),
        6,
        30,
        Align::Left,
        TEXT,
    );
    if let Some(note) = note {
        canvas.text(Font::Bold, note, 314, 30, Align::Right, ACCENT);
    }
    top_rule(canvas);
}

pub(crate) fn top_rule<D>(canvas: &mut Canvas<'_, D>)
where
    D: DrawTarget<Color = Rgb565>,
{
    canvas.fill(0, TOP_RULE_Y, SCREEN_WIDTH as i32, 1, DIM);
}

pub(crate) fn bottom_rule<D>(canvas: &mut Canvas<'_, D>)
where
    D: DrawTarget<Color = Rgb565>,
{
    canvas.fill(0, BOTTOM_RULE_Y, SCREEN_WIDTH as i32, 1, DIM);
}
