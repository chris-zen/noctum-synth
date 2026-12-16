//! The two layers: how they combine, which one is edited, where they split.

use core::fmt::{self, Display, Formatter};

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, DIM, LABEL, SECOND, TEXT},
    },
    widgets::{
        chrome::{bottom_rule, header},
        column::{Column, SHORT_LIST, Widget},
    },
};

/// The highest split note: C8, ten octaves above the lowest.
pub const LAST_SPLIT_NOTE: u8 = 120;

const STRIP_X: i32 = 8;
const STRIP_WIDTH: i32 = 304;
const STRIP_END: i32 = STRIP_X + STRIP_WIDTH;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayerMode {
    Normal,
    Stack,
    Split,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayerSide {
    A,
    B,
}

#[derive(Clone, Copy, Debug)]
pub struct Layers {
    pub mode: LayerMode,
    pub edit: LayerSide,
    /// The first note of layer B in [`LayerMode::Split`], as a MIDI number.
    pub split: u8,
}

impl Layers {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        header(canvas, "LAYERS", None);
        let columns: [(&str, &[&str], usize); 2] = [
            ("Mode", &["Normal", "Stack", "Split"], self.mode as usize),
            ("Edit", &["A", "B"], self.edit as usize),
        ];
        for (index, (label, options, selected)) in columns.into_iter().enumerate() {
            let widget = Widget::List { options, selected };
            Column { label, widget }.draw(canvas, index, SHORT_LIST);
        }

        let split_color = if self.mode == LayerMode::Split {
            TEXT
        } else {
            DIM
        };
        let title = format_args!("Split");
        canvas.text(Font::Small, title, 200, 52, Align::Center, LABEL);
        let note = NoteName(self.split);
        canvas.text(
            Font::Large,
            format_args!("{note}"),
            200,
            104,
            Align::Center,
            split_color,
        );

        self.draw_strip(canvas);
        bottom_rule(canvas);
    }

    /// A keyboard from C-2 to C8 showing which layer plays where.
    fn draw_strip<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let zone = |canvas: &mut Canvas<'_, D>, name, x: i32, y, width: i32, height, color| {
            canvas.fill(x, y, width, height, color);
            // Too narrow a zone has no room for its name.
            if width > 22 {
                canvas.text(
                    Font::Bold,
                    format_args!("{name}"),
                    x + width / 2,
                    y + height / 2,
                    Align::Center,
                    BACKGROUND,
                );
            }
        };
        match self.mode {
            LayerMode::Normal => {
                let (name, color) = match self.edit {
                    LayerSide::A => ("A", ACCENT),
                    LayerSide::B => ("B", SECOND),
                };
                zone(canvas, name, STRIP_X, 172, STRIP_WIDTH, 14, color);
            }
            LayerMode::Stack => {
                zone(canvas, "A", STRIP_X, 166, STRIP_WIDTH, 12, ACCENT);
                zone(canvas, "B", STRIP_X, 181, STRIP_WIDTH, 12, SECOND);
            }
            LayerMode::Split => {
                let at = note_x(self.split);
                zone(canvas, "A", STRIP_X, 172, at - STRIP_X, 14, ACCENT);
                zone(canvas, "B", at, 172, STRIP_END - at, 14, SECOND);
                canvas.fill(at, 166, 1, 26, TEXT);
            }
        }
        for note in (0..=LAST_SPLIT_NOTE).step_by(24) {
            let x = note_x(note);
            // The last mark stays inside the strip.
            let mark = x - i32::from(note == LAST_SPLIT_NOTE);
            canvas.fill(mark, 195, 1, 4, LABEL);
            canvas.text(
                Font::Small,
                format_args!("{}", NoteName(note)),
                x.clamp(16, 304),
                206,
                Align::Center,
                LABEL,
            );
        }
    }
}

/// A MIDI note number written with C3 as middle C.
struct NoteName(u8);

impl Display for NoteName {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        let name = NAMES[usize::from(self.0 % 12)];
        write!(f, "{name}{}", i16::from(self.0 / 12) - 2)
    }
}

fn note_x(note: u8) -> i32 {
    let span = i32::from(LAST_SPLIT_NOTE);
    STRIP_X + (2 * i32::from(note) * STRIP_WIDTH + span) / (2 * span)
}
