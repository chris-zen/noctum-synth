//! A picture of each exciter and resonator, in lines and boxes, beside its name.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use noctum_panel::draw::{
    canvas::Canvas,
    math::{exp_neg, sin_cos},
    theme::{ACCENT, DIM, LABEL, TEXT},
};
use noctum_selkie::{ExciterEngine, ResonatorEngine};

/// The room of a drawing.
const X: i32 = 100;
const Y: i32 = 158;
const WIDTH: i32 = 206;
const HEIGHT: i32 = 46;
const MIDDLE: i32 = Y + HEIGHT / 2;
/// How far a curve swings either way.
const SWING: f32 = HEIGHT as f32 * 0.42;
const DEGREES_PER_RADIAN: f32 = 180.0 / core::f32::consts::PI;

/// Which model to draw.
#[derive(Clone, Copy, Debug)]
pub enum Drawing {
    Saw,
    Noise,
    Mallet,
    Fm,
    Wavetable,
    Additive,
    Dry,
    String,
    Modal,
    Filter,
    Comb,
    Tube,
}

impl Drawing {
    pub(crate) fn of_exciter(engine: ExciterEngine) -> Self {
        match engine {
            ExciterEngine::Saw => Self::Saw,
            ExciterEngine::Noise => Self::Noise,
            ExciterEngine::Mallet => Self::Mallet,
            ExciterEngine::Fm => Self::Fm,
            ExciterEngine::Wavetable => Self::Wavetable,
            ExciterEngine::Additive => Self::Additive,
        }
    }

    pub(crate) fn of_resonator(engine: ResonatorEngine) -> Self {
        match engine {
            ResonatorEngine::Dry => Self::Dry,
            ResonatorEngine::String => Self::String,
            ResonatorEngine::Modal => Self::Modal,
            ResonatorEngine::Filter => Self::Filter,
            ResonatorEngine::Comb => Self::Comb,
            ResonatorEngine::Tube => Self::Tube,
        }
    }
}

