//! The value of every parameter as the screen holds it, in the units of its
//! spec, and how turning an encoder changes it.

use heapless::Vec;
use synth_core::math::F32;
use synth_prophet::rev2::{LayerPatch, PARAM_COUNT, ParamId, ParamKind, ParamUnit};

use crate::ui::{draw::math::round, nav::input::Turn};

/// Detents from one end of a continuous knob to the other.
const DETENTS: f32 = 100.0;
/// A bipolar knob has that many on each side of zero.
const BIPOLAR_DETENTS: f32 = 2.0 * DETENTS;
/// What one detent multiplies a frequency by. A constant, so that the ends of
/// the range are reached exactly: the fast `exp` is out by a percent or two.
const FREQUENCY_DETENT: f32 = 1.1;
/// The same while fine: ten of these make one of those.
const FINE_FREQUENCY_DETENT: f32 = 1.009_576;
/// Fine detents to a normal one, on a knob that shows the difference.
const FINE_DIVISIONS: f32 = 10.0;
/// A range of whole numbers this long or longer speeds up when spun.
const WIDE_RANGE: f32 = 48.0;

/// Parameters one input can change at once.
const CHANGES: usize = 4;

pub(crate) struct Values {
    values: [f32; PARAM_COUNT],
    /// Those set by the encoders, for the synth to follow.
    changed: Vec<ParamId, CHANGES>,
}

impl Values {
    pub(crate) fn new() -> Self {
        let mut values = Self {
            values: [0.0; PARAM_COUNT],
            changed: Vec::new(),
        };
        values.load(&LayerPatch::default());
        values
    }

    /// Takes every value of `layer`.
    pub(crate) fn load(&mut self, layer: &LayerPatch) {
        layer.for_each_param(|id, value| self.values[id.index()] = value);
    }

    pub(crate) fn get(&self, id: ParamId) -> f32 {
        self.values[id.index()]
    }

    pub(crate) fn set(&mut self, id: ParamId, value: f32) {
        let value = id.spec().bound(value);
        if value != self.values[id.index()] {
            self.values[id.index()] = value;
            if !self.changed.contains(&id) {
                let _ = self.changed.push(id);
            }
        }
    }

    /// A parameter set since it was last taken, with its value.
    pub(crate) fn take_changed(&mut self) -> Option<(ParamId, f32)> {
        self.changed.pop().map(|id| (id, self.get(id)))
    }

    /// The chosen entry of a choice.
    pub(crate) fn choice(&self, id: ParamId) -> usize {
        round(self.get(id)).max(0) as usize
    }

    pub(crate) fn is_on(&self, id: ParamId) -> bool {
        self.get(id) >= 0.5
    }

    /// Flips a switch, or a choice of two.
    pub(crate) fn flip(&mut self, id: ParamId) {
        let flipped = if self.is_on(id) { 0.0 } else { 1.0 };
        self.set(id, flipped);
    }

    /// How far round its knob a parameter is, from 0 to 1.
    pub(crate) fn position(&self, id: ParamId) -> f32 {
        Scale::of(id).position(self.get(id))
    }

    pub(crate) fn turn(&mut self, id: ParamId, turn: Turn) {
        let spec = id.spec();
        let value = self.get(id);
        let turned = match spec.kind {
            ParamKind::Choice { .. } | ParamKind::Toggle => {
                (round(value) + i32::from(turn.detents)) as f32
            }
            ParamKind::Continuous(
                ParamUnit::NoteIndex
                | ParamUnit::Cents
                | ParamUnit::Semitones
                | ParamUnit::Bpm
                | ParamUnit::Samples,
            ) => {
                let steps = if spec.max - spec.min >= WIDE_RANGE {
                    turn.wide_steps()
                } else {
                    turn.detents
                };
                (round(value) + i32::from(steps)) as f32
            }
            ParamKind::Continuous(ParamUnit::Hz) => {
                let step = if turn.fine {
                    FINE_FREQUENCY_DETENT
                } else {
                    FREQUENCY_DETENT
                };
                let ratio = if turn.detents > 0 { step } else { 1.0 / step };
                (0..turn.wide_steps().unsigned_abs()).fold(value, |hertz, _| hertz * ratio)
            }
            ParamKind::Continuous(unit) => {
                let scale = Scale::of(id);
                let mut travel = match unit {
                    ParamUnit::Bipolar => BIPOLAR_DETENTS,
                    _ => DETENTS,
                };
                // A percentage already moves by the least it can show.
                if turn.fine && matches!(unit, ParamUnit::Seconds | ParamUnit::Multiplier) {
                    travel *= FINE_DIVISIONS;
                }
                let position = scale.position(value) + f32::from(turn.wide_steps()) / travel;
                scale.value(position.clamp(0.0, 1.0))
            }
        };
        self.set(id, turned);
    }
}

/// How a knob's travel maps to the values of its parameter.
struct Scale {
    min: f32,
    max: f32,
    curve: Curve,
}

impl Scale {
    fn of(id: ParamId) -> Self {
        let spec = id.spec();
        let curve = match spec.kind {
            ParamKind::Continuous(ParamUnit::Hz) => Curve::Logarithmic,
            ParamKind::Continuous(ParamUnit::Seconds) => Curve::Square,
            _ => Curve::Linear,
        };
        Self {
            min: spec.min,
            max: spec.max,
            curve,
        }
    }

    fn position(&self, value: f32) -> f32 {
        let linear = (value - self.min) / (self.max - self.min);
        let position = match self.curve {
            Curve::Linear => linear,
            Curve::Square => F32(linear.max(0.0)).sqrt().as_f32(),
            Curve::Logarithmic => {
                F32(value / self.min).accurate_ln().as_f32()
                    / F32(self.max / self.min).accurate_ln().as_f32()
            }
        };
        position.clamp(0.0, 1.0)
    }

    /// The value at `position`. A frequency is stepped by ratio instead.
    fn value(&self, position: f32) -> f32 {
        let travel = match self.curve {
            Curve::Square => position * position,
            Curve::Linear | Curve::Logarithmic => position,
        };
        self.min + travel * (self.max - self.min)
    }
}

enum Curve {
    Linear,
    /// Times: fine at the short end.
    Square,
    /// Frequencies.
    Logarithmic,
}
