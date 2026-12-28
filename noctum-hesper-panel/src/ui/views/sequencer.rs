//! The sequencer: the selected pattern, as the notes of its steps or as bars.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, DIM, LABEL, SECOND, TEXT},
    },
    pattern::{LANES, MAX_STEP_VALUE},
    widgets::{
        COLUMNS,
        chrome::{bottom_rule, top_rule},
        column::{Column, SHORT_LIST},
        switch::Toggle,
    },
};

/// One per track.
const TRACKS: [Rgb565; 4] = [
    ACCENT,
    SECOND,
    Rgb565::new(11, 42, 31),
    Rgb565::new(31, 30, 22),
];
/// A step that does not play.
const UNUSED: Rgb565 = Rgb565::new(5, 9, 5);
/// Behind the steps of the polyphonic sequencer.
const GRID: Rgb565 = Rgb565::new(2, 6, 3);

/// The steps on the screen at once.
pub const STEP_COUNT: usize = 16;

/// The lowest note the grid shows, and the notes it spans.
const GRID_LOW_NOTE: u8 = 36;
const GRID_NOTES: u8 = 48;

#[derive(Clone, Copy, Debug)]
pub struct Sequencer<'a> {
    pub columns: [Column<'a>; COLUMNS],
    pub shown: Shown<'a>,
    pub playing: bool,
}

impl Sequencer<'_> {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        self.draw_title(canvas);
        for (index, column) in self.columns.iter().enumerate() {
            column.draw(canvas, index, SHORT_LIST);
        }
        match self.shown {
            Shown::Notes {
                notes,
                length,
                position,
            } => draw_grid(canvas, &notes, length, position),
            Shown::Lanes(lanes) => {
                for (index, lane) in lanes.iter().enumerate() {
                    if let Some(lane) = lane {
                        lane.draw(canvas, index);
                    }
                }
            }
        }
        let label = if self.playing { "Stop" } else { "Play" };
        Toggle {
            label,
            on: self.playing,
        }
        .draw(canvas, 2);
        bottom_rule(canvas);
    }

    fn draw_title<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        top_rule(canvas);
        let title = format_args!("SEQ");
        let width = Font::Bold.width(title) + 12;
        canvas.fill(10, 21, width, 17, ACCENT);
        canvas.text(Font::Bold, title, 16, 30, Align::Left, BACKGROUND);
        if self.playing {
            canvas.text(
                Font::Bold,
                format_args!("PLAYING"),
                314,
                30,
                Align::Right,
                ACCENT,
            );
        }
    }
}

/// Sixteen steps of the pattern.
#[derive(Clone, Copy, Debug)]
pub enum Shown<'a> {
    Notes {
        /// The MIDI notes of each step.
        notes: [&'a [u8]; STEP_COUNT],
        /// The steps there are from the first one on show.
        length: usize,
        position: usize,
    },
    Lanes([Option<Lane<'a>>; LANES]),
}

/// One row as bars.
#[derive(Clone, Copy, Debug)]
pub struct Lane<'a> {
    pub name: &'a str,
    pub steps: [Step; STEP_COUNT],
    /// The step marked: the one that plays, else the one looked at.
    pub position: Option<usize>,
}

impl Lane<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, index: usize)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        const HEIGHT: i32 = 10;
        let y = 148 + index as i32 * 12;
        if !canvas.shows(y - 4, y + 12) {
            return;
        }
        let color = match index.checked_sub(1) {
            Some(track) => TRACKS[track % TRACKS.len()],
            None => ACCENT,
        };
        canvas.text(
            Font::Small,
            format_args!("{}", self.name),
            4,
            y + 5,
            Align::Left,
            color,
        );
        let base = y + HEIGHT;
        for (index, &step) in self.steps.iter().enumerate() {
            let x = 88 + index as i32 * 14;
            match step {
                Step::Unused => canvas.fill(x, base - 2, 12, 2, UNUSED),
                Step::Rest => canvas.fill(x + 3, base - 3, 6, 1, LABEL),
                Step::Value(value) => {
                    let max = i32::from(MAX_STEP_VALUE);
                    let value = i32::from(value).min(max);
                    let bar = ((2 * value * HEIGHT + max) / (2 * max)).max(1);
                    canvas.fill(x, base - bar, 12, bar, color);
                }
            }
            if Some(index) == self.position {
                canvas.fill(x, base, 12, 1, TEXT);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// 0 to [`MAX_STEP_VALUE`].
    Value(u8),
    /// A step that is off.
    Rest,
    /// Beyond the last step.
    Unused,
}

fn draw_grid<D>(
    canvas: &mut Canvas<'_, D>,
    notes: &[&[u8]; STEP_COUNT],
    length: usize,
    position: usize,
) where
    D: DrawTarget<Color = Rgb565>,
{
    for (index, step) in notes.iter().enumerate() {
        let x = 8 + index as i32 * 19;
        if index >= length {
            canvas.fill(x, 207, 15, 2, UNUSED);
            continue;
        }
        let current = index == position;
        let color = if current { TEXT } else { ACCENT };
        canvas.fill(x, 152, 15, 52, GRID);
        for &note in step.iter() {
            let up = note.saturating_sub(GRID_LOW_NOTE).min(GRID_NOTES);
            let y = 152 + i32::from(GRID_NOTES - up);
            canvas.fill(x + 1, y, 13, 4, color);
        }
        canvas.fill(x, 207, 15, 2, if current { color } else { DIM });
    }
}
