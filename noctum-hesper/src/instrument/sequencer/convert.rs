//! The sequences of a Rev2 program as patterns, and back.
//!
//! Every sequence of the Rev2 has a pattern that plays the same. The other way
//! only some do: a pattern goes to a Rev2 if it plays exactly the same there,
//! and [`Misfit`] says why it does not.

use heapless::Vec;

use noctum_core::{
    ClockDivision,
    sequencer::{
        BankEdit, Direction, KeySettings, MAX_LOOP_LENGTH, MAX_PITCH_OFFSET, NoteStep, NoteValue,
        ParamSettings, ParamStep, ParamTarget, Pattern, PatternBank, PatternEdit, PatternLoop,
        PatternRow, Percent, Rate, RateFeel, RecordMode, RowKind, RowSettings, RunMode, StepLength,
        StepOffset, Swing, Transpose,
    },
};

use crate::instrument::{
    GatedDestination, GatedSequence, GatedSequencerMode, GatedStep, LayerSequence, ModDestination,
    PolyLaneStep, PolyNote, PolySequence, PolyVelocity, SequencerType,
    sequencer::model::{GATED_STEP_COUNT, GATED_TRACK_COUNT, POLY_LANE_COUNT, POLY_STEP_COUNT},
};

/// Largest value of a gated step.
const GATED_VALUE_MAX: u8 = 125;
/// The note of a row whose steps reach every MIDI note.
const NOTE_WITH_FULL_REACH: u8 = 64;

/// Fills `bank` with the sequences of a program whose clock divide is
/// `division`: the gated one, then the polyphonic one. One without steps is
/// left out unless it is selected.
pub fn write_patterns(sequence: &LayerSequence, division: ClockDivision, bank: &mut PatternBank) {
    bank.clear();
    let is_gated = sequence.sequencer_type == SequencerType::Gated;
    let has_gated = has_steps(sequence, SequencerType::Gated);
    let has_poly = has_steps(sequence, SequencerType::Polyphonic);
    if has_gated {
        write_gated(sequence, division, bank.selected_mut());
    }
    let poly = match (has_gated, has_poly) {
        (false, _) if is_gated && has_poly => 1,
        (true, _) if !is_gated || has_poly => 1,
        _ => 0,
    };
    if poly == 1 {
        bank.apply(BankEdit::Insert { pattern: 1 });
    }
    if has_poly && let Some(pattern) = bank.get_mut(poly) {
        write_poly(sequence, division, pattern);
    }
    if !is_gated {
        bank.apply(BankEdit::Select {
            pattern: poly,
            now: true,
        });
    }
}

/// What a real Rev2 gets of `bank`: the selected pattern and, for the other
/// kind of sequence, the first that fits. If the selected one does not fit, its
/// sequence is empty, and the reason comes with it.
pub fn rev2_sequence(
    bank: &PatternBank,
    division: ClockDivision,
) -> (LayerSequence, Option<Misfit>) {
    let mut sequence = LayerSequence::default();
    let selected = bank.selected();
    let mut misfit = None;
    let first_of = |kind, sequence: &mut LayerSequence| {
        let mut patterns = bank.patterns().iter();
        patterns.any(|pattern| {
            kind_of(pattern) == Some(kind) && read(pattern, kind, division, sequence).is_ok()
        })
    };
    match kind_of(selected) {
        Some(kind) => {
            sequence.sequencer_type = kind;
            misfit = read(selected, kind, division, &mut sequence).err();
            let _ = first_of(kind.other(), &mut sequence);
        }
        // Nothing is to play, so a sequence that is left empty is selected.
        None => {
            if first_of(SequencerType::Polyphonic, &mut sequence) {
                sequence.sequencer_type = SequencerType::Gated;
            } else {
                let _ = first_of(SequencerType::Gated, &mut sequence);
            }
        }
    }
    (sequence, misfit)
}

/// Puts one of the two sequences into `pattern`, in place of the rows that play.
/// Its name and its muted rows stay, as a Rev2 does not know them. A muted row
/// goes if the sequence now has values for its track.
pub fn write_pattern(
    sequence: &LayerSequence,
    kind: SequencerType,
    division: ClockDivision,
    pattern: &mut Pattern,
) {
    let rows = core::mem::take(&mut pattern.rows);
    let (repeat, record) = (pattern.repeat, pattern.record);
    let name = pattern.name;
    pattern.clear();
    pattern.name = name;
    let has_steps = has_steps(sequence, kind);
    if has_steps || rows.iter().any(|row| row.settings.muted) {
        match kind {
            SequencerType::Gated => write_gated(sequence, division, pattern),
            SequencerType::Polyphonic => write_poly(sequence, division, pattern),
        }
        if !has_steps {
            pattern.repeat = repeat;
        }
        if !rows.is_empty() {
            pattern.record = record;
        }
        put_muted_rows_back(&rows, division, pattern);
    }
}

