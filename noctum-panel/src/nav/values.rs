//! The value of every parameter as the screen holds it, in the units of its
//! spec, and how turning an encoder changes it.

use heapless::Vec;

use noctum_core::{
    math::F32,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
};

use crate::{draw::math::round, nav::input::Turn};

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
/// Parameters an instrument can have. An instrument's panel checks its table
/// against this when it is built.
pub const MAX_PARAMS: usize = 128;

/// A parameter that the table does not have reads as 0 and takes no value.
pub struct Values {
    table: &'static ParamTable,
    values: [f32; MAX_PARAMS],
    /// Those set by the encoders, for the synth to follow.
    changed: Vec<ParamIndex, CHANGES>,
}

// The methods that take any id are one line each, so that the conversion does
// not copy the code behind it.
impl Values {
    /// Every parameter of `table` at 0. The table does not know how a new sound
    /// starts: the instrument loads that.
    pub fn new(table: &'static ParamTable) -> Self {
        Self {
            table,
            values: [0.0; MAX_PARAMS],
            changed: Vec::new(),
        }
    }

    pub fn spec(&self, id: impl Into<ParamIndex>) -> Option<&'static ParamSpec> {
        self.table.get(id.into())
    }

    /// Takes what the synth has. It is not reported back.
    pub fn load(&mut self, id: impl Into<ParamIndex>, value: f32) {
        self.store(id.into(), value);
    }

    pub fn get(&self, id: impl Into<ParamIndex>) -> f32 {
        self.value(id.into())
    }

    /// Sets a parameter for the synth to follow, within its range.
    pub fn set(&mut self, id: impl Into<ParamIndex>, value: f32) {
        self.change(id.into(), value);
    }

    /// A parameter set since it was last taken, with its value. The last one
    /// comes first.
    pub fn take_changed(&mut self) -> Option<(ParamIndex, f32)> {
        self.changed.pop().map(|id| (id, self.value(id)))
    }

    /// The chosen entry of a choice.
    pub fn choice(&self, id: impl Into<ParamIndex>) -> usize {
        round(self.value(id.into())).max(0) as usize
    }

    pub fn is_on(&self, id: impl Into<ParamIndex>) -> bool {
        self.value(id.into()) >= 0.5
    }

    /// Flips a switch, or a choice of two.
    pub fn flip(&mut self, id: impl Into<ParamIndex>) {
        self.flip_switch(id.into());
    }

    /// How far round its knob a parameter is, from 0 to 1.
    pub fn position(&self, id: impl Into<ParamIndex>) -> f32 {
        self.knob_position(id.into())
    }

    /// Moves a parameter as a turn of its encoder does.
    pub fn turn(&mut self, id: impl Into<ParamIndex>, turn: Turn) {
        self.turn_knob(id.into(), turn);
    }

    fn store(&mut self, id: ParamIndex, value: f32) {
        if let Some(stored) = self.values.get_mut(id.position()) {
            *stored = value;
        }
    }

    fn value(&self, id: ParamIndex) -> f32 {
        self.values.get(id.position()).copied().unwrap_or(0.0)
    }

    fn change(&mut self, id: ParamIndex, value: f32) {
        let Some(spec) = self.table.get(id) else {
            return;
        };
        let value = spec.bound(value);
        if value != self.value(id) {
            self.store(id, value);
            if !self.changed.contains(&id) {
                let _ = self.changed.push(id);
            }
        }
    }

    fn flip_switch(&mut self, id: ParamIndex) {
        let flipped = if self.value(id) >= 0.5 { 0.0 } else { 1.0 };
        self.change(id, flipped);
    }

    fn knob_position(&self, id: ParamIndex) -> f32 {
        self.table
            .get(id)
            .map_or(0.0, |spec| Scale::of(spec).position(self.value(id)))
    }

    fn turn_knob(&mut self, id: ParamIndex, turn: Turn) {
        let Some(spec) = self.table.get(id) else {
            return;
        };
        let value = self.value(id);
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
                let scale = Scale::of(spec);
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
        self.change(id, turned);
    }
}

/// How a knob's travel maps to the values of its parameter.
struct Scale {
    min: f32,
    max: f32,
    curve: Curve,
}

