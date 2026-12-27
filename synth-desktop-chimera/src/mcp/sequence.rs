//! What the sequence tools do to Chimera's patterns.
//!
//! They were made for the two sequencers of another synth. Here `set_sequence` writes
//! one row of notes, as Chimera plays one at a time, and `set_gated_sequence` rows that
//! move parameters, both into the selected pattern, where they play together. A pattern
//! with notes that a sequence cannot show, which the user made in the app, is not written
//! over: the sequence goes into a new one.

use serde_json::{Value, json};

use synth_chimera::{
    ClockDivision, PATTERN_TARGETS, ParamId, Program, pattern_target, pattern_target_index,
};
use synth_core::sequencer::{
    BankEdit, Direction, KeySettings, MAX_PITCH_OFFSET, NoteStep, NoteValue, ParamSettings,
    ParamStep, ParamTarget, Pattern, PatternEdit, PatternLoop, PatternRow, Percent, Rate, RateFeel,
    RowKind, RowSettings, RunMode, StepLength, Swing,
};
use synth_desktop_core::mcp::{
    notes::note_name,
    op::{GatedTrackInput, GatedValueInput, PolyStepInput},
    params::normalize,
};

const MAX_SEQUENCE_STEPS: usize = 64;
const DEFAULT_VELOCITY: u8 = 100;
/// The full scale of a value of `set_gated_sequence`.
const FULL_VALUE: u8 = 125;
const MAX_TRACKS: u8 = 4;

/// Replaces the notes with a row of these steps, at the clock divide of `program`.
pub fn set_notes(program: &mut Program, steps: &[PolyStepInput]) -> Result<(), String> {
    if steps.is_empty() || steps.len() > MAX_SEQUENCE_STEPS {
        return Err(format!(
            "A sequence needs 1-{MAX_SEQUENCE_STEPS} steps, got {}",
            steps.len()
        ));
    }
    let mut notes = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        notes.push(note_of(step).map_err(|error| format!("Step {}: {error}", index + 1))?);
    }
    let root = notes.iter().find_map(|note| match note {
        SequenceStep::Note { note, .. } => Some(*note),
        _ => None,
    });
    let root = root.ok_or("The sequence has no notes: clear_sequence empties it")?;
    let mut values = vec![NoteStep::default(); steps.len()];
    let mut last = None;
    for (index, step) in notes.into_iter().enumerate() {
        match step {
            SequenceStep::Note { note, velocity } => {
                let pitch = i16::from(note) - i16::from(root);
                if pitch.unsigned_abs() > MAX_PITCH_OFFSET.unsigned_abs().into() {
                    return Err(format!(
                        "Step {}: a note can be at most {MAX_PITCH_OFFSET} semitones from the \
                         first one",
                        index + 1
                    ));
                }
                values[index] = NoteStep {
                    on: true,
                    velocity,
                    pitch: pitch as i8,
                    length: StepLength::HALF,
                    ..NoteStep::default()
                };
                last = Some(index);
            }
            SequenceStep::Tie => {
                if let Some(last) = last {
                    let held = (index - last) as f32 + StepLength::HALF.steps();
                    values[last].length = StepLength::from_steps(held);
                }
            }
            SequenceStep::Rest => last = None,
        }
    }

    let (rate, swing) = rate_of(program.clock.divide);
    let pattern = pattern_to_write(program)?;
    remove_rows(pattern, |kind| !matches!(kind, RowKind::Param(_)));
    pattern.apply(PatternEdit::SetKeys(KeySettings::default()));
    let settings = RowSettings {
        step_count: steps.len() as u8,
        rate,
        swing,
        ..RowSettings::for_note(root)
    };
    if !pattern.apply(PatternEdit::InsertRow { row: 0, settings }) {
        return Err("The pattern has no room for another row".to_owned());
    }
    for (step, value) in (0..).zip(values) {
        pattern.apply(PatternEdit::SetNoteStep {
            row: 0,
            step,
            value,
        });
    }
    let length = (rate.sixteenths() * steps.len() as f32).ceil() as u16;
    run_rows_free(pattern, length);
    Ok(())
}

