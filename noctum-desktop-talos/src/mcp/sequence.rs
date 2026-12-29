//! What the sequence tools do to Talos's patterns.
//!
//! They were made for the two sequencers of another synth. Here `set_sequence` writes
//! the hits of all voices, and `set_gated_sequence` rows that move parameters, both into
//! the selected pattern, where they play together. A pattern with hits that a sequence
//! cannot show, which the user made in the app, is not written over: the sequence goes
//! into a new one.

use serde_json::{Value, json};

use noctum_core::{
    sequencer::{
        BankEdit, Direction, NoteStep, NoteValue, ParamSettings, ParamStep, ParamTarget, Pattern,
        PatternEdit, PatternLoop, PatternRow, Percent, Rate, RateFeel, RowKind, RowSettings, Swing,
    },
    tempo::ClockDivision,
};
use noctum_desktop_core::mcp::{
    notes::note_name,
    op::{GatedTrackInput, GatedValueInput, PolyStepInput},
    params::normalize,
};
use noctum_talos::{
    Kit, ParamId, Program, VOICES, drum_row, pattern_target, pattern_target_index, voice_of_row,
};

use crate::ui::sequencer::voice_name;

const MAX_SEQUENCE_STEPS: usize = 64;
const DEFAULT_VELOCITY: u8 = 100;
/// The full scale of a value of `set_gated_sequence`.
const FULL_VALUE: u8 = 125;
const MAX_TRACKS: u8 = 4;
const DEFAULT_DIVISION: ClockDivision = ClockDivision::Sixteenth;

/// The velocity of each voice at a step, 0 for no hit.
type Hits = [u8; VOICES];

/// Replaces the hits with these steps, each as long as `division` says or else a
/// sixteenth.
pub fn set_hits(
    program: &mut Program,
    steps: &[PolyStepInput],
    division: Option<&str>,
) -> Result<(), String> {
    if steps.is_empty() || steps.len() > MAX_SEQUENCE_STEPS {
        return Err(format!(
            "A sequence needs 1-{MAX_SEQUENCE_STEPS} steps, got {}",
            steps.len()
        ));
    }
    let division = division.map_or(Ok(DEFAULT_DIVISION), parse_division)?;
    let mut hits = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let step = hits_of(&program.kit, step);
        hits.push(step.map_err(|error| format!("Step {}: {error}", index + 1))?);
    }
    if hits.iter().all(|step| *step == [0; VOICES]) {
        return Err("The sequence has no hits: clear_sequence empties it".to_owned());
    }
    let (rate, swing) = rate_of(division);
    let pattern = pattern_to_write(program)?;
    write_rows(pattern, &hits, |settings| RowSettings {
        step_count: hits.len() as u8,
        rate,
        swing,
        ..settings
    });
    pattern.apply(PatternEdit::SetLoop(PatternLoop {
        length: (rate.sixteenths() * hits.len() as f32).ceil() as u16,
        // Each row starts again after its own last step.
        restart_rows: false,
    }));
    Ok(())
}