pub(crate) fn draw<D>(canvas: &mut Canvas<'_, D>, drawing: Drawing)
where
    D: DrawTarget<Color = Rgb565>,
{
    // Places along the width, from 0 to 1.
    let across = |share: f32| X as f32 + share * WIDTH as f32;
    let (x, y, mid) = (X as f32, Y as f32, MIDDLE as f32);
    let bottom = y + HEIGHT as f32;
    match drawing {
        Drawing::Saw => curve(canvas, |u| 2.0 * ((u * 4.0) % 1.0) - 1.0, ACCENT, 0, 0),
        Drawing::Noise => curve(canvas, noise, ACCENT, 0, 0),
        Drawing::Mallet => {
            canvas.polyline([(across(0.15), y + 2.0), (across(0.45), y + 25.0)], LABEL);
            canvas.fill(X + 87, Y + 21, 13, 11, ACCENT);
            canvas.fill(X + 62, Y + HEIGHT - 4, 62, 1, TEXT);
            for n in 1..4 {
                canvas.fill(X + 113 + n * 14, MIDDLE - n * 5, 1, n * 10 + 1, DIM);
            }
        }
        Drawing::Fm => curve(
            canvas,
            |u| sin(u * 38.0 + 3.0 * sin(u * 13.0)),
            ACCENT,
            0,
            0,
        ),
        Drawing::Wavetable => {
            curve(canvas, |u| 0.6 * sin(u * 19.0), DIM, 16, -12);
            let second = |u| 0.6 * sin(u * 19.0) + 0.25 * sin(u * 57.0);
            curve(canvas, second, LABEL, 8, -4);
            let square = |u| if sin(u * 19.0) > 0.0 { 0.6 } else { -0.6 };
            curve(canvas, square, ACCENT, 0, 6);
        }
        Drawing::Additive => {
            /// One over the root of 1 to 18, in thousandths.
            const TALL: [i32; 18] = [
                1000, 707, 577, 500, 447, 408, 378, 354, 333, 316, 302, 289, 277, 267, 258, 250,
                243, 236,
            ];
            for (n, share) in (1..).zip(TALL) {
                let tall = (HEIGHT - 4) * share / 1000;
                canvas.fill(X + n * WIDTH / 20, Y + HEIGHT - tall, 4, tall, ACCENT);
            }
        }
        Drawing::Dry => {
            let tip = x + (WIDTH - 10) as f32;
            canvas.polyline([(x, mid), (tip, mid)], ACCENT);
            canvas.polyline(
                [(tip - 8.0, mid - 7.0), (tip, mid), (tip - 8.0, mid + 7.0)],
                ACCENT,
            );
        }
        Drawing::String => {
            canvas.fill(X, MIDDLE, WIDTH, 1, DIM);
            let pluck = |u: f32| {
                if u < 0.28 { u / 0.28 } else { (1.0 - u) / 0.72 }
            };
            curve(canvas, pluck, ACCENT, 0, 0);
            canvas.fill(X - 2, MIDDLE - 9, 4, 18, LABEL);
            canvas.fill(X + WIDTH - 2, MIDDLE - 9, 4, 18, LABEL);
        }
        Drawing::Modal => {
            canvas.fill(X + 10, MIDDLE - 10, WIDTH - 20, 10, ACCENT);
            for at in [0.22, 0.78] {
                canvas.polyline(
                    [
                        (across(at), mid),
                        (across(at - 0.04), bottom),
                        (across(at + 0.04), bottom),
                        (across(at), mid),
                    ],
                    LABEL,
                );
            }
        }
        Drawing::Filter => {
            let peaks = |u: f32| {
                let peak = |at: f32, narrow: f32| exp_neg((u - at) * (u - at) * narrow);
                let low = if u < 0.3 { 0.3 } else { 0.0 };
                -0.8 + 1.7 * peak(0.3, 500.0) + 1.1 * peak(0.68, 700.0) + low
            };
            curve(canvas, peaks, ACCENT, 0, 0);
        }
        Drawing::Comb => {
            let teeth = |u: f32| {
                let c = sin_cos(u * 7.0 * 180.0 % 360.0).1;
                let fourth = c * c * c * c;
                -0.9 + 1.8 * fourth * fourth * fourth
            };
            curve(canvas, teeth, ACCENT, 0, 0);
        }
        Drawing::Tube => {
            for side in [-1.0, 1.0] {
                let edge = mid + side * 7.0;
                let mouth = if side < 0.0 { y + 2.0 } else { bottom - 2.0 };
                canvas.polyline(
                    [
                        (x + 4.0, edge),
                        (across(0.6), edge),
                        (x + (WIDTH - 4) as f32, mouth),
                    ],
                    ACCENT,
                );
            }
            canvas.fill(X, MIDDLE - 9, 5, 18, LABEL);
            for n in 1..4 {
                canvas.fill(X + WIDTH * 15 * n / 100, MIDDLE - 2, 4, 4, DIM);
            }
        }
    }
}

/// `level` of -1 to 1 across the room, moved by `dx` and `dy` pixels.
fn curve<D>(canvas: &mut Canvas<'_, D>, level: impl Fn(f32) -> f32, color: Rgb565, dx: i32, dy: i32)
where
    D: DrawTarget<Color = Rgb565>,
{
    // A curve moved aside is shorter, so that all of them end at the same place.
    let width = WIDTH - dx.max(0);
    let points = (0..=width).map(|at| {
        let share = at as f32 / width as f32;
        let y = (MIDDLE + dy) as f32 - level(share) * SWING;
        ((X + dx + at) as f32, y)
    });
    canvas.polyline(points, color);
}

/// The sine of an angle in radians of 0 or more.
fn sin(radians: f32) -> f32 {
    sin_cos((radians * DEGREES_PER_RADIAN) % 360.0).0
}

/// The same noise every time, from -1 to 1, held for two pixels.
fn noise(share: f32) -> f32 {
    let step = (share * (WIDTH / 2) as f32) as u32;
    let mut bits = step.wrapping_add(1).wrapping_mul(0x9E37_79B9);
    bits ^= bits >> 15;
    bits = bits.wrapping_mul(0x85EB_CA6B);
    bits ^= bits >> 13;
    (bits >> 16) as f32 / 32_767.5 - 1.0
}