/// Replaces rows that move parameters, counted from 1 without those of notes. A number
/// past the last adds one.
pub fn set_tracks(
    program: &mut Program,
    mode: Option<&str>,
    tracks: &[GatedTrackInput],
) -> Result<(), String> {
    if mode.is_some() {
        return Err(
            "Chimera has no modes: its tracks play with the notes of set_sequence. Leave out mode."
                .to_owned(),
        );
    }
    if tracks.is_empty() {
        return Err("Give at least one track".to_owned());
    }
    let mut parsed = Vec::new();
    for track in tracks {
        let number = track.track;
        let row = track_of(track).map_err(|error| format!("Track {number}: {error}"))?;
        parsed.push((number, row));
    }
    parsed.sort_by_key(|(number, _)| *number);
    let (rate, swing) = rate_of(program.clock.divide);
    let mut next = program.patterns.selected().clone();
    if next.rows.is_empty() {
        run_rows_free(&mut next, PatternLoop::default().length);
    }
    for (number, (target, values)) in parsed {
        let settings = RowSettings {
            step_count: values.len() as u8,
            rate,
            swing,
            ..RowSettings::for_param(ParamSettings {
                target,
                ..ParamSettings::default()
            })
        };
        let existing = param_rows(&next).nth(usize::from(number) - 1);
        let row = existing.map_or(next.rows.len(), |(row, _)| row) as u8;
        if existing.is_some() {
            next.apply(PatternEdit::RemoveRow { row });
        }
        if !next.apply(PatternEdit::InsertRow { row, settings }) {
            return Err("The pattern has no room for another row".to_owned());
        }
        for (step, value) in (0..).zip(values) {
            next.apply(PatternEdit::SetParamStep { row, step, value });
        }
    }
    *program.patterns.selected_mut() = next;
    Ok(())
}

/// Removes the notes of the selected pattern, or what moves parameters.
pub fn clear(program: &mut Program, sequencer: &str) -> Result<(), String> {
    let pattern = program.patterns.selected_mut();
    match normalize(sequencer).as_str() {
        "polyphonic" | "poly" => {
            remove_rows(pattern, |kind| !matches!(kind, RowKind::Param(_)));
        }
        "gated" => remove_rows(pattern, |kind| matches!(kind, RowKind::Param(_))),
        _ => {
            return Err(format!(
                "sequencer must be \"polyphonic\", for the notes, or \"gated\", for the tracks \
                 that move parameters; got {sequencer:?}"
            ));
        }
    }
    Ok(())
}

/// The selected pattern, as the tools write it.
pub fn describe(program: &Program) -> Value {
    let pattern = program.patterns.selected();
    let tracks: Vec<_> = param_rows(pattern)
        .enumerate()
        .map(|(index, (_, row))| track_json(index + 1, row))
        .collect();
    let mut view = json!({
        "bpm": program.clock.bpm,
        "clock_divide": program.clock.divide.name(),
        "pattern": program.patterns.selected_index() + 1,
        "patterns": program.patterns.patterns().len(),
        "tracks": tracks,
    });
    match read_notes(pattern) {
        Some(steps) => {
            view["length"] = json!(steps.len());
            view["steps"] = json!(steps);
        }
        None => {
            view["not_shown"] = json!(
                "The notes of the selected pattern play, but it has more than one row of plain \
                 steps, so they cannot be shown as a sequence. set_sequence makes a new pattern."
            );
        }
    }
    if pattern.keys.run != RunMode::Free {
        view["runs_with_keys"] = json!(true);
    }
    view
}

enum SequenceStep {
    Note { note: u8, velocity: u8 },
    Tie,
    Rest,
}

