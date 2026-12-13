//! The value of every parameter as the screen holds it, in the units of its
//! spec, and how one encoder detent changes it.

use heapless::Vec;
use synth_core::math::F32;
use synth_prophet::rev2::{LayerPatch, PARAM_COUNT, ParamId, ParamKind, ParamUnit};

use crate::ui::draw::math::round;

/// Detents from one end of a continuous knob to the other.
const DETENTS: f32 = 100.0;
/// A bipolar knob has that many on each side of zero.
const BIPOLAR_DETENTS: f32 = 2.0 * DETENTS;
/// What one detent multiplies a frequency by. A constant, so that the ends of
/// the range are reached exactly: the fast `exp` is out by a percent or two.
const FREQUENCY_DETENT: f32 = 1.1;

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

    pub(crate) fn turn(&mut self, id: ParamId, detents: i8) {
        let value = self.get(id);
        let steps = f32::from(detents);
        let turned = match id.spec().kind {
            ParamKind::Choice { .. }
            | ParamKind::Toggle
            | ParamKind::Continuous(
                ParamUnit::NoteIndex | ParamUnit::Cents | ParamUnit::Semitones | ParamUnit::Bpm,
            ) => round(value) as f32 + steps,
            ParamKind::Continuous(ParamUnit::Hz) => {
                let ratio = if detents > 0 {
                    FREQUENCY_DETENT
                } else {
                    1.0 / FREQUENCY_DETENT
                };
                (0..detents.unsigned_abs()).fold(value, |hertz, _| hertz * ratio)
            }
            ParamKind::Continuous(unit) => {
                let scale = Scale::of(id);
                let travel = match unit {
                    ParamUnit::Bipolar => BIPOLAR_DETENTS,
                    _ => DETENTS,
                };
                let position = scale.position(value) + steps / travel;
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
