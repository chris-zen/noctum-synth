//! The sequencer: the four gated tracks at a glance, one gated track, or the
//! polyphonic sequence.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        theme::{ACCENT, BACKGROUND, DIM, GRID, LABEL, RECORD, TEXT, TRACKS, UNUSED},
    },
    widgets::{
        COLUMNS,
        chrome::{bottom_rule, top_rule},
        column::{Column, SHORT_LIST},
        switch::{Toggle, chip},
    },
};

pub const TRACK_COUNT: usize = 4;
pub const STEP_COUNT: usize = 16;
/// The highest value of a gated step.
pub const MAX_STEP_VALUE: u8 = 125;

/// The lowest note the polyphonic grid shows, and the notes it spans.
const GRID_LOW_NOTE: u8 = 36;
const GRID_NOTES: u8 = 48;

const TAB_NAMES: [&str; TRACK_COUNT + 1] = ["SEQ", "TRK 1", "TRK 2", "TRK 3", "TRK 4"];

#[derive(Clone, Copy, Debug)]
pub enum Sequencer<'a> {
    /// The settings and all four gated tracks.
    Overview {
        columns: [Column<'a>; COLUMNS],
        lanes: [Lane<'a>; TRACK_COUNT],
        length: usize,
    },
    /// One gated track, one step at a time.
    Track {
        /// From 0.
        track: usize,
        columns: [Column<'a>; COLUMNS],
        steps: [Step; STEP_COUNT],
        /// The step being edited.
        position: usize,
        /// The step sounding.
        playing: Option<usize>,
        length: usize,
    },
    Polyphonic {
        columns: [Column<'a>; COLUMNS],
        /// The MIDI notes of each step.
        notes: [&'a [u8]; STEP_COUNT],
        position: usize,
        playing: bool,
        recording: bool,
    },
}

impl Sequencer<'_> {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        self.draw_tabs(canvas);
        match self {
            Self::Overview { columns, .. }
            | Self::Track { columns, .. }
            | Self::Polyphonic { columns, .. } => {
                for (index, column) in columns.iter().enumerate() {
                    column.draw(canvas, index, SHORT_LIST);
                }
            }
        }
        match *self {
            Self::Overview {
                ref lanes,
                length,
                ..
            } => {
                for (track, lane) in lanes.iter().enumerate() {
                    lane.draw(canvas, track, length);
                }
            }
            Self::Track {
                track,
                ref steps,
                position,
                playing,
                length,
                ..
            } => draw_track(canvas, track, steps, position, playing, length),
            Self::Polyphonic {
                notes,
                position,
                playing,
                recording,
                ..
            } => {
                draw_grid(canvas, &notes, position, recording);
                let label = if playing { "Stop" } else { "Play" };
                Toggle { label, on: playing }.draw(canvas, 2);
                Toggle {
                    label: "Record",
                    on: recording,
                }
                .draw(canvas, 3);
            }
        }
        bottom_rule(canvas);
    }

    fn draw_tabs<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        top_rule(canvas);
        let (tabs, open) = match self {
            Self::Overview { .. } => (&TAB_NAMES[..], 0),
            Self::Track { track, .. } => (&TAB_NAMES[..], track + 1),
            Self::Polyphonic { .. } => (&TAB_NAMES[..1], 0),
        };
        let mut x = 10;
        for (index, name) in tabs.iter().enumerate() {
            let width = Font::Bold.width(format_args!("{name}")) + 12;
            // Track tabs take their track's colour.
            let own = index
                .checked_sub(1)
                .and_then(|track| TRACKS.get(track).copied());
            let color = if index == open {
                canvas.fill(x, 21, width, 17, own.unwrap_or(ACCENT));
                BACKGROUND
            } else {
                own.unwrap_or(LABEL)
            };
            canvas.text(
                Font::Bold,
                format_args!("{name}"),
                x + 6,
                30,
                Align::Left,
                color,
            );
            x += width + 4;
        }
        if let Self::Polyphonic {
            playing, recording, ..
        } = *self
        {
            let status = match (recording, playing) {
                (true, _) => Some(("REC", RECORD)),
                (false, true) => Some(("PLAYING", ACCENT)),
                (false, false) => None,
            };
            if let Some((word, color)) = status {
                canvas.text(
                    Font::Bold,
                    format_args!("{word}"),
                    314,
                    30,
                    Align::Right,
                    color,
                );
            }
        }
    }
}

/// One gated track of the overview.
#[derive(Clone, Copy, Debug)]
pub struct Lane<'a> {
    pub destination: &'a str,
    /// Whether the track drives anything.
    pub used: bool,
    pub steps: [Step; STEP_COUNT],
    /// The step marked: the one sounding, else the one being edited.
    pub position: usize,
}

