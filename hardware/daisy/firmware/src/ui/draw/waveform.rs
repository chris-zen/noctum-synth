//! Oscillator and LFO shapes, drawn as two cycles.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::draw::canvas::Canvas;

const CYCLES: u8 = 2;
const RANDOM_LEVELS: [f32; 4] = [0.6, 0.1, 0.85, 0.4];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Waveform {
    Saw,
    SawTriangle,
    Triangle,
    Pulse,
    Square,
    ReverseSaw,
    SampleAndHold,
}

impl Waveform {
    /// Draws the shape in a box whose top left corner is (`x`, `y`). `duty` is
    /// the high share of a pulse cycle.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw<D>(
        self,
        canvas: &mut Canvas<'_, D>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        duty: f32,
        color: Rgb565,
    ) where
        D: DrawTarget<Color = Rgb565>,
    {
        if !canvas.shows(y, y + height + 1) {
            return;
        }
        let (top, bottom) = (y as f32, (y + height) as f32);
        let middle = y as f32 + height as f32 / 2.0;
        let cycle = width as f32 / f32::from(CYCLES);
        // One polyline through both cycles, so that they join.
        let cycles = (0..CYCLES).map(move |n| x as f32 + f32::from(n) * cycle);
        match self {
            Self::Saw => canvas.polyline(
                cycles.flat_map(|s| {
                    [
                        (s, bottom),
                        (s + cycle - 1.0, top),
                        (s + cycle - 1.0, bottom),
                    ]
                }),
                color,
            ),
            Self::SawTriangle => canvas.polyline(
                cycles.flat_map(|s| {
                    [
                        (s, bottom),
                        (s + cycle * 0.3, middle - 2.0),
                        (s + cycle * 0.55, top),
                        (s + cycle - 1.0, middle + 3.0),
                        (s + cycle - 1.0, bottom),
                    ]
                }),
                color,
            ),
            Self::Triangle => canvas.polyline(
                cycles.flat_map(|s| [(s, bottom), (s + cycle / 2.0, top), (s + cycle, bottom)]),
                color,
            ),
            Self::Pulse | Self::Square => canvas.polyline(
                cycles.flat_map(|s| {
                    let high = cycle * duty;
                    [
                        (s, bottom),
                        (s, top),
                        (s + high, top),
                        (s + high, bottom),
                        (s + cycle, bottom),
                    ]
                }),
                color,
            ),
            Self::ReverseSaw => canvas.polyline(
                cycles.flat_map(|s| [(s, bottom), (s, top), (s + cycle - 1.0, bottom)]),
                color,
            ),
            Self::SampleAndHold => canvas.polyline(
                cycles.flat_map(|s| {
                    let step = cycle / RANDOM_LEVELS.len() as f32;
                    RANDOM_LEVELS
                        .iter()
                        .enumerate()
                        .flat_map(move |(i, level)| {
                            let at = top + level * height as f32;
                            [(s + i as f32 * step, at), (s + (i + 1) as f32 * step, at)]
                        })
                }),
                color,
            ),
        }
    }
}
