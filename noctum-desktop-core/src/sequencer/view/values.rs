//! The settings of a step that the grid shows and changes, and how values are
//! written.

use noctum_core::sequencer::{
    NoteStep, ParamStep, ParamTarget, PatternRow, Percent, RowKind, RowSettings, RowSteps, Scale,
    StepLength, StepOffset, pattern::MAX_REPEATS,
};

use crate::{
    note_name::NoteNaming,
    sequencer::{SequencerHost, view::PITCH_INCREMENT},
};

/// What Shift with an arrow key changes.
const VELOCITY_INCREMENT: i16 = 5;
const LENGTH_INCREMENT: f32 = 0.25;
const OFFSET_INCREMENT: f32 = 5.0;
const CHANCE_INCREMENT: i16 = 5;
const VALUE_INCREMENT: f32 = 5.0;
/// How far up and down pitches are drawn, in semitones.
const DRAWN_PITCH: f32 = 12.0;
/// Height of the bar of the quietest note, of 1. It leaves room for text.
const QUIETEST_BAR: f32 = 0.4;

/// A setting of a note step, for the grid to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepValue {
    Velocity,
    Pitch,
    Length,
    Offset,
    Repeat,
    Chance,
}

impl StepValue {
    /// In the order of the number keys.
    const ALL: [Self; 6] = [
        Self::Velocity,
        Self::Pitch,
        Self::Length,
        Self::Offset,
        Self::Repeat,
        Self::Chance,
    ];

    /// Without the length, which a drum decides itself.
    const OF_DRUMS: [Self; 5] = [
        Self::Velocity,
        Self::Pitch,
        Self::Offset,
        Self::Repeat,
        Self::Chance,
    ];

    pub(super) const fn all(drums: bool) -> &'static [Self] {
        if drums { &Self::OF_DRUMS } else { &Self::ALL }
    }

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Velocity => "Velocity",
            Self::Pitch => "Pitch",
            Self::Length => "Length",
            Self::Offset => "Offset",
            Self::Repeat => "Repeat",
            Self::Chance => "Chance",
        }
    }

    pub(super) fn text(self, settings: &RowSettings, step: &NoteStep, drums: bool) -> String {
        match self {
            Self::Velocity => step.velocity.to_string(),
            Self::Pitch if drums => signed(f32::from(step.pitch)),
            Self::Pitch => played_note(settings, step),
            Self::Length => format!("{}", (step.length.steps() * 100.0).round() / 100.0),
            Self::Offset => match step.offset.percent().round() as i32 {
                0 => "0".to_owned(),
                percent => format!("{percent:+}%"),
            },
            Self::Repeat => format!("x{}", step.repeats),
            Self::Chance => format!("{}%", step.chance),
        }
    }

    /// The pattern brings the result into range.
    pub(super) fn change(self, step: &mut NoteStep, delta: i8) {
        match self {
            Self::Velocity => {
                let velocity = i16::from(step.velocity) + VELOCITY_INCREMENT * i16::from(delta);
                step.velocity = velocity.clamp(1, 127) as u8;
            }
            Self::Pitch => step.pitch = step.pitch.saturating_add(delta),
            Self::Length => {
                let length = next_multiple(step.length.steps(), LENGTH_INCREMENT, delta);
                step.length = StepLength::from_steps(length);
            }
            Self::Offset => {
                // Rounded, as an offset is not kept as an exact percentage.
                let percent = step.offset.percent().round();
                let percent = next_multiple(percent, OFFSET_INCREMENT, delta);
                step.offset = StepOffset::from_percent(percent);
            }
            Self::Repeat => step.repeats = step.repeats.saturating_add_signed(delta),
            Self::Chance => step.chance = changed_chance(step.chance, delta),
        }
    }

    /// Sets it to what `height` in the row stands for, from 0 to 1: the whole
    /// range, an octave up and down, or up to one step.
    pub(super) fn draw(
        self,
        settings: &RowSettings,
        scale: Option<Scale>,
        step: &mut NoteStep,
        height: f32,
    ) {
        match self {
            Self::Velocity => {
                let share = (height - QUIETEST_BAR) / (1.0 - QUIETEST_BAR);
                step.velocity = (share * 127.0).round().clamp(1.0, 127.0) as u8;
            }
            Self::Pitch => {
                step.pitch = ((height * 2.0 - 1.0) * DRAWN_PITCH).round() as i8;
                if let (RowKind::Note { note, fixed: false }, Some(scale)) = (settings.kind, scale)
                {
                    let nearest = scale.nearest(step.note(note));
                    step.pitch = (i16::from(nearest) - i16::from(note)) as i8;
                }
            }
            Self::Length => step.length = StepLength::from_steps((height * 20.0).round() / 20.0),
            Self::Offset => {
                let percent = round_to((height - 0.5) * 100.0, OFFSET_INCREMENT);
                step.offset = StepOffset::from_percent(percent);
            }
            Self::Repeat => {
                step.repeats = 1 + (height * f32::from(MAX_REPEATS - 1)).round() as u8;
            }
            Self::Chance => step.chance = drawn_chance(height),
        }
    }
}

/// A setting of a step of a parameter row, for the grid to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ParamValue {
    Value,
    Chance,
}

