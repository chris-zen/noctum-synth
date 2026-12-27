//! The column above one value encoder: its label and a knob, list or shape.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

#[cfg(feature = "models")]
use crate::draw::theme::SECOND;
use crate::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, DIM, LABEL, TEXT},
        waveform::Waveform,
    },
    widgets::COLUMN_WIDTH,
};

/// Entries of a list above a graph or a sequence.
pub const SHORT_LIST: usize = 5;
/// Entries of a list that has the whole height.
pub const LONG_LIST: usize = 9;

const LABEL_Y: i32 = 52;
const KNOB_Y: i32 = 92;
const KNOB_RADIUS: i32 = 27;
const KNOB_THICKNESS: i32 = 3;
/// Degrees clockwise from 3 o'clock: the knob sweeps from 7:30 to 4:30.
const KNOB_START: f32 = 135.0;
const KNOB_SWEEP: f32 = 270.0;
const KNOB_MIDDLE: f32 = KNOB_START + KNOB_SWEEP / 2.0;
const VALUE_Y: i32 = 128;
/// The arc outside a knob that shows how far routes take it.
#[cfg(feature = "models")]
const REACH_RADIUS: i32 = 31;
#[cfg(feature = "models")]
const REACH_THICKNESS: i32 = 2;
/// The widest big value that a column holds; a wider one is written smaller.
#[cfg(feature = "models")]
const BIG_ROOM: i32 = 76;
#[cfg(feature = "settings")]
const WORDS_Y: i32 = 128;
const BIG_Y: i32 = 80;
const LIST_Y: i32 = 72;
const LIST_PITCH: i32 = 16;

