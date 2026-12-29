//! Patterns as records. Their steps are packed: see [`row_messages`].

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

use noctum_core::{
    control::ModDestinationIndex,
    sequencer::{
        Direction, KeySettings, MAX_STEPS, NoteStep, NoteValue, ParamSettings, ParamStep,
        ParamTarget, Pattern, PatternName, PatternRow, Percent, Rate, RateFeel, RecordMode,
        RowKind, RowSettings, RowSteps, RunMode, Scale, ScaleKind, StepLength, StepOffset, Swing,
        Transpose,
    },
};

use crate::format::{Error, Omissions, PatternMessage, Row};

/// Steps of one record.
const RECORD_STEPS: usize = 64;
/// The layouts of the steps, by `step_format`.
const NOTE_STEPS: u32 = 1;
const PARAM_STEPS: u32 = 2;
const NOTE_STEP_BYTES: usize = 9;
const PARAM_STEP_BYTES: usize = 4;

/// Units of a [`Percent`] in one percent.
const PER_PERCENT: f32 = 125.0;
/// Units of a [`StepLength`] in one step.
const PER_STEP: f32 = 256.0;
/// Units of a [`StepOffset`] in a whole step.
const PER_OFFSET_STEP: f32 = 254.0;
/// Units of a [`Swing`] in one percent.
const PER_SWING_PERCENT: f32 = 12.0;

const RUN_MODES: [RunMode; 4] = [
    RunMode::Free,
    RunMode::KeyStart { rewind: false },
    RunMode::KeyStart { rewind: true },
    RunMode::KeyStep,
];
const RECORD_MODES: [RecordMode; 3] = [RecordMode::RowPerNote, RecordMode::Mono, RecordMode::Chord];

pub(crate) fn pattern_message(layer: u32, index: u32, pattern: &Pattern) -> PatternMessage {
    let mut message = PatternMessage::default();
    message.r#layer = layer;
    message.r#index = index;
    // It has room for any name.
    let _ = message.r#name.push_str(pattern.name.as_str());
    message.r#loop_length = pattern.repeat.length.into();
    message.r#free_rows = !pattern.repeat.restart_rows;
    message.r#run = position(&RUN_MODES, pattern.keys.run);
    message.r#transpose = pattern.keys.transpose == Transpose::On;
    if let Some(scale) = pattern.scale.scale {
        message.r#scale = position(&ScaleKind::ALL, scale.kind) + 1;
        message.r#scale_root = scale.root.into();
    }
    message.r#record_mode = position(&RECORD_MODES, pattern.record);
    message
}