fn note_of(step: &PolyStepInput) -> Result<SequenceStep, String> {
    match (step.tie, step.notes.as_slice()) {
        (true, []) => Ok(SequenceStep::Tie),
        (true, _) => Err("a tie step cannot also play notes".to_owned()),
        (false, []) => Ok(SequenceStep::Rest),
        (false, [note]) => {
            let velocity = step.velocities.first().copied().or(step.velocity);
            let velocity = velocity.unwrap_or(DEFAULT_VELOCITY);
            if step.velocities.len() > 1 {
                return Err("velocities must list one value per note".to_owned());
            }
            if !(1..=127).contains(&velocity) {
                return Err(format!("velocity must be 1-127, got {velocity}"));
            }
            Ok(SequenceStep::Note {
                note: note.midi()?,
                velocity,
            })
        }
        (false, notes) => Err(format!(
            "Chimera plays one note at a time, got {}",
            notes.len()
        )),
    }
}

fn track_of(track: &GatedTrackInput) -> Result<(ParamTarget, Vec<ParamStep>), String> {
    if !(1..=MAX_TRACKS).contains(&track.track) {
        return Err(format!("track must be 1-{MAX_TRACKS}"));
    }
    if track.steps.is_empty() || track.steps.len() > MAX_SEQUENCE_STEPS {
        return Err(format!(
            "needs 1-{MAX_SEQUENCE_STEPS} steps, got {}",
            track.steps.len()
        ));
    }
    let target = parse_target(&track.destination)?;
    let mut values = Vec::new();
    for (index, step) in track.steps.iter().enumerate() {
        values.push(match step {
            GatedValueInput::Value(value) if *value <= FULL_VALUE => ParamStep {
                on: true,
                value: Percent::from_percent(100.0 * f32::from(*value) / f32::from(FULL_VALUE)),
                ..ParamStep::default()
            },
            GatedValueInput::Word(word) if word.eq_ignore_ascii_case("rest") => {
                ParamStep::default()
            }
            wrong => {
                let wrong = match wrong {
                    GatedValueInput::Value(value) => value.to_string(),
                    GatedValueInput::Word(word) => format!("{word:?}"),
                };
                return Err(format!(
                    "step {}: expected 0-{FULL_VALUE} or \"rest\", got {wrong}",
                    index + 1
                ));
            }
        });
    }
    Ok((target, values))
}

fn parse_target(name: &str) -> Result<ParamTarget, String> {
    let wanted = normalize(name);
    if wanted == "off" {
        return Ok(ParamTarget::Off);
    }
    let is_wanted = |id: &ParamId| {
        let spec = id.spec();
        normalize(spec.key) == wanted || normalize(spec.label) == wanted
    };
    let found = PATTERN_TARGETS.into_iter().find(is_wanted);
    found
        .map(|id| ParamTarget::Destination(pattern_target_index(id)))
        .ok_or_else(|| {
            let keys = target_keys().join(", ");
            format!("Chimera's patterns cannot move {name:?}; options are Off, {keys}")
        })
}

/// What a track can move.
pub fn target_keys() -> [&'static str; PATTERN_TARGETS.len()] {
    PATTERN_TARGETS.map(|id| id.spec().key)
}

/// The selected pattern if a sequence shows all its notes, or else a new one, selected.
fn pattern_to_write(program: &mut Program) -> Result<&mut Pattern, String> {
    let bank = &mut program.patterns;
    if read_notes(bank.selected()).is_none() {
        let pattern = bank.patterns().len() as u8;
        if !bank.apply(BankEdit::Insert { pattern }) {
            return Err("There is no room for another pattern".to_owned());
        }
        bank.apply(BankEdit::Select { pattern, now: true });
    }
    Ok(bank.selected_mut())
}

fn remove_rows(pattern: &mut Pattern, wanted: impl Fn(&RowKind) -> bool) {
    for row in (0..pattern.rows.len()).rev() {
        if wanted(&pattern.rows[row].settings.kind) {
            pattern.apply(PatternEdit::RemoveRow { row: row as u8 });
        }
    }
}

/// Has each row start again after its own last step.
fn run_rows_free(pattern: &mut Pattern, length: u16) {
    pattern.apply(PatternEdit::SetLoop(PatternLoop {
        length,
        restart_rows: false,
    }));
}

fn param_rows(pattern: &Pattern) -> impl Iterator<Item = (usize, &PatternRow)> {
    let rows = pattern.rows.iter().enumerate();
    rows.filter(|(_, row)| matches!(row.settings.kind, RowKind::Param(_)))
}

