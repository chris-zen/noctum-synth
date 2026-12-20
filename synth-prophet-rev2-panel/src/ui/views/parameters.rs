//! A page of parameters: tabs on top, four columns, an optional graph and four
//! switches.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::{
        canvas::{Align, Canvas, Font},
        math::exp_neg,
        theme::{ACCENT, BACKGROUND, DIM, LABEL, TEXT},
        waveform::Waveform,
    },
    widgets::{
        COLUMNS,
        chrome::{bottom_rule, top_rule},
        column::{Column, LONG_LIST, SHORT_LIST},
        switch::Toggle,
    },
};

/// Widest run of tabs shown at once.
const TAB_ROOM: i32 = 300;
const TAB_PADDING: i32 = 6;
const TAB_TOP: i32 = 21;
const TAB_HEIGHT: i32 = 17;
const TAB_TEXT_Y: i32 = 30;

const GRAPH_Y: i32 = 166;
const GRAPH_HEIGHT: i32 = 38;

#[derive(Clone, Copy, Debug)]
pub struct Parameters<'a> {
    pub tabs: &'a [&'a str],
    pub tab: usize,
    pub columns: [Option<Column<'a>>; COLUMNS],
    pub toggles: [Option<Toggle<'a>>; COLUMNS],
    pub graph: Option<Graph>,
}

impl Parameters<'_> {
    pub(crate) fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        self.draw_tabs(canvas);
        let rows = match self.graph {
            Some(_) => SHORT_LIST,
            None => LONG_LIST,
        };
        for (index, column) in self.columns.iter().enumerate() {
            if let Some(column) = column {
                column.draw(canvas, index, rows);
            }
        }
        for (index, toggle) in self.toggles.iter().enumerate() {
            if let Some(toggle) = toggle {
                toggle.draw(canvas, index);
            }
        }
        if let Some(graph) = self.graph {
            graph.draw(canvas);
        }
        bottom_rule(canvas);
    }

    pub(crate) fn draw_tabs<D>(&self, canvas: &mut Canvas<'_, D>)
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
        for (index, name) in self.tabs.iter().enumerate().take(end).skip(first) {
            let width = tab_width(name);
            let color = if index == self.tab {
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
        if end < self.tabs.len() {
            arrow(">", 313);
        }
    }

    /// The leftmost tab shown: two before the open one, or earlier where the
    /// last tabs leave room.
    fn first_tab(&self) -> usize {
        let count = self.tabs.len();
        let mut first = self.tab.saturating_sub(2);
        while first > 0 {
            let end = self.end_of_run(first - 1);
            if end < count || end <= self.tab {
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
                .tabs
                .iter()
                .skip(first)
                .take_while(|name| {
                    width += tab_width(name);
                    width <= TAB_ROOM
                })
                .count()
    }
}

/// The picture under the columns. Levels and times run from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub enum Graph {
    Oscillator {
        wave: Waveform,
        /// The high share of a pulse cycle.
        duty: f32,
        on: bool,
    },
    Lfo {
        wave: Waveform,
    },
    Envelope {
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
    },
    Filter {
        cutoff: f32,
        resonance: f32,
        four_pole: bool,
    },
}

impl Graph {
    fn draw<D>(self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        // A resonant peak rises above the box.
        if !canvas.shows(GRAPH_Y - 2, GRAPH_Y + GRAPH_HEIGHT + 1) {
            return;
        }
        let top = GRAPH_Y as f32;
        let bottom = (GRAPH_Y + GRAPH_HEIGHT) as f32;
        let height = GRAPH_HEIGHT as f32;
        match self {
            Self::Oscillator { wave, duty, on } => {
                let color = if on { ACCENT } else { DIM };
                wave.draw(canvas, 8, GRAPH_Y + 4, 304, GRAPH_HEIGHT - 8, duty, color);
            }
            Self::Lfo { wave } => {
                wave.draw(canvas, 8, GRAPH_Y + 4, 304, GRAPH_HEIGHT - 8, 0.5, ACCENT);
            }
            Self::Envelope {
                attack,
                decay,
                sustain,
                release,
            } => {
                let peak = 8.0 + attack * 80.0;
                let decayed = peak + 8.0 + decay * 80.0;
                let level = bottom - sustain * height;
                let released = 240.0;
                canvas.polyline(
                    [
                        (8.0, bottom),
                        (peak, top),
                        (decayed, level),
                        (released, level),
                        (released + 8.0 + release * 64.0, bottom),
                    ],
                    ACCENT,
                );
            }
            Self::Filter {
                cutoff,
                resonance,
                four_pole,
            } => {
                let corner = 8.0 + cutoff * 300.0;
                let rise = resonance * 16.0;
                let slope = if four_pole { 0.9 } else { 0.45 };
                let points = (8..=312).step_by(2).map(|x| {
                    let x = x as f32;
                    let past = x - corner;
                    let mut y = top + 18.0 - rise * exp_neg(past * past / 90.0);
                    if past > 0.0 {
                        y += past * slope;
                    }
                    (x, y.min(bottom))
                });
                canvas.polyline(points, ACCENT);
            }
        }
    }
}

fn tab_width(name: &str) -> i32 {
    Font::Bold.width(format_args!("{name}")) + 2 * TAB_PADDING
}