/// Puts the muted ones of `rows`, which a pattern had before it was written,
/// back in their places.
fn put_muted_rows_back(rows: &[PatternRow], division: ClockDivision, pattern: &mut Pattern) {
    let rate_and_swing = |row: &PatternRow| (row.settings.rate, row.settings.swing);
    let is_param = |row: &PatternRow| matches!(row.settings.kind, RowKind::Param(_));
    let played = rows.iter().find(|row| !row.settings.muted);
    let played = played.map(rate_and_swing);
    for (index, row) in rows.iter().enumerate() {
        if !row.settings.muted {
            continue;
        }
        let mut settings = row.settings;
        let is_note = matches!(settings.kind, RowKind::Note { .. });
        // Those of a gated sequence have the rate of the clock divide, muted or
        // not.
        if !is_note || played == Some(rate_and_swing(row)) {
            (settings.rate, settings.swing) = rate_of(division);
        }
        if is_param(row) {
            settings.step_count = settings.step_count.min(GATED_STEP_COUNT as u8);
            let track = rows[..index].iter().filter(|row| is_param(row)).count();
            let new = pattern.rows.iter_mut().filter(|row| is_param(row));
            if let Some(new) = new.skip(track).next() {
                let has_value = |step: &ParamStep| step.on && step.value != Percent::ZERO;
                if !new.param_steps().iter().any(has_value) {
                    settings.kind = new.settings.kind;
                    new.settings = settings;
                    new.steps = row.steps.clone();
                }
                continue;
            }
        }
        let index = index.min(pattern.rows.len());
        let row_number = index as u8;
        let insert = PatternEdit::InsertRow {
            row: row_number,
            settings,
        };
        if pattern.apply(insert) {
            pattern.rows[index].steps = row.steps.clone();
        }
    }
}

/// The pattern that is this sequence on a real Rev2, which must play exactly
/// the same: the selected one or else the first.
pub fn pattern_of(bank: &PatternBank, kind: SequencerType, division: ClockDivision) -> Option<u8> {
    let fits = |pattern: &Pattern| {
        kind_of(pattern) == Some(kind)
            && read(pattern, kind, division, &mut LayerSequence::default()).is_ok()
    };
    if fits(bank.selected()) {
        return Some(bank.selected_index());
    }
    let index = bank.patterns().iter().position(fits)?;
    Some(index as u8)
}

/// Puts one of the two sequences into its pattern, and leaves those that a Rev2
/// cannot play as they are. Without a pattern of its own the sequence gets an
/// empty one, or a new one at the end. Returns the pattern, or `None` if there
/// is nothing to write or no room for it.
pub fn replace_sequence(
    sequence: &LayerSequence,
    kind: SequencerType,
    division: ClockDivision,
    bank: &mut PatternBank,
) -> Option<u8> {
    let is_empty = |pattern: &Pattern| pattern.rows.is_empty();
    let index = if let Some(index) = pattern_of(bank, kind, division) {
        index
    } else if !has_steps(sequence, kind) {
        return None;
    } else if is_empty(bank.selected()) {
        bank.selected_index()
    } else if let Some(index) = bank.patterns().iter().position(is_empty) {
        index as u8
    } else {
        let index = bank.patterns().len() as u8;
        bank.apply(BankEdit::Insert { pattern: index });
        index
    };
    write_pattern(sequence, kind, division, bank.get_mut(index)?);
    Some(index)
}

/// Why a pattern does not play the same on a Rev2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misfit {
    MixedRows,
    Rate,
    StepCount,
    Loop,
    Direction,
    Transpose,
    /// A gated sequence plays only with keys.
    RunsFree,
    /// A polyphonic sequence plays only with the transport.
    RunsWithKeys,
    StepSettings,
    NoteLength,
    TooManyNotes,
    TooManyParams,
    Amount,
    Value,
    Glide,
    Gate,
}

impl Misfit {
    /// As the end of a sentence about the pattern.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::MixedRows => "it has note rows together with parameter or gate rows",
            Self::Rate => "a row does not have the rate and swing of the clock divide",
            Self::StepCount => "it has more steps than a Rev2 sequence",
            Self::Loop => "its loop does not end with a step",
            Self::Direction => "a row does not play forward",
            Self::Transpose => "keys transpose it",
            Self::RunsFree => "its parameter or gate rows play without a key",
            Self::RunsWithKeys => "keys start or step its notes",
            Self::StepSettings => "a step has a setting that the Rev2 does not",
            Self::NoteLength => "a note is neither half a step long nor two or more whole steps",
            Self::TooManyNotes => "it plays more than six notes at a time",
            Self::TooManyParams => "it has more than four parameter rows",
            Self::Amount => "a parameter row has an amount other than 100 %",
            Self::Value => "a value is negative or between two of the Rev2's 125 steps",
            Self::Glide => "only rows 1 and 3 can glide, by the values of rows 2 and 4",
            Self::Gate => "its gate row does not open with the steps of the first parameter row",
        }
    }
}

/// The rate and swing of the steps that `division` makes.
pub fn rate_of(division: ClockDivision) -> (Rate, Swing) {
    use ClockDivision as Division;
    use NoteValue::{Eighth, Half, Quarter, Sixteenth, SixtyFourth, ThirtySecond};

    let value = match division {
        Division::Half => Half,
        Division::Quarter => Quarter,
        Division::Eighth
        | Division::EighthHalfSwing
        | Division::EighthSwing
        | Division::EighthTriplet => Eighth,
        Division::Sixteenth
        | Division::SixteenthHalfSwing
        | Division::SixteenthSwing
        | Division::SixteenthTriplet => Sixteenth,
        Division::ThirtySecond | Division::ThirtySecondTriplet => ThirtySecond,
        Division::SixtyFourthTriplet => SixtyFourth,
    };
    let feel = match division {
        Division::EighthTriplet | Division::SixteenthTriplet | Division::ThirtySecondTriplet => {
            RateFeel::Triplet
        }
        // The Rev2 makes 16 of its "64 triplets" a beat.
        _ => RateFeel::Straight,
    };
    let swing = match division {
        Division::EighthHalfSwing | Division::SixteenthHalfSwing => {
            Swing::from_percent(175.0 / 3.0)
        }
        Division::EighthSwing | Division::SixteenthSwing => Swing::from_percent(200.0 / 3.0),
        _ => Swing::NONE,
    };
    (Rate::new(value, feel), swing)
}