/// Replaces rows that move parameters, counted from 1 without those of the drums. A
/// number past the last adds one.
pub fn set_tracks(
    program: &mut Program,
    mode: Option<&str>,
    tracks: &[GatedTrackInput],
) -> Result<(), String> {
    if mode.is_some() {
        return Err(
            "Talos has no modes: its tracks play with the hits of set_sequence. Leave out mode."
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
    let mut next = program.patterns.selected().clone();
    // As long as the steps of the drums.
    let (rate, swing) = next.rows.first().map_or(rate_of(DEFAULT_DIVISION), |row| {
        (row.settings.rate, row.settings.swing)
    });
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

/// Removes the hits of the selected pattern, or what moves parameters.
pub fn clear(program: &mut Program, sequencer: &str) -> Result<(), String> {
    let pattern = program.patterns.selected_mut();
    match normalize(sequencer).as_str() {
        "polyphonic" | "poly" => write_rows(pattern, &[], |settings| settings),
        "gated" => remove_rows(pattern, |kind| matches!(kind, RowKind::Param(_))),
        _ => {
            return Err(format!(
                "sequencer must be \"polyphonic\", for the hits, or \"gated\", for the tracks \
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
        "bpm": program.kit.bpm,
        "pattern": program.patterns.selected_index() + 1,
        "patterns": program.patterns.patterns().len(),
        "tracks": tracks,
    });
    match read_hits(pattern) {
        Some((division, hits)) => {
            view["clock_divide"] = json!(division.name());
            view["length"] = json!(hits.len());
            let steps = hits.iter().map(|hits| step_json(&program.kit, hits));
            view["steps"] = json!(steps.collect::<Vec<_>>());
        }
        None => {
            view["not_shown"] = json!(
                "The drums of the selected pattern have rows of different lengths or steps, or \
                 steps with more than a velocity, so they cannot be shown as a sequence. \
                 set_sequence makes a new pattern."
            );
        }
    }
    view
}

/// What a track can move.
pub fn target_keys() -> Vec<&'static str> {
    targets().map(|id| id.spec().key).collect()
}

fn targets() -> impl Iterator<Item = ParamId> {
    ParamId::all().filter(|id| pattern_target_index(*id).is_some())
}

fn hits_of(kit: &Kit, step: &PolyStepInput) -> Result<Hits, String> {
    if step.tie {
        return Err("drums end by themselves, so there are no ties: leave the step empty".into());
    }
    if !step.velocities.is_empty() && step.velocities.len() != step.notes.len() {
        return Err("velocities must list one value per note".to_owned());
    }
    let mut hits = [0; VOICES];
    for (index, note) in step.notes.iter().enumerate() {
        let note = note.midi()?;
        let velocity = step.velocities.get(index).copied().or(step.velocity);
        let velocity = velocity.unwrap_or(DEFAULT_VELOCITY);
        if !(1..=127).contains(&velocity) {
            return Err(format!("velocity must be 1-127, got {velocity}"));
        }
        let mut found = false;
        for (hit, voice) in hits.iter_mut().zip(&kit.voices) {
            if voice.note == note {
                *hit = velocity;
                found = true;
            }
        }
        if !found {
            let drums = (0..VOICES).map(|voice| {
                let note = kit.voices[voice].note;
                format!("{note} {}", voice_name(kit, voice))
            });
            let drums = drums.collect::<Vec<_>>().join(", ");
            return Err(format!(
                "no voice has the note {note} ({}); they are {drums}",
                note_name(note)
            ));
        }
    }
    Ok(hits)
}

fn step_json(kit: &Kit, hits: &Hits) -> Value {
    let notes: Vec<_> = (0..VOICES)
        .filter(|&voice| hits[voice] > 0)
        .map(|voice| {
            json!({
                "note": kit.voices[voice].note,
                "drum": voice_name(kit, voice),
                "velocity": hits[voice],
            })
        })
        .collect();
    if notes.is_empty() {
        json!({ "rest": true })
    } else {
        json!({ "notes": notes })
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
    let found = targets().find(|id| {
        let spec = id.spec();
        normalize(spec.key) == wanted || normalize(spec.label) == wanted
    });
    found
        .and_then(pattern_target_index)
        .map(ParamTarget::Destination)
        .ok_or_else(|| {
            let keys = target_keys().join(", ");
            format!("Talos's patterns cannot move {name:?}; options are Off, {keys}")
        })
}

/// The selected pattern if a sequence shows all its hits, or else a new one, selected.
fn pattern_to_write(program: &mut Program) -> Result<&mut Pattern, String> {
    let bank = &mut program.patterns;
    if read_hits(bank.selected()).is_none() {
        let pattern = bank.patterns().len() as u8;
        if !bank.apply(BankEdit::Insert { pattern }) {
            return Err("There is no room for another pattern".to_owned());
        }
        bank.apply(BankEdit::Select { pattern, now: true });
    }
    Ok(bank.selected_mut())
}

/// Puts a row for each voice in place of those that there are, with these hits.
fn write_rows(pattern: &mut Pattern, hits: &[Hits], settings: impl Fn(RowSettings) -> RowSettings) {
    remove_rows(pattern, |kind| !matches!(kind, RowKind::Param(_)));
    for voice in 0..VOICES {
        let row = voice as u8;
        let settings = settings(drum_row(voice));
        pattern.apply(PatternEdit::InsertRow { row, settings });
        for (step, hits) in (0..).zip(hits) {
            if hits[voice] > 0 {
                let value = hit(hits[voice]);
                pattern.apply(PatternEdit::SetNoteStep { row, step, value });
            }
        }
    }
}

fn hit(velocity: u8) -> NoteStep {
    NoteStep {
        on: true,
        velocity,
        ..NoteStep::default()
    }
}

fn remove_rows(pattern: &mut Pattern, wanted: impl Fn(&RowKind) -> bool) {
    for row in (0..pattern.rows.len()).rev() {
        if wanted(&pattern.rows[row].settings.kind) {
            pattern.apply(PatternEdit::RemoveRow { row: row as u8 });
        }
    }
}

fn param_rows(pattern: &Pattern) -> impl Iterator<Item = (usize, &PatternRow)> {
    let rows = pattern.rows.iter().enumerate();
    rows.filter(|(_, row)| matches!(row.settings.kind, RowKind::Param(_)))
}

/// The hits as the steps of `set_sequence` and how long each is, or `None` if that
/// cannot say them. Rows without a hit do not count.
fn read_hits(pattern: &Pattern) -> Option<(ClockDivision, Vec<Hits>)> {
    let mut common: Option<RowSettings> = None;
    let mut hits = Vec::new();
    let mut seen = [false; VOICES];
    for row in &pattern.rows {
        let settings = row.settings;
        let RowKind::Note { note, .. } = settings.kind else {
            continue;
        };
        let steps = &row.note_steps()[..usize::from(settings.step_count)];
        if !steps.iter().any(|step| step.on) {
            continue;
        }
        let voice = voice_of_row(note)?;
        let common = *common.get_or_insert(settings);
        if std::mem::replace(&mut seen[voice], true)
            || settings.muted
            || settings.direction != Direction::Forward
            || (settings.step_count, settings.rate, settings.swing)
                != (common.step_count, common.rate, common.swing)
        {
            return None;
        }
        hits.resize(steps.len(), [0; VOICES]);
        for (hits, step) in hits.iter_mut().zip(steps).filter(|(_, step)| step.on) {
            if *step != hit(step.velocity) {
                return None;
            }
            hits[voice] = step.velocity;
        }
    }
    let Some(common) = common else {
        return Some((DEFAULT_DIVISION, Vec::new()));
    };
    let mut divisions = ClockDivision::ALL.into_iter();
    let division = divisions.find(|it| rate_of(*it) == (common.rate, common.swing))?;
    Some((division, hits))
}

fn parse_division(name: &str) -> Result<ClockDivision, String> {
    let wanted = normalize(name);
    let mut divisions = ClockDivision::ALL.into_iter();
    divisions
        .find(|division| normalize(division.name()) == wanted)
        .ok_or_else(|| {
            let names = ClockDivision::ALL.map(ClockDivision::name).join(", ");
            format!("Unknown clock_divide {name:?}; options are {names}")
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

#[cfg(test)]
mod tests {
    use noctum_talos::FACTORY_KITS;

    use super::*;

    #[test]
    fn hits_are_written_and_read_back_with_the_tracks_beside_them() {
        let mut program = Program::default();
        let steps = steps(json!([
            { "notes": [36, "F#1"], "velocities": [120, 60] },
            {},
            { "notes": [38] },
        ]));
        set_hits(&mut program, &steps, Some("1/8")).unwrap();
        let track = tracks(json!([
            { "track": 1, "destination": "voice_4_decay", "steps": [0, "rest", 125] },
        ]));
        set_tracks(&mut program, None, &track).unwrap();
        let view = describe(&program);
        assert_eq!(view["clock_divide"], "1/8");
        assert_eq!(
            view["steps"],
            json!([
                { "notes": [
                    { "note": 36, "drum": "Kick 1", "velocity": 120 },
                    { "note": 42, "drum": "Hat 4", "velocity": 60 },
                ] },
                { "rest": true },
                { "notes": [{ "note": 38, "drum": "Snare 2", "velocity": 100 }] },
            ])
        );
        assert_eq!(
            view["tracks"],
            json!([{ "track": 1, "destination": "voice_4_decay", "steps": [0.0, "rest", 125.0] }])
        );
        assert_eq!(program.patterns.patterns().len(), 1);
        assert_eq!(program.patterns.selected().repeat.length, 6);

        clear(&mut program, "polyphonic").unwrap();
        clear(&mut program, "gated").unwrap();
        assert_eq!(program.patterns.selected().rows.len(), VOICES);
        assert_eq!(describe(&program)["length"], 0);
        assert!(clear(&mut program, "drums").is_err());
    }

    #[test]
    fn a_pattern_that_a_sequence_cannot_show_is_left_alone() {
        let mut program = FACTORY_KITS[0].program();
        program.patterns.selected_mut().rows[0].settings.step_count = 7;
        program
            .patterns
            .selected_mut()
            .apply(PatternEdit::SetNoteStep {
                row: 0,
                step: 0,
                value: hit(100),
            });
        assert!(describe(&program)["not_shown"].is_string());
        let before = program.patterns.selected().clone();
        let note = program.kit.voices[0].note;
        let steps = steps(json!([{ "notes": [note] }]));
        set_hits(&mut program, &steps, None).unwrap();
        assert_eq!(program.patterns.patterns()[0], before);
        assert_eq!(program.patterns.selected_index(), 2);
        assert_eq!(describe(&program)["length"], 1);
    }

    #[test]
    fn what_is_wrong_is_said() {
        let mut program = Program::default();
        for (step, told) in [
            (json!({ "notes": [60] }), "36 Kick 1"),
            (json!({ "tie": true }), "no ties"),
            (json!({ "notes": [36], "velocity": 0 }), "1-127"),
            (json!({ "notes": [36], "velocities": [1, 2] }), "one value"),
            (json!({}), "no hits"),
        ] {
            let error = set_hits(&mut program, &steps(json!([step])), None).unwrap_err();
            assert!(error.contains(told), "{error}");
        }
        let hit = steps(json!([{ "notes": [36] }]));
        let error = set_hits(&mut program, &hit, Some("1/5")).unwrap_err();
        assert!(error.contains("1/16"), "{error}");
        for destination in ["voice_1_model", "Cutoff"] {
            let track = tracks(json!([
                { "track": 1, "destination": destination, "steps": [1] },
            ]));
            assert!(set_tracks(&mut program, None, &track).is_err());
        }
        assert_eq!(program, Program::default());
    }

    fn steps(steps: Value) -> Vec<PolyStepInput> {
        serde_json::from_value(steps).unwrap()
    }

    fn tracks(tracks: Value) -> Vec<GatedTrackInput> {
        serde_json::from_value(tracks).unwrap()
    }
}
