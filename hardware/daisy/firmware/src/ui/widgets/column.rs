//! The column above one value encoder: its label and a knob, list or shape.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, DIM, LABEL, TEXT},
        waveform::Waveform,
    },
    widgets::COLUMN_WIDTH,
};

/// Entries of a list above a graph or a sequence.
pub(crate) const SHORT_LIST: usize = 5;
/// Entries of a list that has the whole height.
pub(crate) const LONG_LIST: usize = 9;

const LABEL_Y: i32 = 52;
const KNOB_Y: i32 = 104;
const KNOB_RADIUS: i32 = 27;
const KNOB_THICKNESS: i32 = 3;
/// Degrees clockwise from 3 o'clock: the knob sweeps from 7:30 to 4:30.
const KNOB_START: f32 = 135.0;
const KNOB_SWEEP: f32 = 270.0;
const KNOB_MIDDLE: f32 = KNOB_START + KNOB_SWEEP / 2.0;
const VALUE_Y: i32 = 135;
const LIST_Y: i32 = 72;
const LIST_PITCH: i32 = 16;

/// The first entry shown of a list of `count` in `rows` rows: the selection
/// stays in the middle, with no blank rows at the ends.
pub(crate) fn list_top(selected: usize, count: usize, rows: usize) -> usize {
    selected
        .saturating_sub(rows / 2)
        .min(count.saturating_sub(rows))
}

/// What one value encoder changes.
#[derive(Clone, Copy, Debug)]
pub struct Column<'a> {
    pub label: &'a str,
    pub widget: Widget<'a>,
}

impl Column<'_> {
    /// Draws the column of encoder `index`. A list shows up to `rows` entries.
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>, index: usize, rows: usize)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let x = index as i32 * COLUMN_WIDTH + COLUMN_WIDTH / 2;
        canvas.text(
            Font::Small,
            format_args!("{}", self.label),
            x,
            LABEL_Y,
            Align::Center,
            LABEL,
        );
        match self.widget {
            Widget::Knob {
                value,
                bipolar,
                text,
            } => {
                knob(canvas, x, value, bipolar);
                value_text(canvas, x, text);
            }
            Widget::List { options, selected } => list(canvas, x, options, selected, rows),
            Widget::Shape {
                wave,
                name,
                selected,
                count,
            } => {
                wave.draw(canvas, x - 26, 88, 52, 30, 0.5, ACCENT);
                value_text(canvas, x, name);
                for n in 0..count {
                    let dot = x - count as i32 * 4 + n as i32 * 8 + 2;
                    let color = if n == selected { ACCENT } else { DIM };
                    canvas.fill(dot, 148, 4, 4, color);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Widget<'a> {
    /// An arc from 0 to 1. A bipolar one fills from the middle.
    Knob {
        value: f32,
        bipolar: bool,
        text: &'a str,
    },
    List {
        options: &'a [&'a str],
        selected: usize,
    },
    /// A waveform picked from `count` of them.
    Shape {
        wave: Waveform,
        name: &'a str,
        selected: usize,
        count: usize,
    },
}

fn knob<D>(canvas: &mut Canvas<'_, D>, x: i32, value: f32, bipolar: bool)
where
    D: DrawTarget<Color = Rgb565>,
{
    let center = Point::new(x, KNOB_Y);
    let angle = KNOB_START + value.clamp(0.0, 1.0) * KNOB_SWEEP;
    let mut arc = |from, to, color| {
        canvas.arc(center, KNOB_RADIUS, KNOB_THICKNESS, from, to, color);
    };
    arc(KNOB_START, KNOB_START + KNOB_SWEEP, DIM);
    if bipolar {
        arc(angle.min(KNOB_MIDDLE), angle.max(KNOB_MIDDLE), ACCENT);
    } else if value > 0.0 {
        arc(KNOB_START, angle, ACCENT);
    }
    canvas.pointer(center, 14, 23, angle, TEXT);
}

fn value_text<D>(canvas: &mut Canvas<'_, D>, x: i32, text: &str)
where
    D: DrawTarget<Color = Rgb565>,
{
    canvas.text(
        Font::Medium,
        format_args!("{text}"),
        x,
        VALUE_Y,
        Align::Center,
        TEXT,
    );
}

fn list<D>(canvas: &mut Canvas<'_, D>, x: i32, options: &[&str], selected: usize, rows: usize)
where
    D: DrawTarget<Color = Rgb565>,
{
    let top = list_top(selected, options.len(), rows);
    for (n, option) in options.iter().skip(top).take(rows).enumerate() {
        let y = LIST_Y + n as i32 * LIST_PITCH;
        let (font, color) = if top + n == selected {
            canvas.fill(x - 38, y - 7, 76, 15, ACCENT);
            (Font::Bold, BACKGROUND)
        } else {
            (Font::Small, LABEL)
        };
        canvas.text(font, format_args!("{option}"), x, y, Align::Center, color);
    }
}
