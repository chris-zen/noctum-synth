//! The sequence that comes with a factory patch, written small enough to be a
//! constant, and made into a [`Pattern`] when a host wants it.

use noctum_core::sequencer::{
    Direction, NoteStep, NoteValue, ParamSettings, ParamStep, ParamTarget, Pattern, PatternEdit,
    PatternLoop, PatternName, Percent, Rate, RateFeel, RowSettings, RunMode, Scale, ScaleKind,
    ScaleSettings, StepLength, Swing, Transpose,
};

use crate::{param::ParamId, pattern_target::pattern_target_index};

/// A value of a [`Lane`] that keeps the one before it.
pub const HOLD: i8 = i8::MIN;

/// A step of the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    on: bool,
    /// Semitones from [`Sequence::root`].
    pitch: i8,
    velocity: u8,
    /// In quarters of a step.
    length: u8,
    slide: bool,
    repeats: u8,
    chance: u8,
}

/// A step without a note.
pub const REST: Step = Step {
    on: false,
    ..note(0)
};

/// A note `pitch` semitones from the root, three quarters of a step long.
pub const fn note(pitch: i8) -> Step {
    Step {
        on: true,
        pitch,
        velocity: 90,
        length: 3,
        slide: false,
        repeats: 1,
        chance: 100,
    }
}

impl Step {
    pub const fn accent(self) -> Self {
        Self {
            velocity: 127,
            ..self
        }
    }

    pub const fn soft(self) -> Self {
        Self {
            velocity: 50,
            ..self
        }
    }

    /// Lasts `quarters` of a step.
    pub const fn lasting(self, quarters: u8) -> Self {
        Self {
            length: quarters,
            ..self
        }
    }

    /// Takes the pitch over from the note before, without a new strike.
    pub const fn slide(self) -> Self {
        Self {
            slide: true,
            length: 4,
            ..self
        }
    }

    pub const fn repeated(self, times: u8) -> Self {
        Self {
            repeats: times,
            ..self
        }
    }

    /// Plays `percent` of the times.
    pub const fn sometimes(self, percent: u8) -> Self {
        Self {
            chance: percent,
            ..self
        }
    }
}

/// A row that moves a parameter, in steps of its own length and speed, so that it
/// drifts against the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane {
    pub target: ParamId,
    /// Percent of the parameter's range that a value of 100 moves it by.
    pub amount: u8,
    pub every: NoteValue,
    /// Whether it moves to each value instead of jumping there.
    pub glide: bool,
    /// The order the values are played in.
    pub direction: Direction,
    /// Percent, -100 to 100, or [`HOLD`].
    pub values: &'static [i8],
}

/// Notes and moves for a patch. Its notes are those heard with middle C: another
/// key moves them, by the notes of the scale if there is one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sequence {
    /// [`RunMode::Free`] waits for Play, and the keys play by themselves until
    /// then.
    pub run: RunMode,
    pub scale: Option<ScaleKind>,
    pub root: u8,
    pub every: NoteValue,
    /// Percent of each pair of steps that the first takes, from 50.
    pub swing: u8,
    /// Empty for a patch whose arpeggiator plays the notes.
    pub notes: &'static [Step],
    /// Further rows of notes beside `notes`, for chords in Poly.
    pub also: &'static [&'static [Step]],
    pub lanes: &'static [Lane],
}

impl Sequence {
    /// The rows of notes, the first one first.
    pub fn note_rows(&self) -> impl Iterator<Item = &'static [Step]> {
        core::iter::once(self.notes)
            .chain(self.also.iter().copied())
            .filter(|notes| !notes.is_empty())
    }

    /// The pattern that plays it.
    pub fn pattern(&self, name: &str) -> Pattern {
        let mut pattern = Pattern {
            name: PatternName::new(name),
            ..Pattern::default()
        };
        pattern.keys.run = self.run;
        if !self.notes.is_empty() {
            pattern.keys.transpose = Transpose::On;
            pattern.scale = ScaleSettings {
                scale: self.scale.map(|kind| Scale { root: 0, kind }),
                fit: self.scale.is_some(),
            };
        }
        for notes in self.note_rows() {
            let settings = RowSettings {
                step_count: notes.len() as u8,
                rate: straight(self.every),
                swing: Swing::from_percent(f32::from(self.swing)),
                ..RowSettings::for_note(self.root)
            };
            let row = add_row(&mut pattern, settings);
            for (step, written) in (0..).zip(notes) {
                let value = NoteStep {
                    on: written.on,
                    slide: written.slide,
                    velocity: written.velocity,
                    pitch: written.pitch,
                    length: StepLength::from_steps(f32::from(written.length) / 4.0),
                    repeats: written.repeats,
                    chance: written.chance,
                    ..NoteStep::default()
                };
                let is_set = pattern.apply(PatternEdit::SetNoteStep { row, step, value });
                debug_assert!(is_set);
            }
        }
        for lane in self.lanes {
            let settings = RowSettings {
                step_count: lane.values.len() as u8,
                rate: straight(lane.every),
                direction: lane.direction,
                ..RowSettings::for_param(ParamSettings {
                    target: ParamTarget::Destination(pattern_target_index(lane.target)),
                    amount: Percent::from_percent(f32::from(lane.amount)),
                    glide: if lane.glide {
                        Percent::MAX
                    } else {
                        Percent::ZERO
                    },
                })
            };
            let row = add_row(&mut pattern, settings);
            for (step, &written) in (0..).zip(lane.values) {
                let value = ParamStep {
                    on: written != HOLD,
                    glide: lane.glide,
                    value: Percent::from_percent(f32::from(written.max(-100))),
                    ..ParamStep::default()
                };
                let is_set = pattern.apply(PatternEdit::SetParamStep { row, step, value });
                debug_assert!(is_set);
            }
        }
        pattern.repeat = PatternLoop {
            length: 16,
            restart_rows: false,
        };
        pattern
    }
}

const fn straight(value: NoteValue) -> Rate {
    Rate::new(value, RateFeel::Straight)
}

fn add_row(pattern: &mut Pattern, settings: RowSettings) -> u8 {
    let row = pattern.rows.len() as u8;
    let is_added = pattern.apply(PatternEdit::InsertRow { row, settings });
    debug_assert!(is_added);
    row
}