/// The notes as the steps of `set_sequence`, or `None` if that cannot say them.
fn read_notes(pattern: &Pattern) -> Option<Vec<Value>> {
    let mut rows = pattern
        .rows
        .iter()
        .filter(|row| !matches!(row.settings.kind, RowKind::Param(_)));
    let Some(row) = rows.next() else {
        return Some(Vec::new());
    };
    let RowSettings {
        kind: RowKind::Note { note: root, .. },
        muted: false,
        direction: Direction::Forward,
        step_count,
        ..
    } = row.settings
    else {
        return None;
    };
    if rows.next().is_some() || pattern.repeat.restart_rows {
        return None;
    }
    let steps = &row.note_steps()[..usize::from(step_count)];
    let mut shown = Vec::new();
    let mut held = 0;
    for step in steps {
        if !step.on {
            shown.push(if held > 0 {
                json!({ "tie": true })
            } else {
                json!({ "rest": true })
            });
            held = held.max(1) - 1;
            continue;
        }
        let ties = step.length.steps() - StepLength::HALF.steps();
        let plain = NoteStep {
            on: true,
            velocity: step.velocity,
            pitch: step.pitch,
            length: step.length,
            ..NoteStep::default()
        };
        if *step != plain || ties < 0.0 || ties.fract() != 0.0 || held > 0 {
            return None;
        }
        held = ties as usize;
        let note = (i16::from(root) + i16::from(step.pitch)).clamp(0, 127) as u8;
        shown.push(json!({ "notes": [{
            "note": note,
            "name": note_name(note),
            "velocity": step.velocity,
        }] }));
    }
    (held == 0).then_some(shown)
}

fn track_json(number: usize, row: &PatternRow) -> Value {
    let target = row.settings.kind;
    let destination = match target {
        RowKind::Param(ParamSettings {
            target: ParamTarget::Destination(index),
            ..
        }) => pattern_target(index).map_or("Off", |id| id.spec().key),
        RowKind::Param(ParamSettings {
            target: ParamTarget::GlideTime { .. },
            ..
        }) => "Glide time of a row",
        _ => "Off",
    };
    let steps = &row.param_steps()[..usize::from(row.settings.step_count)];
    let steps = steps.iter().map(|step| {
        if step.on {
            // Those below 0, which the app can make, too.
            json!((step.value.share() * f32::from(FULL_VALUE)).round())
        } else {
            json!("rest")
        }
    });
    json!({
        "track": number,
        "destination": destination,
        "steps": steps.collect::<Vec<_>>(),
    })
}