fn write_gated(sequence: &LayerSequence, division: ClockDivision, pattern: &mut Pattern) {
    let tracks = &sequence.gated.tracks;
    let lengths: [_; GATED_TRACK_COUNT] = core::array::from_fn(|track| {
        let steps = &tracks[track].steps[..usize::from(sequence.gated_length)];
        let end = steps.iter().position(|step| *step == GatedStep::Reset);
        end.unwrap_or(steps.len()) as u8
    });
    let longest = lengths.into_iter().max().unwrap_or(1);
    pattern.repeat = free_loop(longest, division);
    let has_gate = sequence.gated_mode.gates_envelopes() && lengths[0] > 0;
    pattern.keys = KeySettings {
        run: match sequence.gated_mode {
            GatedSequencerMode::KeyStep => RunMode::KeyStep,
            mode => RunMode::KeyStart {
                rewind: mode.resets_on_key(),
            },
        },
        transpose: Transpose::Off,
    };
    let mut row = 0;
    if has_gate {
        insert_row(pattern, row, RowKind::Gate, lengths[0], division);
        for (step, value) in tracks[0].steps.iter().enumerate() {
            let value = NoteStep {
                on: matches!(value, GatedStep::Value(_)),
                velocity: 127,
                length: StepLength::HALF,
                ..NoteStep::default()
            };
            set_note(pattern, row, step, value);
        }
        row += 1;
    }
    let first = row;
    let is_used =
        |track: &usize| lengths[*track] > 0 || tracks[*track].destination != GatedDestination::Off;
    let used = (0..GATED_TRACK_COUNT).rev().find(is_used);
    for track in 0..used.map_or(0, |last| last + 1) {
        let slews = track % 2 == 1 && tracks[track].destination == GatedDestination::Slew;
        let is_slewed = track % 2 == 0 && tracks[track + 1].destination == GatedDestination::Slew;
        let param = ParamSettings {
            target: match tracks[track].destination.modulation() {
                _ if slews => ParamTarget::GlideTime {
                    row: first + track as u8 - 1,
                },
                Some(destination) if destination != ModDestination::Off => {
                    ParamTarget::Destination(destination.into())
                }
                _ => ParamTarget::Off,
            },
            ..ParamSettings::default()
        };
        insert_row(
            pattern,
            row,
            RowKind::Param(param),
            lengths[track],
            division,
        );
        for (step, value) in tracks[track].steps.iter().enumerate() {
            let GatedStep::Value(value) = *value else {
                continue;
            };
            pattern.apply(PatternEdit::SetParamStep {
                row,
                step: step as u8,
                value: ParamStep {
                    // A track that resets at once plays nothing.
                    on: lengths[track] > 0,
                    glide: is_slewed,
                    value: percent_of(value),
                    ..ParamStep::default()
                },
            });
        }
        row += 1;
    }
}

fn write_poly(sequence: &LayerSequence, division: ClockDivision, pattern: &mut Pattern) {
    pattern.repeat = free_loop(sequence.poly_length, division);
    pattern.record = RecordMode::Chord;
    let mut row = 0;
    for lane in 0..POLY_LANE_COUNT {
        let notes = lane_notes(sequence, lane);
        let Some(first) = notes.first() else {
            continue;
        };
        let reach = MAX_PITCH_OFFSET.unsigned_abs();
        let base = if notes
            .iter()
            .all(|note| note.note.abs_diff(first.note) <= reach)
        {
            first.note
        } else {
            NOTE_WITH_FULL_REACH
        };
        let kind = RowKind::note(base);
        insert_row(pattern, row, kind, sequence.poly_length, division);
        for note in &notes {
            let value = NoteStep {
                on: true,
                velocity: note.velocity,
                pitch: (i16::from(note.note) - i16::from(base)) as i8,
                length: match note.ties {
                    0 => StepLength::HALF,
                    ties => StepLength::from_steps(1.0 + f32::from(ties)),
                },
                ..NoteStep::default()
            };
            set_note(pattern, row, note.step, value);
        }
        row += 1;
    }
}

fn has_steps(sequence: &LayerSequence, kind: SequencerType) -> bool {
    match kind {
        SequencerType::Gated => sequence.gated.has_steps(),
        SequencerType::Polyphonic => poly_notes(sequence).next().is_some(),
    }
}

struct LaneNote {
    lane: usize,
    step: usize,
    note: u8,
    velocity: u8,
    /// Steps after it that hold it.
    ties: u8,
}

fn lane_notes(sequence: &LayerSequence, lane: usize) -> Vec<LaneNote, POLY_STEP_COUNT> {
    let notes = poly_notes(sequence);
    notes.filter(|note| note.lane == lane).collect()
}

/// The notes that the polyphonic sequence plays, step by step.
fn poly_notes(sequence: &LayerSequence) -> impl Iterator<Item = LaneNote> + '_ {
    let length = usize::from(sequence.poly_length).clamp(1, POLY_STEP_COUNT);
    let steps = &sequence.poly.steps[..length];
    let lanes = (0..length).flat_map(|step| (0..POLY_LANE_COUNT).map(move |lane| (step, lane)));
    lanes.filter_map(move |(step, lane)| {
        let PolyLaneStep {
            note: PolyNote::Note(note),
            velocity: PolyVelocity::Velocity(velocity),
        } = steps[step].lanes[lane]
        else {
            return None;
        };
        let after = (1..length).map(|after| &steps[(step + after) % length]);
        let ties = after.take_while(|step| step.is_tied(lane)).count() as u8;
        Some(LaneNote {
            lane,
            step,
            note,
            velocity,
            ties,
        })
    })
}

fn insert_row(
    pattern: &mut Pattern,
    row: u8,
    kind: RowKind,
    step_count: u8,
    division: ClockDivision,
) {
    let (rate, swing) = rate_of(division);
    let settings = RowSettings {
        kind,
        step_count: step_count.max(1),
        rate,
        swing,
        ..RowSettings::default()
    };
    pattern.apply(PatternEdit::InsertRow { row, settings });
}

