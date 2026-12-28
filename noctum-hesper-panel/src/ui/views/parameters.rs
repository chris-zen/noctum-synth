//! The pictures of the parameter pages.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use noctum_panel::views::parameters::{self, GRAPH_HEIGHT, GRAPH_Y};

use crate::ui::draw::{
    canvas::{Canvas, Paint},
    math::exp_neg,
    theme::{ACCENT, DIM},
    waveform::Waveform,
};

pub type Parameters<'a> = parameters::Parameters<'a, Graph>;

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

impl Paint for Graph {
    fn paint<D>(&self, canvas: &mut Canvas<'_, D>)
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
        match *self {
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
