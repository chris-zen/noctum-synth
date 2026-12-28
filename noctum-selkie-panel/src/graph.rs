//! The pictures under the columns: the model of an exciter or a resonator, the
//! envelope and the LFO.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use noctum_panel::{
    draw::{
        canvas::{Align, Canvas, Font, Paint},
        math::round,
        theme::{ACCENT, DIM, TEXT},
    },
    nav::values::Values,
    views::parameters::{GRAPH_HEIGHT, GRAPH_Y},
};
use noctum_selkie::{ExciterEngine, LfoWaveform, ParamId, ResonatorEngine};

use crate::drawings::{self, Drawing};

/// Where the room for a model starts, with the rule above it.
const MODEL_TOP: i32 = 150;
const NAME_X: i32 = 40;
const NAME_Y: i32 = 176;
/// The widest name in the large font.
const NAME_ROOM: i32 = 76;
/// The squares that say where the model is among the others.
const SQUARES_Y: i32 = 198;
/// The envelope's and the LFO's room, left and right.
const LEFT: f32 = 8.0;
const RANDOM_LEVELS: [f32; 6] = [0.6, -0.3, 0.9, -0.8, 0.1, 0.5];

/// The pictures as the pages name them.
#[derive(Clone, Copy)]
pub enum Picture {
    Exciter,
    Resonator,
    Envelope,
    Lfo,
    Envelope2,
    Lfo2,
}

/// The picture under the columns. Levels and times run from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub enum Graph {
    Model {
        drawing: Drawing,
        name: &'static str,
        /// The place of the model among `count`.
        at: usize,
        count: usize,
    },
    Envelope {
        attack: f32,
        decay: f32,
        sustain: f32,
        release: f32,
    },
    Lfo {
        wave: LfoWaveform,
        cycles: i32,
    },
}

impl Graph {
    pub(crate) fn new(picture: Picture, values: &Values) -> Self {
        match picture {
            Picture::Exciter => {
                let count = ExciterEngine::ALL.len();
                let at = values.choice(ParamId::ExciterEngine).min(count - 1);
                let engine = ExciterEngine::ALL[at];
                Self::Model {
                    drawing: Drawing::of_exciter(engine),
                    name: engine.name(),
                    at,
                    count,
                }
            }
            Picture::Resonator => {
                let count = ResonatorEngine::ALL.len();
                let at = values.choice(ParamId::ResonatorEngine).min(count - 1);
                let engine = ResonatorEngine::ALL[at];
                Self::Model {
                    drawing: Drawing::of_resonator(engine),
                    name: engine.name(),
                    at,
                    count,
                }
            }
            Picture::Envelope => Self::envelope(
                values,
                [
                    ParamId::EnvelopeAttack,
                    ParamId::EnvelopeDecay,
                    ParamId::EnvelopeSustain,
                    ParamId::EnvelopeRelease,
                ],
            ),
            Picture::Envelope2 => Self::envelope(
                values,
                [
                    ParamId::Envelope2Attack,
                    ParamId::Envelope2Decay,
                    ParamId::Envelope2Sustain,
                    ParamId::Envelope2Release,
                ],
            ),
            Picture::Lfo => Self::lfo(
                values,
                [
                    ParamId::LfoWave,
                    ParamId::LfoRate,
                    ParamId::LfoClockSync,
                    ParamId::LfoSyncDivision,
                ],
            ),
            Picture::Lfo2 => Self::lfo(
                values,
                [
                    ParamId::Lfo2Wave,
                    ParamId::Lfo2Rate,
                    ParamId::Lfo2ClockSync,
                    ParamId::Lfo2SyncDivision,
                ],
            ),
        }
    }

    fn envelope(values: &Values, [attack, decay, sustain, release]: [ParamId; 4]) -> Self {
        Self::Envelope {
            attack: values.get(attack),
            decay: values.get(decay),
            sustain: values.get(sustain),
            release: values.get(release),
        }
    }

    fn lfo(values: &Values, [wave, rate, clock_sync, division]: [ParamId; 4]) -> Self {
        // The faster the LFO, the more cycles: by its rate, or by its place in the
        // list of lengths while it follows the clock.
        let speed = if values.is_on(clock_sync) {
            values.position(division)
        } else {
            values.get(rate)
        };
        Self::Lfo {
            wave: LfoWaveform::from_index(values.choice(wave)),
            cycles: 1 + round(speed * 5.0),
        }
    }
}

impl Paint for Graph {
    fn paint<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        if !canvas.shows(MODEL_TOP, GRAPH_Y + GRAPH_HEIGHT + 1) {
            return;
        }
        match *self {
            Self::Model {
                drawing,
                name,
                at,
                count,
            } => {
                canvas.fill(0, MODEL_TOP, 320, 1, DIM);
                let text = format_args!("{name}");
                let font = if Font::Large.width(text) > NAME_ROOM {
                    Font::Medium
                } else {
                    Font::Large
                };
                canvas.text(font, text, NAME_X, NAME_Y, Align::Center, TEXT);
                for n in 0..count {
                    let x = NAME_X - count as i32 * 5 + n as i32 * 10 + 2;
                    let color = if n == at { ACCENT } else { DIM };
                    canvas.fill(x, SQUARES_Y, 6, 4, color);
                }
                drawings::draw(canvas, drawing);
            }
            Self::Envelope {
                attack,
                decay,
                sustain,
                release,
            } => {
                let top = GRAPH_Y as f32;
                let bottom = (GRAPH_Y + GRAPH_HEIGHT) as f32;
                let peak = LEFT + attack * 80.0;
                let decayed = peak + 8.0 + decay * 80.0;
                let level = bottom - sustain * GRAPH_HEIGHT as f32;
                let released = 240.0;
                canvas.polyline(
                    [
                        (LEFT, bottom),
                        (peak, top),
                        (decayed, level),
                        (released, level),
                        (released + 8.0 + release * 64.0, bottom),
                    ],
                    ACCENT,
                );
            }
            Self::Lfo { wave, cycles } => {
                const WIDTH: i32 = 304;
                let middle = GRAPH_Y as f32 + GRAPH_HEIGHT as f32 / 2.0;
                let swing = 15.0;
                let points = (0..=WIDTH).map(|x| {
                    let along = x * cycles;
                    let cycle = along / WIDTH;
                    let phase = (along % WIDTH) as f32 / WIDTH as f32;
                    let level = level_of(wave, phase, cycle);
                    (LEFT + x as f32, middle - swing * level)
                });
                canvas.polyline(points, ACCENT);
            }
        }
    }
}

/// The LFO at `phase` of its cycle number `cycle`, from -1 to 1.
fn level_of(wave: LfoWaveform, phase: f32, cycle: i32) -> f32 {
    match wave {
        LfoWaveform::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
        LfoWaveform::Saw => 2.0 * phase - 1.0,
        LfoWaveform::ReverseSaw => 1.0 - 2.0 * phase,
        LfoWaveform::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        LfoWaveform::SampleAndHold => RANDOM_LEVELS[cycle as usize % RANDOM_LEVELS.len()],
    }
}