fn set_note(pattern: &mut Pattern, row: u8, step: usize, value: NoteStep) {
    let step = step as u8;
    pattern.apply(PatternEdit::SetNoteStep { row, step, value });
}

/// A loop that its rows ignore, as long as `steps` steps if that is whole
/// sixteenth notes.
fn free_loop(steps: u8, division: ClockDivision) -> PatternLoop {
    let (rate, _) = rate_of(division);
    let sixteenths = libm::ceilf(rate.sixteenths() * f32::from(steps)) as u16;
    PatternLoop {
        length: sixteenths.clamp(1, MAX_LOOP_LENGTH),
        restart_rows: false,
    }
}

fn percent_of(value: u8) -> Percent {
    Percent::from_percent(f32::from(value) * 100.0 / f32::from(GATED_VALUE_MAX))
}

/// The kind of sequence that a pattern could be, or `None` for one without
/// rows.
/// Which of the two sequences a pattern is like. An empty one is like neither.
pub fn kind_of(pattern: &Pattern) -> Option<SequencerType> {
    if pattern.rows.is_empty() {
        return None;
    }
    let mut rows = pattern.rows.iter();
    let has_notes = rows.any(|row| matches!(row.settings.kind, RowKind::Note { .. }));
    Some(if has_notes {
        SequencerType::Polyphonic
    } else {
        SequencerType::Gated
    })
}

/// Writes one half of `sequence`, or leaves it as it is.
fn read(
    pattern: &Pattern,
    kind: SequencerType,
    division: ClockDivision,
    sequence: &mut LayerSequence,
) -> Result<(), Misfit> {
    match kind {
        SequencerType::Gated => read_gated(pattern, division, sequence),
        SequencerType::Polyphonic => read_poly(pattern, division, sequence),
    }
}

/// Writes the gated half of `sequence`, or leaves it as it is.
fn read_gated(
    pattern: &Pattern,
    division: ClockDivision,
    sequence: &mut LayerSequence,
) -> Result<(), Misfit> {
    let KeySettings { run, transpose } = pattern.keys;
    if transpose != Transpose::Off {
        return Err(Misfit::Transpose);
    }
    let rewinds = match run {
        RunMode::Free => return Err(Misfit::RunsFree),
        RunMode::KeyStart { rewind } => rewind,
        RunMode::KeyStep => false,
    };
    let mut params = heapless::Vec::<_, GATED_TRACK_COUNT>::new();
    let mut gate = None;
    for (index, row) in pattern.rows.iter().enumerate() {
        match row.settings.kind {
            RowKind::Note { .. } => return Err(Misfit::MixedRows),
            RowKind::Gate => gate = Some(row).filter(|row| !row.settings.muted),
            RowKind::Param(settings) => {
                let row = (index, settings, row);
                params.push(row).map_err(|_| Misfit::TooManyParams)?;
            }
        }
    }
    let gate = gate.map(|row| Track::of(row, pattern, division));
    let gate = gate.transpose()?;
    let mut gated = GatedSequence::default();
    let mut lengths = [0; GATED_TRACK_COUNT];
    for (track, (_, settings, row)) in params.iter().enumerate() {
        let glided_by = params.get(track + 1).filter(|(_, settings, _)| {
            matches!(settings.target, ParamTarget::GlideTime { row } if usize::from(row) == params[track].0)
        });
        let target = &mut gated.tracks[track];
        target.destination = match settings.target {
            ParamTarget::Off => GatedDestination::Off,
            ParamTarget::Destination(destination) => match destination.try_into() {
                Ok(ModDestination::Off) | Err(_) => GatedDestination::Off,
                Ok(destination) => GatedDestination::Modulation(destination),
            },
            ParamTarget::GlideTime { row } => {
                let glides = track % 2 == 1 && usize::from(row) == params[track - 1].0;
                glides
                    .then_some(GatedDestination::Slew)
                    .ok_or(Misfit::Glide)?
            }
        };
        if target.destination != GatedDestination::Off && settings.amount != Percent::MAX {
            return Err(Misfit::Amount);
        }
        let played = Track::of(row, pattern, division)?;
        let on = |step: usize| Some(played.param(step)).filter(|step| step.on);
        if row.settings.muted || (0..played.length).all(|step| on(step).is_none()) {
            continue;
        }
        lengths[track] = played.length;
        let mut before = None;
        for (step, target) in target.steps.iter_mut().enumerate().take(played.length) {
            let value = on(step).map(|value| {
                if value.chance < 100 {
                    return Err(Misfit::StepSettings);
                }
                if value.glide != glided_by.is_some() || settings.glide != Percent::ZERO {
                    return Err(Misfit::Glide);
                }
                raw_of(value.value).ok_or(Misfit::Value)
            });
            let value = value.transpose()?;
            before = value.or(before);
            *target = match (value, before) {
                (Some(value), _) => GatedStep::Value(value),
                // Only track 1 is known to have rests. The same value again
                // changes nothing.
                (None, Some(value)) if track > 0 => GatedStep::Value(value),
                _ => GatedStep::Rest,
            };
        }
    }
    let mode = match (run, &gate) {
        (RunMode::KeyStep, None) if lengths[0] > 0 => return Err(Misfit::Gate),
        (RunMode::KeyStep, _) => GatedSequencerMode::KeyStep,
        (_, Some(_)) if rewinds => GatedSequencerMode::Normal,
        (_, Some(_)) => GatedSequencerMode::NoReset,
        (_, None) if rewinds => GatedSequencerMode::NoGate,
        (_, None) => GatedSequencerMode::NoGateNoReset,
    };
    if let Some(gate) = gate {
        if lengths[0] == 0 {
            gated.tracks[0].steps[..gate.length].fill(GatedStep::Rest);
        } else if lengths[0] != gate.length {
            return Err(Misfit::Gate);
        }
        let has_values = matches!(params.first(), Some((_, _, row)) if !row.settings.muted
            && gated.tracks[0].steps.iter().any(|step| matches!(step, GatedStep::Value(_))));
        let mut before = (!has_values).then_some(0);
        for (step, target) in gated.tracks[0].steps[..gate.length].iter_mut().enumerate() {
            let note = gate.note(step);
            if note.on {
                let plain = NoteStep {
                    on: true,
                    velocity: 127,
                    length: note.length,
                    ..NoteStep::default()
                };
                if note != plain {
                    return Err(Misfit::StepSettings);
                }
                if run != RunMode::KeyStep && note.length != StepLength::HALF {
                    return Err(Misfit::NoteLength);
                }
            }
            match *target {
                GatedStep::Value(value) if note.on => before = Some(value),
                GatedStep::Value(_) => return Err(Misfit::Gate),
                _ if note.on => *target = GatedStep::Value(before.ok_or(Misfit::Gate)?),
                _ => {}
            }
        }
    }
    sequence.gated = gated;
    sequence.gated_mode = mode;
    sequence.gated_length = GATED_STEP_COUNT as u8;
    Ok(())
}