impl Scale {
    fn of(spec: &ParamSpec) -> Self {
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

#[cfg(test)]
mod tests {
    use noctum_core::param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit};

    use crate::nav::{input::Turn, values::Values};

    static TABLE: ParamTable = ParamTable::new(&[
        spec(0, ParamKind::Continuous(ParamUnit::Amount), 0.0, 1.0),
        spec(1, ParamKind::Continuous(ParamUnit::Hz), 20.0, 20_000.0),
        spec(2, ParamKind::Continuous(ParamUnit::NoteIndex), 0.0, 127.0),
        spec(3, ParamKind::Continuous(ParamUnit::Seconds), 0.0, 10.0),
        spec(4, ParamKind::Toggle, 0.0, 1.0),
    ]);
    const LEVEL: ParamIndex = ParamIndex(0);
    const CUTOFF: ParamIndex = ParamIndex(1);
    const NOTE: ParamIndex = ParamIndex(2);
    const TIME: ParamIndex = ParamIndex(3);
    const SWITCH: ParamIndex = ParamIndex(4);
    const NOBODYS: ParamIndex = ParamIndex(900);

    #[test]
    fn only_what_the_encoders_set_is_reported_and_the_last_comes_first() {
        let mut values = Values::new(&TABLE);
        values.load(LEVEL, 0.5);
        assert_eq!(values.get(LEVEL), 0.5);
        assert_eq!(values.take_changed(), None);

        values.set(LEVEL, 0.5);
        assert_eq!(values.take_changed(), None);

        values.set(LEVEL, 7.0);
        values.set(NOTE, 60.0);
        values.set(LEVEL, 0.25);
        assert_eq!(values.take_changed(), Some((NOTE, 60.0)));
        assert_eq!(values.take_changed(), Some((LEVEL, 0.25)));
        assert_eq!(values.take_changed(), None);
    }

    #[test]
    fn a_detent_is_worth_what_the_unit_needs() {
        for (id, from, turned, fine) in [
            (LEVEL, 0.5, 0.51, 0.51),
            (CUTOFF, 1000.0, 1100.0, 1009.576),
            (NOTE, 60.0, 61.0, 61.0),
            // A square curve: the travel is the root of the time.
            (TIME, 2.5, 2.601, 2.51),
            (SWITCH, 0.0, 1.0, 1.0),
        ] {
            for (fine, expected) in [(false, turned), (true, fine)] {
                let mut values = Values::new(&TABLE);
                values.load(id, from);
                values.turn(id, detent(1, fine));
                let value = values.get(id);
                assert!((value - expected).abs() < 2e-3 * expected, "{id:?} {value}");
            }
        }
    }

    #[test]
    fn a_turn_stops_at_the_ends() {
        for (id, low, high) in [
            (CUTOFF, 20.0, 20_000.0),
            (TIME, 0.0, 10.0),
            (NOTE, 0.0, 127.0),
        ] {
            let mut values = Values::new(&TABLE);
            values.load(id, high / 2.0);
            values.turn(id, detent(127, false));
            assert_eq!((values.get(id), values.position(id)), (high, 1.0));
            values.turn(id, detent(-128, false));
            assert_eq!((values.get(id), values.position(id)), (low, 0.0));
        }
    }

    #[test]
    fn an_unknown_parameter_changes_nothing() {
        let mut values = Values::new(&TABLE);
        values.load(NOBODYS, 1.0);
        values.set(NOBODYS, 1.0);
        values.flip(NOBODYS);
        values.turn(NOBODYS, detent(1, false));
        assert_eq!((values.get(NOBODYS), values.position(NOBODYS)), (0.0, 0.0));
        assert_eq!(values.take_changed(), None);
    }

    fn detent(detents: i8, fine: bool) -> Turn {
        Turn {
            detents,
            gain: 1,
            fine,
        }
    }

    const fn spec(index: u16, kind: ParamKind, min: f32, max: f32) -> ParamSpec {
        ParamSpec {
            index: ParamIndex(index),
            key: "",
            label: "",
            group: "",
            kind,
            min,
            max,
            description: "",
            hidden: false,
        }
    }
}