impl Lane<'_> {
    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, track: usize, length: usize)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let y = 150 + track as i32 * 15;
        if !canvas.shows(y - 4, y + 15) {
            return;
        }
        let color = TRACKS[track % TRACK_COUNT];
        let name_color = if self.used { color } else { LABEL };
        canvas.text(
            Font::Small,
            format_args!("{}", self.destination),
            4,
            y + 6,
            Align::Left,
            name_color,
        );
        let bars = StepBars::new(&self.steps, length, 12, y + 13, 13, color);
        for index in 0..STEP_COUNT {
            let x = 88 + index as i32 * 14;
            bars.draw(canvas, index, x);
            if index == self.position {
                canvas.fill(x, y + 13, 12, 1, TEXT);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// 0 to [`MAX_STEP_VALUE`].
    Value(u8),
    /// The track starts again here.
    Reset,
    Rest,
}

/// The bars of one track's steps.
struct StepBars<'a> {
    steps: &'a [Step; STEP_COUNT],
    length: usize,
    /// The first step that restarts the track.
    end: usize,
    width: i32,
    base: i32,
    height: i32,
    color: Rgb565,
}

impl<'a> StepBars<'a> {
    fn new(
        steps: &'a [Step; STEP_COUNT],
        length: usize,
        width: i32,
        base: i32,
        height: i32,
        color: Rgb565,
    ) -> Self {
        let end = steps
            .iter()
            .position(|&step| step == Step::Reset)
            .unwrap_or(STEP_COUNT);
        Self {
            steps,
            length,
            end,
            width,
            base,
            height,
            color,
        }
    }

    fn draw<D>(&self, canvas: &mut Canvas<'_, D>, index: usize, x: i32)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let (width, base) = (self.width, self.base);
        if index >= self.length || index > self.end {
            canvas.fill(x, base - 2, width, 2, UNUSED);
            return;
        }
        match self.steps[index] {
            Step::Reset => canvas.text(
                Font::Bold,
                format_args!("<"),
                x + width / 2,
                base - 6,
                Align::Center,
                self.color,
            ),
            Step::Rest => canvas.fill(x + 3, base - 4, width - 6, 2, TEXT),
            Step::Value(value) => {
                let max = i32::from(MAX_STEP_VALUE);
                let value = i32::from(value).min(max);
                let bar = ((2 * value * self.height + max) / (2 * max)).max(1);
                canvas.fill(x, base - bar, width, bar, self.color);
            }
        }
    }
}

fn draw_track<D>(
    canvas: &mut Canvas<'_, D>,
    track: usize,
    steps: &[Step; STEP_COUNT],
    position: usize,
    playing: Option<usize>,
    length: usize,
) where
    D: DrawTarget<Color = Rgb565>,
{
    let bars = StepBars::new(steps, length, 15, 206, 52, TRACKS[track % TRACK_COUNT]);
    for index in 0..STEP_COUNT {
        let x = 8 + index as i32 * 19;
        bars.draw(canvas, index, x);
        let mark = if playing == Some(index) {
            ACCENT
        } else if index == position {
            TEXT
        } else {
            DIM
        };
        canvas.fill(x, 208, 15, 2, mark);
    }
    let current = steps.get(position).copied();
    for (column, label, mark) in [(0, "Rest", Step::Rest), (1, "Reset", Step::Reset)] {
        chip(
            canvas,
            column,
            format_args!("{label}"),
            current == Some(mark),
        );
    }
}

fn draw_grid<D>(
    canvas: &mut Canvas<'_, D>,
    notes: &[&[u8]; STEP_COUNT],
    position: usize,
    recording: bool,
) where
    D: DrawTarget<Color = Rgb565>,
{
    for (index, step) in notes.iter().enumerate() {
        let x = 8 + index as i32 * 19;
        let current = index == position;
        let color = match (current, recording) {
            (true, true) => RECORD,
            (true, false) => TEXT,
            (false, _) => ACCENT,
        };
        canvas.fill(x, 152, 15, 52, GRID);
        for &note in step.iter() {
            let up = note.saturating_sub(GRID_LOW_NOTE).min(GRID_NOTES);
            let y = 152 + i32::from(GRID_NOTES - up);
            canvas.fill(x + 1, y, 13, 4, color);
        }
        canvas.fill(x, 207, 15, 2, if current { color } else { DIM });
    }
}