/// Writes the polyphonic half of `sequence`, or leaves it as it is.
fn read_poly(
    pattern: &Pattern,
    division: ClockDivision,
    sequence: &mut LayerSequence,
) -> Result<(), Misfit> {
    if pattern.keys.run != RunMode::Free {
        return Err(Misfit::RunsWithKeys);
    }
    if pattern.keys.transpose != Transpose::Off {
        return Err(Misfit::Transpose);
    }
    let mut length = 1;
    for row in &pattern.rows {
        if !matches!(row.settings.kind, RowKind::Note { .. }) {
            return Err(Misfit::MixedRows);
        }
        if !row.settings.muted {
            check_row(row, division)?;
            length = common_multiple(length, usize::from(row.settings.step_count));
        }
    }
    let length = match restart_after(pattern, division)? {
        Some(restart) if !restart.is_multiple_of(length) => restart,
        _ => length,
    };
    if length > POLY_STEP_COUNT {
        return Err(Misfit::StepCount);
    }
    let mut poly = PolySequence::default();
    // Steps that have a note or a tie, one bit each.
    let mut taken = [0_u64; POLY_LANE_COUNT];
    let mut last_lane = 0;
    for row in pattern.rows.iter().filter(|row| !row.settings.muted) {
        let RowKind::Note { note: base, fixed } = row.settings.kind else {
            continue;
        };
        let track = Track { row, length };
        for start in (0..length).filter(|step| track.note(*step).on) {
            let step = track.note(start);
            let is_plain = step.offset == StepOffset::NONE
                && !step.slide
                && step.repeats == 1
                && step.chance == 100;
            if !is_plain {
                return Err(Misfit::StepSettings);
            }
            let until_next = (1..length).find(|after| track.note((start + after) % length).on);
            let until_next = until_next.unwrap_or(length);
            let steps = if step.length == StepLength::HALF {
                1
            } else {
                let whole = step.length.steps() as usize;
                let is_cut = step.length.steps() >= until_next as f32;
                if until_next.min(whole) < 2
                    || !(is_cut || step.length == StepLength::from_steps(whole as f32))
                {
                    return Err(Misfit::NoteLength);
                }
                whole.min(until_next)
            };
            let mask = (0..steps).fold(0_u64, |mask, step| mask | 1 << ((start + step) % length));
            let lanes = (0..POLY_LANE_COUNT).map(|lane| (last_lane + lane) % POLY_LANE_COUNT);
            let mut free = lanes.filter(|&lane| taken[lane] & mask == 0);
            let lane = free.next().ok_or(Misfit::TooManyNotes)?;
            last_lane = lane;
            taken[lane] |= mask;
            let note = if fixed {
                step.note(base)
            } else {
                let scale = &pattern.scale;
                scale.played_note(step.note(base), Transpose::Off, base)
            };
            let velocity = PolyVelocity::Velocity(step.velocity);
            poly.steps[start].lanes[lane] = PolyLaneStep {
                note: PolyNote::Note(note),
                velocity,
            };
            for tie in 1..steps {
                poly.steps[(start + tie) % length].lanes[lane] = PolyLaneStep {
                    note: PolyNote::Tie,
                    velocity,
                };
            }
        }
        last_lane = (last_lane + 1) % POLY_LANE_COUNT;
    }
    // A tie on the first lane would hold the lanes that are empty.
    for step in &mut poly.steps[..length] {
        if step.lanes[0].note == PolyNote::Tie {
            for lane in &mut step.lanes {
                if lane.velocity == PolyVelocity::Reset {
                    lane.velocity = PolyVelocity::Rest;
                }
            }
        }
    }
    sequence.poly = poly;
    sequence.poly_length = length as u8;
    Ok(())
}

/// What a row plays until all begins again.
struct Track<'a> {
    row: &'a PatternRow,
    length: usize,
}

impl<'a> Track<'a> {
    /// The track of a gated sequence that `row` could be.
    fn of(row: &'a PatternRow, pattern: &Pattern, division: ClockDivision) -> Result<Self, Misfit> {
        check_row(row, division)?;
        let own = usize::from(row.settings.step_count);
        let length = match restart_after(pattern, division)? {
            Some(restart) if !restart.is_multiple_of(own) => restart,
            _ => own,
        };
        if length > GATED_STEP_COUNT {
            return Err(Misfit::StepCount);
        }
        Ok(Self { row, length })
    }