pub(crate) fn read_pattern(message: &PatternMessage, pattern: &mut Pattern) -> Result<(), Error> {
    pattern.name = PatternName::new(&message.r#name);
    pattern.repeat.length = narrow(message.r#loop_length)?;
    pattern.repeat.restart_rows = !message.r#free_rows;
    pattern.keys = KeySettings {
        run: at(&RUN_MODES, message.r#run)?,
        transpose: if message.r#transpose {
            Transpose::On
        } else {
            Transpose::Off
        },
    };
    pattern.scale.scale = match message.r#scale.checked_sub(1) {
        Some(kind) => Some(Scale {
            root: narrow(message.r#scale_root)?,
            kind: at(&ScaleKind::ALL, kind)?,
        }),
        None => None,
    };
    pattern.record = at(&RECORD_MODES, message.r#record_mode)?;
    Ok(())
}

/// The records of a row. The first has its settings. The bytes of the steps
/// are a length, a mask of the steps that differ from an untouched one, and
/// then those steps: 9 bytes each in a note row, 4 in a parameter row.
pub(crate) fn row_messages(row: &PatternRow) -> impl Iterator<Item = Result<Row, Error>> + '_ {
    (0..MAX_STEPS)
        .step_by(RECORD_STEPS)
        .filter_map(move |first| {
            let mut message = if first == 0 {
                settings_message(&row.settings)
            } else {
                Row::default()
            };
            message.r#first_step = first as u32;
            match pack_steps(&row.steps, first, &mut message) {
                Ok(any) => (first == 0 || any).then_some(Ok(message)),
                Err(error) => Some(Err(error)),
            }
        })
}

fn settings_message(settings: &RowSettings) -> Row {
    let mut message = Row::default();
    match settings.kind {
        RowKind::Note { note, fixed } => {
            message.r#note = note.into();
            message.r#fixed = fixed;
        }
        RowKind::Gate => message.r#kind = 1,
        RowKind::Param(param) => {
            message.r#kind = 2;
            match param.target {
                ParamTarget::Off => {}
                ParamTarget::Destination(destination) => {
                    message.r#target = 1;
                    message.r#target_index = destination.0.into();
                }
                ParamTarget::GlideTime { row } => {
                    message.r#target = 2;
                    message.r#target_index = row.into();
                }
            }
            message.r#amount = percent_raw(param.amount).into();
            message.r#glide = percent_raw(param.glide).into();
        }
    }
    message.r#step_count = settings.step_count.into();
    message.r#rate = position(&NoteValue::ALL, settings.rate.value);
    message.r#feel = position(&RateFeel::ALL, settings.rate.feel);
    message.r#direction = position(&Direction::ALL, settings.direction);
    message.r#swing = libm::roundf((settings.swing.percent() - 50.0) * PER_SWING_PERCENT) as u32;
    message.r#muted = settings.muted;
    message
}

/// Appends the row, or returns `false` if it cannot be read or has no room.
pub(crate) fn read_row(
    message: &Row,
    pattern: &mut Pattern,
    omissions: &mut Omissions,
) -> Result<bool, Error> {
    let kind = match message.r#kind {
        0 => RowKind::Note {
            note: narrow(message.r#note)?,
            fixed: message.r#fixed,
        },
        1 => RowKind::Gate,
        2 => RowKind::Param(ParamSettings {
            target: match message.r#target {
                0 => ParamTarget::Off,
                1 => ParamTarget::Destination(ModDestinationIndex(narrow(message.r#target_index)?)),
                2 => ParamTarget::GlideTime {
                    row: narrow(message.r#target_index)?,
                },
                _ => return Err(Error::Unsupported),
            },
            amount: percent(message.r#amount)?,
            glide: percent(message.r#glide)?,
        }),
        _ => return Err(Error::Unsupported),
    };
    let expected = match kind {
        RowKind::Note { .. } | RowKind::Gate => NOTE_STEPS,
        RowKind::Param(_) => PARAM_STEPS,
    };
    if message.r#step_format != expected {
        omissions.rows = true;
        return Ok(false);
    }
    let mut row = PatternRow::new(RowSettings {
        kind,
        step_count: narrow(message.r#step_count)?,
        rate: Rate::new(
            at(&NoteValue::ALL, message.r#rate)?,
            at(&RateFeel::ALL, message.r#feel)?,
        ),
        direction: at(&Direction::ALL, message.r#direction)?,
        swing: Swing::from_percent(50.0 + message.r#swing as f32 / PER_SWING_PERCENT),
        muted: message.r#muted,
    });
    if usize::from(row.settings.step_count) > MAX_STEPS {
        omissions.steps = true;
        row.settings.step_count = MAX_STEPS as u8;
    }
    read_steps(message, &mut row, omissions)?;
    if pattern.rows.push(row).is_err() {
        omissions.rows = true;
        return Ok(false);
    }
    Ok(true)
}

/// Puts the steps of a record into their row.
pub(crate) fn read_steps(
    message: &Row,
    row: &mut PatternRow,
    omissions: &mut Omissions,
) -> Result<(), Error> {
    let first = message.r#first_step as usize;
    let Some((&length, rest)) = message.r#steps.split_first() else {
        return Ok(());
    };
    let (mask, mut steps) = rest.split_at_checked(length.into()).ok_or(Error::Damaged)?;
    let size = match message.r#step_format {
        NOTE_STEPS => NOTE_STEP_BYTES,
        PARAM_STEPS => PARAM_STEP_BYTES,
        _ => return Err(Error::Damaged),
    };
    for (index, _) in (0..mask.len() * 8)
        .map(|index| (index, mask[index / 8] & (1 << (index % 8)) != 0))
        .filter(|&(_, set)| set)
    {
        let (step, rest) = steps.split_at_checked(size).ok_or(Error::Damaged)?;
        steps = rest;
        let place = first.saturating_add(index);
        if place >= MAX_STEPS {
            omissions.steps = true;
            continue;
        }
        match &mut row.steps {
            RowSteps::Notes(notes) if size == NOTE_STEP_BYTES => notes[place] = note_step(step),
            RowSteps::Params(params) if size == PARAM_STEP_BYTES => {
                params[place] = param_step(step);
            }
            _ => return Err(Error::Damaged),
        }
    }
    Ok(())
}

fn pack_steps(steps: &RowSteps, first: usize, message: &mut Row) -> Result<bool, Error> {
    let mut mask = [0u8; RECORD_STEPS / 8];
    let mut packed = heapless::Vec::<u8, { RECORD_STEPS * NOTE_STEP_BYTES }>::new();
    let end = (first + RECORD_STEPS).min(MAX_STEPS);
    let full = |_| Error::Full;
    match steps {
        RowSteps::Notes(steps) => {
            message.r#step_format = NOTE_STEPS;
            for (index, step) in steps[first..end].iter().enumerate() {
                if *step != NoteStep::default() {
                    mask[index / 8] |= 1 << (index % 8);
                    packed.extend_from_slice(&note_bytes(step)).map_err(full)?;
                }
            }
        }
        RowSteps::Params(steps) => {
            message.r#step_format = PARAM_STEPS;
            for (index, step) in steps[first..end].iter().enumerate() {
                if *step != ParamStep::default() {
                    mask[index / 8] |= 1 << (index % 8);
                    packed.extend_from_slice(&param_bytes(step)).map_err(full)?;
                }
            }
        }
    }
    let used = mask
        .iter()
        .rposition(|&bits| bits != 0)
        .map_or(0, |i| i + 1);
    if used == 0 {
        return Ok(false);
    }
    let bytes = &mut message.r#steps;
    let overflow = |_| Error::Full;
    bytes.push(used as u8).map_err(overflow)?;
    bytes
        .extend_from_slice(&mask[..used])
        .map_err(|_| Error::Full)?;
    bytes.extend_from_slice(&packed).map_err(|_| Error::Full)?;
    Ok(true)
}

fn note_bytes(step: &NoteStep) -> [u8; NOTE_STEP_BYTES] {
    let [low, high] = (libm::roundf(step.length.steps() * PER_STEP) as u16).to_le_bytes();
    let offset = libm::roundf(step.offset.percent() * PER_OFFSET_STEP / 100.0) as i8;
    [
        u8::from(step.on) | u8::from(step.slide) << 1,
        step.velocity,
        step.pitch as u8,
        low,
        high,
        offset as u8,
        step.repeats,
        step.ramp as u8,
        step.chance,
    ]
}

/// From [`NOTE_STEP_BYTES`] bytes.
fn note_step(bytes: &[u8]) -> NoteStep {
    let length = u16::from_le_bytes([bytes[3], bytes[4]]);
    NoteStep {
        on: bytes[0] & 1 != 0,
        slide: bytes[0] & 2 != 0,
        velocity: bytes[1],
        pitch: bytes[2] as i8,
        length: StepLength::from_steps(f32::from(length) / PER_STEP),
        offset: StepOffset::from_percent(f32::from(bytes[5] as i8) * 100.0 / PER_OFFSET_STEP),
        repeats: bytes[6],
        ramp: bytes[7] as i8,
        chance: bytes[8],
    }
}

fn param_bytes(step: &ParamStep) -> [u8; PARAM_STEP_BYTES] {
    let [low, high] = percent_raw(step.value).to_le_bytes();
    [
        u8::from(step.on) | u8::from(step.glide) << 1,
        low,
        high,
        step.chance,
    ]
}

/// From [`PARAM_STEP_BYTES`] bytes.
fn param_step(bytes: &[u8]) -> ParamStep {
    ParamStep {
        on: bytes[0] & 1 != 0,
        glide: bytes[0] & 2 != 0,
        value: Percent::from_percent(
            f32::from(i16::from_le_bytes([bytes[1], bytes[2]])) / PER_PERCENT,
        ),
        chance: bytes[3],
    }
}

fn percent_raw(percent: Percent) -> i16 {
    libm::roundf(percent.percent() * PER_PERCENT) as i16
}

fn percent(raw: i32) -> Result<Percent, Error> {
    let raw = i16::try_from(raw).map_err(|_| Error::Damaged)?;
    Ok(Percent::from_percent(f32::from(raw) / PER_PERCENT))
}

fn narrow<T: TryFrom<u32>>(value: u32) -> Result<T, Error> {
    T::try_from(value).map_err(|_| Error::Damaged)
}

/// The number of `value` in `list`, which has all values of its type.
fn position<T: PartialEq>(list: &[T], value: T) -> u32 {
    list.iter().position(|item| *item == value).unwrap_or(0) as u32
}

fn at<T: Copy>(list: &[T], index: u32) -> Result<T, Error> {
    let index: usize = narrow(index)?;
    list.get(index).copied().ok_or(Error::Unsupported)
}