/// The first entry shown of a list of `count` in `rows` rows: the selection
/// stays in the middle, with no blank rows at the ends.
pub fn list_top(selected: usize, count: usize, rows: usize) -> usize {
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
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>, index: usize, rows: usize)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        // A wide text centres its label over the columns it covers.
        #[cfg(feature = "settings")]
        let span = match self.widget {
            Widget::Text { span, .. } => i32::from(span).max(1),
            _ => 1,
        };
        #[cfg(not(feature = "settings"))]
        let span = 1;
        let x = index as i32 * COLUMN_WIDTH + span * COLUMN_WIDTH / 2;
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
            #[cfg(feature = "models")]
            Widget::Modulated {
                value,
                from,
                to,
                text,
            } => {
                knob(canvas, x, value, false);
                reach(canvas, x, from, to);
                value_text(canvas, x, text);
            }
            Widget::List { options, selected } => list(canvas, x, options, selected, None, rows),
            #[cfg(feature = "settings")]
            Widget::Choice {
                options,
                selected,
                active,
            } => list(canvas, x, options, selected, active, rows),
            #[cfg(feature = "settings")]
            Widget::Text { text, .. } => words(canvas, x, text),
            Widget::Value {
                text,
                selected,
                count,
            } => big_value(canvas, x, Font::Large, text, selected, count),
            #[cfg(feature = "models")]
            Widget::FittedValue {
                text,
                selected,
                count,
            } => big_value(canvas, x, fitting(text), text, selected, count),
            Widget::Shape {
                wave,
                name,
                selected,
                count,
            } => {
                wave.draw(canvas, x - 26, KNOB_Y - 15, 52, 30, 0.5, ACCENT);
                value_text(canvas, x, name);
                for n in 0..count {
                    let dot = x - count as i32 * 4 + n as i32 * 8 + 2;
                    let color = if n == selected { ACCENT } else { DIM };
                    canvas.fill(dot, 144, 4, 4, color);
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
    /// A knob that routes move, between `from` and `to` of its travel, which a
    /// thin outer arc shows.
    #[cfg(feature = "models")]
    Modulated {
        value: f32,
        from: f32,
        to: f32,
        text: &'a str,
    },
    List {
        options: &'a [&'a str],
        selected: usize,
    },
    /// A list like [`Widget::List`] where one entry, `active`, is the one in use,
    /// which is not always the one under the cursor.
    #[cfg(feature = "settings")]
    Choice {
        options: &'a [&'a str],
        selected: usize,
        active: Option<usize>,
    },
    /// Lines of words, split by `\n`, centred over `span` columns; see
    /// [`ItemKind::Info`](crate::settings::ItemKind::Info).
    #[cfg(feature = "settings")]
    Text { text: &'a str, span: u8 },
    /// One value in big letters, the `selected` of `count`.
    Value {
        text: &'a str,
        selected: usize,
        count: usize,
    },
    /// Like [`Widget::Value`], in smaller letters when the text is too wide for
    /// its column.
    #[cfg(feature = "models")]
    FittedValue {
        text: &'a str,
        selected: usize,
        count: usize,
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

#[cfg(feature = "models")]
fn reach<D>(canvas: &mut Canvas<'_, D>, x: i32, from: f32, to: f32)
where
    D: DrawTarget<Color = Rgb565>,
{
    let angle = |value: f32| KNOB_START + value.clamp(0.0, 1.0) * KNOB_SWEEP;
    canvas.arc(
        Point::new(x, KNOB_Y),
        REACH_RADIUS,
        REACH_THICKNESS,
        angle(from),
        angle(to),
        SECOND,
    );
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

fn list<D>(
    canvas: &mut Canvas<'_, D>,
    x: i32,
    options: &[&str],
    selected: usize,
    active: Option<usize>,
    rows: usize,
) where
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
        if active == Some(top + n) {
            // The one in use, beside its name.
            let mark = if top + n == selected {
                BACKGROUND
            } else {
                ACCENT
            };
            canvas.fill(x - 39, y - 2, 3, 4, mark);
        }
    }
}

/// The value of a choice alone and big, with its place among the others as a
/// row of squares under it, one for each, if there are more than two.
fn big_value<D>(
    canvas: &mut Canvas<'_, D>,
    x: i32,
    font: Font,
    text: &str,
    selected: usize,
    count: usize,
) where
    D: DrawTarget<Color = Rgb565>,
{
    // As the squares of a shape, closer together when there are many.
    const ROOM: i32 = 72;
    const SQUARES_Y: i32 = 104;
    canvas.text(font, format_args!("{text}"), x, BIG_Y, Align::Center, TEXT);
    if count > 2 {
        let pitch = (ROOM / count as i32).clamp(4, 8);
        let side = if pitch <= 4 { 3 } else { pitch / 2 };
        let left = x - count as i32 * pitch / 2 + (pitch - side) / 2;
        for n in 0..count {
            let color = if n == selected { ACCENT } else { DIM };
            canvas.fill(left + n as i32 * pitch, SQUARES_Y, side, side, color);
        }
    }
}

/// The biggest of the fonts that `text` fits a column in.
#[cfg(feature = "models")]
fn fitting(text: &str) -> Font {
    [Font::Large, Font::Medium]
        .into_iter()
        .find(|font| font.width(format_args!("{text}")) <= BIG_ROOM)
        .unwrap_or(Font::Bold)
}

/// Lines of words one above the other, around the middle of the column area.
/// A line that starts with `*` is the value to read: bold and bright.
#[cfg(feature = "settings")]
fn words<D>(canvas: &mut Canvas<'_, D>, x: i32, text: &str)
where
    D: DrawTarget<Color = Rgb565>,
{
    const PITCH: i32 = 18;
    let count = text.split('\n').take(crate::settings::TEXT_LINES).count() as i32;
    // Below the label, around the middle of the room under it.
    let top = WORDS_Y - (count - 1) * PITCH / 2;
    for (line, content) in text
        .split('\n')
        .take(crate::settings::TEXT_LINES)
        .enumerate()
    {
        let y = top + line as i32 * PITCH;
        match content.strip_prefix('*') {
            Some(value) => canvas.text(
                Font::Bold,
                format_args!("{value}"),
                x,
                y,
                Align::Center,
                TEXT,
            ),
            None => canvas.text(
                Font::Small,
                format_args!("{content}"),
                x,
                y,
                Align::Center,
                LABEL,
            ),
        }
    }
}