    fn note(&self, step: usize) -> NoteStep {
        self.row.note_steps()[step % usize::from(self.row.settings.step_count)]
    }

    fn param(&self, step: usize) -> ParamStep {
        self.row.param_steps()[step % usize::from(self.row.settings.step_count)]
    }
}

fn check_row(row: &PatternRow, division: ClockDivision) -> Result<(), Misfit> {
    if row.settings.direction != Direction::Forward {
        return Err(Misfit::Direction);
    }
    if (row.settings.rate, row.settings.swing) != rate_of(division) {
        return Err(Misfit::Rate);
    }
    Ok(())
}

/// The steps after which the loop takes the rows back to their start, if it
/// does.
fn restart_after(pattern: &Pattern, division: ClockDivision) -> Result<Option<usize>, Misfit> {
    if !pattern.repeat.restart_rows || pattern.keys.run == RunMode::KeyStep {
        return Ok(None);
    }
    let (rate, swing) = rate_of(division);
    let steps = f32::from(pattern.repeat.length) / rate.sixteenths();
    let whole = libm::roundf(steps);
    // With swing, the first step after an odd number would be short.
    if (steps - whole).abs() > 1.0e-3 || whole < 1.0 || (swing != Swing::NONE && whole % 2.0 != 0.0)
    {
        return Err(Misfit::Loop);
    }
    Ok(Some(whole as usize))
}

fn common_multiple(a: usize, b: usize) -> usize {
    let (mut divisor, mut rest) = (a, b);
    while rest != 0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    a / divisor * b
}