/// The rate and swing of a row whose steps are those of the clock.
fn rate_of(division: ClockDivision) -> (Rate, Swing) {
    use ClockDivision as Division;

    let value = match division {
        Division::Half => NoteValue::Half,
        Division::Quarter => NoteValue::Quarter,
        Division::Eighth
        | Division::EighthHalfSwing
        | Division::EighthSwing
        | Division::EighthTriplet => NoteValue::Eighth,
        Division::Sixteenth
        | Division::SixteenthHalfSwing
        | Division::SixteenthSwing
        | Division::SixteenthTriplet => NoteValue::Sixteenth,
        Division::ThirtySecond | Division::ThirtySecondTriplet => NoteValue::ThirtySecond,
        Division::SixtyFourthTriplet => NoteValue::SixtyFourth,
    };
    let feel = match division {
        Division::EighthTriplet | Division::SixteenthTriplet | Division::ThirtySecondTriplet => {
            RateFeel::Triplet
        }
        // The clock makes 16 of these a beat.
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

#[cfg(test)]
mod tests {
    use synth_desktop_core::mcp::op::NoteInput;

    use super::*;

    #[test]
    fn what_was_written_reads_back() {
        let mut program = Program::default();
        let steps = [note("E2"), tie(), tie(), rest(), note("G1"), note("64")];
        set_notes(&mut program, &steps).unwrap();
        let view = describe(&program);
        assert_eq!(view["length"], 6);
        let shown = view["steps"].as_array().unwrap();
        assert_eq!(
            shown[0],
            json!({ "notes": [{ "note": 52, "name": "E2", "velocity": 100 }] })
        );
        for (index, expected) in [(1, "tie"), (2, "tie"), (3, "rest")] {
            assert_eq!(shown[index], json!({ expected: true }));
        }
        assert_eq!(shown[4]["notes"][0]["note"], 43);
        assert_eq!(shown[5]["notes"][0]["note"], 64);

        // Again, into the same pattern.
        set_notes(&mut program, &[note("C3")]).unwrap();
        assert_eq!(describe(&program)["length"], 1);
        assert_eq!(program.patterns.patterns().len(), 1);
    }

    #[test]
    fn tracks_play_beside_the_notes_and_are_cleared_apart() {
        let mut program = Program::default();
        set_notes(&mut program, &[note("C2"), rest()]).unwrap();
        let track = |track, destination: &str, steps: &[u8]| GatedTrackInput {
            track,
            destination: destination.to_owned(),
            steps: steps
                .iter()
                .map(|value| GatedValueInput::Value(*value))
                .collect(),
        };
        let tracks = [
            track(2, "delay_mix", &[7]),
            track(1, "Exciter Level", &[0, 125]),
        ];
        set_tracks(&mut program, None, &tracks).unwrap();
        set_tracks(&mut program, None, &[track(1, "lfo_rate", &[3])]).unwrap();
        let view = describe(&program);
        assert_eq!(view["length"], 2);
        assert_eq!(view["tracks"][0]["destination"], "lfo_rate");
        assert_eq!(view["tracks"][1]["destination"], "delay_mix");
        assert_eq!(view["tracks"][1]["steps"], json!([7.0]));

        for wrong in [
            track(1, "bpm", &[1]),
            track(9, "lfo_rate", &[1]),
            track(1, "lfo_rate", &[126]),
            track(1, "lfo_rate", &[]),
        ] {
            let before = program.clone();
            assert!(set_tracks(&mut program, None, &[wrong]).is_err());
            assert_eq!(program, before);
        }
        clear(&mut program, " Poly ").unwrap();
        assert_eq!(describe(&program)["length"], 0);
        assert_eq!(program.patterns.selected().rows.len(), 2);
        clear(&mut program, "gated").unwrap();
        assert!(program.patterns.selected().rows.is_empty());
        assert!(clear(&mut program, "both").is_err());
    }

    #[test]
    fn a_pattern_that_is_no_sequence_is_left_alone() {
        let mut program = Program::default();
        for note in [36, 38] {
            let settings = RowSettings::for_note(note);
            let edit = PatternEdit::InsertRow { row: 0, settings };
            program.patterns.selected_mut().apply(edit);
        }
        let made = program.patterns.selected().clone();
        assert!(describe(&program)["not_shown"].is_string());
        set_notes(&mut program, &[note("C3")]).unwrap();
        assert_eq!(program.patterns.selected_index(), 1);
        assert_eq!(program.patterns.get(0), Some(&made));
    }

    #[test]
    fn a_wrong_step_is_named_and_changes_nothing() {
        let mut program = Program::default();
        let chord = PolyStepInput {
            notes: vec![NoteInput::Number(60), NoteInput::Number(64)],
            ..PolyStepInput::default()
        };
        for wrong in [chord, note("Z9"), note("127")] {
            let error = set_notes(&mut program, &[note("0"), wrong]).unwrap_err();
            assert!(error.starts_with("Step 2"), "{error}");
        }
        assert!(set_notes(&mut program, &[]).is_err());
        assert!(set_notes(&mut program, &[rest()]).is_err());
        assert_eq!(program, Program::default());
    }

    fn note(name: &str) -> PolyStepInput {
        PolyStepInput {
            notes: vec![NoteInput::Name(name.to_owned())],
            ..PolyStepInput::default()
        }
    }

    fn tie() -> PolyStepInput {
        PolyStepInput {
            tie: true,
            ..PolyStepInput::default()
        }
    }

    fn rest() -> PolyStepInput {
        PolyStepInput::default()
    }
}