impl ParamValue {
    /// In the order of the number keys.
    pub(super) const ALL: [Self; 2] = [Self::Value, Self::Chance];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Value => "Value",
            Self::Chance => "Chance",
        }
    }

    /// `full` is what a full value of the row moves a pitch by.
    pub(super) fn text(self, full: Option<f32>, step: &ParamStep) -> String {
        match self {
            Self::Value => match full {
                Some(full) => signed(step.value.share() * full),
                None => percent_text(step.value.percent()),
            },
            Self::Chance => format!("{}%", step.chance),
        }
    }

    pub(super) fn change(self, full: Option<f32>, step: &mut ParamStep, delta: i8) {
        match self {
            Self::Value => {
                let (full, increment) = value_scale(full);
                // Rounded, as a value is not kept as an exact pitch.
                let value = (step.value.share() * full * 10.0).round() / 10.0;
                let value = next_multiple(value, increment, delta);
                step.value = Percent::from_percent(value / full * 100.0);
            }
            Self::Chance => step.chance = changed_chance(step.chance, delta),
        }
    }

    /// Sets it to what `height` in the row stands for, from 0 to 1.
    pub(super) fn draw(self, full: Option<f32>, step: &mut ParamStep, height: f32) {
        match self {
            Self::Value => {
                let (full, increment) = value_scale(full);
                let value = round_to((height * 2.0 - 1.0) * full, increment);
                step.value = Percent::from_percent(value / full * 100.0);
            }
            Self::Chance => step.chance = drawn_chance(height),
        }
    }
}

/// What a full value of a parameter row shows, and what its values change by.
fn value_scale(full: Option<f32>) -> (f32, f32) {
    match full {
        Some(full) => (full, PITCH_INCREMENT),
        None => (100.0, VALUE_INCREMENT),
    }
}

fn drawn_chance(height: f32) -> u8 {
    round_to(height * 100.0, f32::from(CHANCE_INCREMENT)) as u8
}

fn round_to(value: f32, increment: f32) -> f32 {
    (value / increment).round() * increment
}

fn changed_chance(chance: u8, delta: i8) -> u8 {
    let chance = i16::from(chance) + CHANCE_INCREMENT * i16::from(delta);
    chance.clamp(0, 100) as u8
}

/// The multiple of `increment` that lies `delta` of them from `value`, also
/// when `value` is between two.
fn next_multiple(value: f32, increment: f32, delta: i8) -> f32 {
    let units = value / increment;
    let units = if delta > 0 {
        units.floor()
    } else {
        units.ceil()
    };
    (units + f32::from(delta)) * increment
}

/// Steps that a note fills: its own and every other one it reaches into, up to
/// the last of `steps`. A drum fills only its own.
pub(super) fn note_steps(steps: &[NoteStep], step: usize, drums: bool) -> usize {
    if drums {
        return 1;
    }
    (steps[step].length.steps().ceil() as usize).min(steps.len() - step)
}

/// The step whose note fills `step` too, or that step itself.
pub(super) fn note_over(row: &PatternRow, step: usize, drums: bool) -> Option<usize> {
    let steps = row.note_steps();
    let steps = &steps[..steps.len().min(row.settings.step_count.into())];
    let start = steps.get(..=step)?.iter().rposition(|step| step.on)?;
    (start + note_steps(steps, start, drums) > step).then_some(start)
}

/// How high the bar of a note is, of 1.
pub(super) fn bar_height(velocity: u8) -> f32 {
    QUIETEST_BAR + (1.0 - QUIETEST_BAR) * f32::from(velocity) / 127.0
}

pub(super) fn is_on(row: &PatternRow, step: usize) -> bool {
    match &row.steps {
        RowSteps::Notes(steps) => steps[step].on,
        RowSteps::Params(steps) => steps[step].on,
    }
}

/// Semitones by which a full value of a row moves a pitch, or `None` if the row
/// moves something else or nothing.
pub(super) fn full_semitones(host: &impl SequencerHost, settings: &RowSettings) -> Option<f32> {
    let param = settings.param()?;
    let ParamTarget::Destination(destination) = param.target else {
        return None;
    };
    let semitones = host.destination(destination)?.semitones?;
    (param.amount != Percent::ZERO).then(|| param.amount.share() * semitones)
}

/// The name of the note that `step` plays, or how far it moves the keys.
pub(super) fn played_note(settings: &RowSettings, step: &NoteStep) -> String {
    match settings.kind {
        RowKind::Note { note, .. } => note_name(step.note(note)),
        RowKind::Gate => signed(f32::from(step.pitch)),
        RowKind::Param(_) => String::new(),
    }
}

/// What a row plays: a drum, or else a note.
pub(super) fn row_name(host: &impl SequencerHost, note: u8) -> String {
    let mut drums = host.drums().into_iter();
    let drum = drums.find(|drum| drum.note == note);
    drum.map_or_else(|| note_name(note), |drum| drum.name)
}

pub(super) fn note_name(note: u8) -> String {
    NoteNaming::Keyboard.name(i32::from(note))
}

pub(super) fn target_name(host: &impl SequencerHost, target: ParamTarget) -> String {
    match target {
        ParamTarget::Off => "No destination".to_owned(),
        ParamTarget::Destination(destination) => match host.destination(destination) {
            Some(destination) => destination.name.into_owned(),
            None => "Unknown destination".to_owned(),
        },
        ParamTarget::GlideTime { row } => format!("Glide time, row {}", row + 1),
    }
}

pub(super) fn glide_text(host: &impl SequencerHost, glide: Percent) -> String {
    let seconds = if glide > Percent::ZERO {
        host.glide_seconds(glide.share())
    } else {
        0.0
    };
    if seconds < 1.0 {
        format!("{:.0} ms", seconds * 1_000.0)
    } else {
        format!("{seconds:.1} s")
    }
}

pub(super) fn percent_text(percent: f32) -> String {
    signed(percent) + "%"
}

/// With a sign unless it is 0, and at most one decimal.
fn signed(value: f32) -> String {
    let tenths = (value * 10.0).round() / 10.0;
    if tenths == 0.0 {
        "0".to_owned()
    } else {
        format!("{tenths:+}")
    }
}