fn raw_of(value: Percent) -> Option<u8> {
    let raw = libm::roundf(value.share() * f32::from(GATED_VALUE_MAX));
    (raw >= 0.0 && percent_of(raw as u8) == value).then_some(raw as u8)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use noctum_core::sequencer::PatternName;

    use crate::instrument::{GatedTrack, PolyStep};

    use super::*;

    #[test]
    fn a_gated_sequence_comes_back_the_same() {
        use GatedStep::{Reset, Rest, Value};
        let mut sequence = gated();
        let [first, second, third, _] = &mut sequence.gated.tracks;
        *first = track(ModDestination::Osc1Frequency, &[Value(0), Rest, Value(125)]);
        first.steps[3] = Reset;
        second.destination = GatedDestination::Slew;
        second.steps[..2].copy_from_slice(&[Value(30), Value(7)]);
        *third = track(ModDestination::FilterCutoff, &[Value(1), Value(99)]);
        for mode in [
            GatedSequencerMode::Normal,
            GatedSequencerMode::NoReset,
            GatedSequencerMode::NoGate,
            GatedSequencerMode::NoGateNoReset,
            GatedSequencerMode::KeyStep,
        ] {
            sequence.gated_mode = mode;
            for division in ClockDivision::ALL {
                let bank = bank_of(&sequence, division);
                let (back, misfit) = rev2_sequence(&bank, division);
                assert_eq!(misfit, None, "{mode:?} {division:?}");
                assert_eq!(back.gated_mode, mode);
                assert_eq!(bank_of(&back, division), bank, "{mode:?} {division:?}");
                assert_eq!(
                    back.gated.tracks[0].steps[..3],
                    sequence.gated.tracks[0].steps[..3]
                );
            }
        }
    }

    #[test]
    fn a_track_and_its_slew_become_a_gliding_row() {
        let mut sequence = gated();
        let steps = [GatedStep::Value(50); 2];
        sequence.gated.tracks[0] = track(ModDestination::FilterCutoff, &steps);
        sequence.gated.tracks[1].destination = GatedDestination::Slew;
        let bank = bank_of(&sequence, DIVISION);
        let rows = &bank.selected().rows;
        assert_eq!(rows[0].settings.kind, RowKind::Gate);
        assert!(rows[0].note_steps()[0].on);
        let step = rows[1].param_steps()[0];
        assert!(step.on && step.glide);
        assert_eq!(step.value, Percent::from_percent(40.0));
        let glide = rows[2].settings.param().unwrap().target;
        assert_eq!(glide, ParamTarget::GlideTime { row: 1 });
    }

    #[test]
    fn a_polyphonic_sequence_comes_back_the_same() {
        let sequence = ties();
        let bank = bank_of(&sequence, DIVISION);
        let pattern = bank.selected();
        assert_eq!(pattern.record, RecordMode::Chord);
        assert_eq!(pattern.rows.len(), 3);
        let lengths = pattern.rows.iter().map(|row| row.note_steps()[0].length);
        assert!(lengths.eq([3.0, 0.5, 3.0].map(StepLength::from_steps)));
        let (back, misfit) = rev2_sequence(&bank, DIVISION);
        assert_eq!(misfit, None);
        assert_eq!(bank_of(&back, DIVISION), bank);
    }

    #[test]
    fn rows_that_never_sound_together_share_a_lane() {
        let mut pattern = Pattern::default();
        for row in 0..8 {
            insert_row(&mut pattern, row, RowKind::note(40 + row), 8, DIVISION);
            let step = NoteStep {
                on: true,
                length: StepLength::HALF,
                ..NoteStep::default()
            };
            set_note(&mut pattern, row, usize::from(row), step);
        }
        let read = |pattern: &Pattern| {
            let mut sequence = LayerSequence::default();
            read_poly(pattern, DIVISION, &mut sequence).map(|()| sequence)
        };
        let sequence = read(&pattern).unwrap();
        let mut notes: Vec<_> = poly_notes(&sequence)
            .map(|note| (note.step, note.note))
            .collect();
        notes.sort_unstable();
        assert!(
            notes
                .into_iter()
                .eq((0..8).map(|row| (row, 40 + row as u8)))
        );
        for row in 0..8 {
            let step = pattern.rows[row].note_steps()[row];
            set_note(&mut pattern, row as u8, 0, step);
        }
        assert_eq!(read(&pattern).unwrap_err(), Misfit::TooManyNotes);
    }

    #[test]
    fn what_a_rev2_cannot_play_stays_out_with_a_reason() {
        type Change = fn(&mut Pattern);
        let poly: [(Change, Misfit); 8] = [
            (|it| it.keys.run = RunMode::KeyStep, Misfit::RunsWithKeys),
            (|it| it.keys.transpose = Transpose::On, Misfit::Transpose),
            (|it| it.rows[0].settings.step_count = 65, Misfit::StepCount),
            (
                |it| it.rows[0].settings.direction = Direction::Backward,
                Misfit::Direction,
            ),
            (|it| it.rows[0].settings.swing = Swing::MAX, Misfit::Rate),
            (
                |it| it.rows[0].note_steps_mut()[0].repeats = 2,
                Misfit::StepSettings,
            ),
            (
                |it| it.rows[0].note_steps_mut()[0].chance = 50,
                Misfit::StepSettings,
            ),
            (
                |it| it.rows[0].note_steps_mut()[0].length = StepLength::ONE,
                Misfit::NoteLength,
            ),
        ];
        for (change, reason) in poly {
            assert_eq!(misfit_of(&ties(), change), Some(reason));
        }
        let mut gated = gated();
        gated.gated.tracks[0] = track(ModDestination::Pan, &[GatedStep::Value(3)]);
        let changes: [(Change, Misfit); 6] = [
            (|it| it.keys.run = RunMode::Free, Misfit::RunsFree),
            (
                |it| it.rows[1].param_steps_mut()[0].value = Percent::from_percent(-0.8),
                Misfit::Value,
            ),
            (
                |it| it.rows[1].param_steps_mut()[0].value = Percent::from_percent(1.0),
                Misfit::Value,
            ),
            (
                |it| it.rows[1].param_steps_mut()[0].glide = true,
                Misfit::Glide,
            ),
            (|it| it.rows[0].note_steps_mut()[0].on = false, Misfit::Gate),
            (
                |it| {
                    let RowKind::Param(param) = &mut it.rows[1].settings.kind else {
                        unreachable!()
                    };
                    param.amount = Percent::from_percent(50.0);
                },
                Misfit::Amount,
            ),
        ];
        for (change, reason) in changes {
            assert_eq!(misfit_of(&gated, change), Some(reason));
        }
    }

    #[test]
    fn the_loop_can_cut_a_pattern_to_what_fits() {
        let mut bank = bank_of(&ties(), DIVISION);
        let pattern = bank.selected_mut();
        pattern.repeat = PatternLoop {
            length: 4,
            restart_rows: true,
        };
        for row in &mut pattern.rows {
            row.settings.step_count = 100;
        }
        let (back, misfit) = rev2_sequence(&bank, DIVISION);
        assert_eq!((back.poly_length, misfit), (4, None));
    }

    #[test]
    fn the_other_kind_of_sequence_comes_from_the_first_that_fits() {
        let mut sequence = ties();
        sequence.gated.tracks[0] = track(ModDestination::Pan, &[GatedStep::Value(3)]);
        for sequencer_type in [SequencerType::Gated, SequencerType::Polyphonic] {
            sequence.sequencer_type = sequencer_type;
            let mut bank = bank_of(&sequence, DIVISION);
            assert_eq!(bank.patterns().len(), 2);
            let (back, misfit) = rev2_sequence(&bank, DIVISION);
            assert_eq!((back.sequencer_type, misfit), (sequencer_type, None));
            assert!(back.gated.has_steps() && poly_notes(&back).next().is_some());

            let selected = bank.selected_mut();
            selected.rows[0].settings.direction = Direction::Backward;
            let (back, misfit) = rev2_sequence(&bank, DIVISION);
            assert_eq!(misfit, Some(Misfit::Direction));
            assert_eq!(back.sequencer_type, sequencer_type);
            let left = match sequencer_type {
                SequencerType::Gated => back.gated.has_steps(),
                SequencerType::Polyphonic => poly_notes(&back).next().is_some(),
            };
            assert!(!left);
        }
    }

    #[test]
    fn one_sequence_replaces_its_own_pattern_and_no_other() {
        let mut both = ties();
        both.gated.tracks[0] = track(ModDestination::Pan, &[GatedStep::Value(3)]);
        let mut bank = bank_of(&both, DIVISION);
        let name = PatternName::new("Bass");
        bank.get_mut(0).unwrap().name = name;
        let before = bank.clone();
        both.gated.tracks[0].steps[1] = GatedStep::Value(9);
        let kind = SequencerType::Gated;
        assert_eq!(replace_sequence(&both, kind, DIVISION, &mut bank), Some(0));
        assert_eq!(rev2_sequence(&bank, DIVISION).0.gated, both.gated);
        assert_eq!(bank.patterns()[0].name, name);
        assert_eq!(bank.patterns()[1], before.patterns()[1]);
        assert_eq!(bank.selected_index(), 1);

        // One that a Rev2 cannot play is not its to replace.
        let kind = SequencerType::Polyphonic;
        bank.apply(BankEdit::Remove { pattern: 0 });
        bank.selected_mut().rows[0].settings.direction = Direction::Backward;
        let drawn = bank.selected().clone();
        assert_eq!(pattern_of(&bank, kind, DIVISION), None);
        assert_eq!(replace_sequence(&both, kind, DIVISION, &mut bank), Some(1));
        assert_eq!(bank.patterns()[0], drawn);
        assert_eq!(bank.patterns()[1], before.patterns()[1]);
        assert_eq!(pattern_of(&bank, kind, DIVISION), Some(1));

        let nothing = LayerSequence::default();
        assert_eq!(
            replace_sequence(&nothing, kind, DIVISION, &mut bank),
            Some(1)
        );
        assert!(bank.patterns()[1].rows.is_empty());
    }

    #[test]
    fn muted_rows_stay_when_the_sequence_changes() {
        let mut notes = ties();
        let mut bank = bank_of(&notes, DIVISION);
        let mut muted = PatternRow::new(RowSettings {
            muted: true,
            step_count: 7,
            ..bank.selected().rows[0].settings
        });
        muted.note_steps_mut()[3].on = true;
        bank.selected_mut().rows.insert(1, muted.clone()).unwrap();
        bank.selected_mut().record = RecordMode::Mono;
        let kind = SequencerType::Polyphonic;
        notes.poly.steps[1].lanes[5] = PolyLaneStep {
            note: PolyNote::Note(30),
            velocity: PolyVelocity::Velocity(90),
        };
        let division = ClockDivision::Eighth;
        let pattern = bank.selected_mut();
        write_pattern(&notes, kind, division, pattern);
        (muted.settings.rate, muted.settings.swing) = rate_of(division);
        assert_eq!(pattern.rows[1], muted);
        assert_eq!(pattern.record, RecordMode::Mono);
        let alone = rev2_sequence(&bank_of(&notes, division), division);
        assert_eq!(rev2_sequence(&bank, division), alone);
        assert_eq!(alone.1, None);

        // The last note goes.
        let nothing = LayerSequence::default();
        assert_eq!(
            replace_sequence(&nothing, kind, division, &mut bank),
            Some(0)
        );
        assert_eq!(bank.selected().rows.as_slice(), [muted]);
        assert_eq!(pattern_of(&bank, kind, division), Some(0));
    }

    #[test]
    fn muted_tracks_stay_until_the_sequence_has_values_for_them() {
        let mut sequence = gated();
        let steps = [GatedStep::Value(3), GatedStep::Value(4)];
        sequence.gated.tracks[0] = track(ModDestination::Pan, &steps);
        sequence.gated.tracks[1] = track(ModDestination::FilterCutoff, &steps);
        let mut bank = bank_of(&sequence, DIVISION);
        // The gate row, then the tracks.
        for row in [1, 2] {
            let settings = &mut bank.selected_mut().rows[row].settings;
            settings.muted = true;
        }
        let before = bank.selected().clone();
        let (mut sequence, misfit) = rev2_sequence(&bank, DIVISION);
        assert_eq!(misfit, None);
        let kind = SequencerType::Gated;
        sequence.gated.tracks[2] = track(ModDestination::Osc1Frequency, &steps);
        replace_sequence(&sequence, kind, DIVISION, &mut bank);
        assert_eq!(bank.selected().rows[..3], before.rows[..]);
        assert_eq!(rev2_sequence(&bank, DIVISION), (sequence, None));

        sequence.gated.tracks[1].steps[0] = GatedStep::Value(9);
        sequence.gated.tracks[1].steps[1] = GatedStep::Value(9);
        replace_sequence(&sequence, kind, DIVISION, &mut bank);
        assert_eq!(bank.selected().rows[1], before.rows[1]);
        assert!(!bank.selected().rows[2].settings.muted);

        // The gate row itself, when the mode is one without a gate.
        bank.selected_mut().rows[0].settings.muted = true;
        let (sequence, misfit) = rev2_sequence(&bank, DIVISION);
        assert_eq!(
            (sequence.gated_mode, misfit),
            (GatedSequencerMode::NoGate, None)
        );
        let before = bank.selected().clone();
        replace_sequence(&sequence, kind, DIVISION, &mut bank);
        assert_eq!(bank.selected().rows, before.rows);
    }

    const DIVISION: ClockDivision = ClockDivision::Sixteenth;

    fn misfit_of(sequence: &LayerSequence, change: fn(&mut Pattern)) -> Option<Misfit> {
        let mut bank = bank_of(sequence, DIVISION);
        change(bank.selected_mut());
        rev2_sequence(&bank, DIVISION).1
    }

    fn bank_of(sequence: &LayerSequence, division: ClockDivision) -> PatternBank {
        let mut bank = PatternBank::default();
        write_patterns(sequence, division, &mut bank);
        bank
    }

    fn gated() -> LayerSequence {
        LayerSequence {
            sequencer_type: SequencerType::Gated,
            ..LayerSequence::default()
        }
    }

    /// A chord that the tie of its first lane holds, except for the note that
    /// ends.
    fn ties() -> LayerSequence {
        let mut sequence = LayerSequence {
            sequencer_type: SequencerType::Polyphonic,
            poly_length: 4,
            ..LayerSequence::default()
        };
        let lane = |note, velocity| PolyLaneStep { note, velocity };
        let steps = &mut sequence.poly.steps;
        for (index, note) in [60, 64, 67].into_iter().enumerate() {
            steps[0].lanes[index] = lane(PolyNote::Note(note), PolyVelocity::Velocity(90));
        }
        let tie = lane(PolyNote::Tie, PolyVelocity::Velocity(90));
        for step in &mut steps[1..3] {
            let mut held = PolyStep::default();
            held.lanes[0] = tie;
            held.lanes[1] = lane(PolyNote::Note(60), PolyVelocity::Rest);
            *step = held;
        }
        sequence
    }

    fn track(destination: ModDestination, steps: &[GatedStep]) -> GatedTrack {
        let mut track = GatedTrack {
            destination: GatedDestination::Modulation(destination),
            ..GatedTrack::default()
        };
        track.steps[..steps.len()].copy_from_slice(steps);
        track
    }
}
