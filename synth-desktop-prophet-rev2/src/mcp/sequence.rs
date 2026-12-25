//! Sequencer edits for MCP tools.
//!
//! Tools describe sequences musically (notes, ties, rests); this module turns
//! them into the sequences of a Rev2 and those into the patterns of a layer, and
//! back.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use synth_core::{
    ClockDivision,
    sequencer::{BankEdit, PatternBank},
};
use synth_prophet::rev2::{
    GatedDestination, GatedSequencerMode, GatedStep, GatedTrack, LayerSequence, ModDestination,
    PolyLaneStep, PolyNote, PolySequence, PolyStep, PolyVelocity, SequencerType,
    sequencer::{
        convert::{kind_of, pattern_of, replace_sequence, rev2_sequence, write_pattern},
        model::{GATED_STEP_COUNT, GATED_TRACK_COUNT, POLY_LANE_COUNT, POLY_STEP_COUNT},
    },
};

use synth_desktop_core::mcp::notes::{note_name, parse_note_name};

use crate::mcp::params::parse_mod_destination;

/// Velocity used when a step gives none.
pub const DEFAULT_VELOCITY: u8 = 100;
/// Largest gated step value; 126 and 127 encode reset and rest.
const GATED_VALUE_MAX: u8 = 125;
pub const GATED_MODES: [GatedSequencerMode; 5] = [
    GatedSequencerMode::Normal,
    GatedSequencerMode::NoReset,
    GatedSequencerMode::NoGate,
    GatedSequencerMode::NoGateNoReset,
    GatedSequencerMode::KeyStep,
];

/// One polyphonic sequencer step as a tool describes it.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct PolyStepInput {
    /// Notes played on this step, at most 6: names such as "E2" (C3 = middle C =
    /// MIDI 60) or MIDI numbers. Leave empty (and tie false) for a rest.
    #[serde(default)]
    pub notes: Vec<NoteInput>,
    /// Velocity 1-127 for every note of the step (default 100).
    #[serde(default)]
    pub velocity: Option<u8>,
    /// Per-note velocities in the same order as `notes`; overrides `velocity`.
    #[serde(default)]
    pub velocities: Vec<u8>,
    /// Holds the previous step's notes through this step (a tie) instead of
    /// playing new ones.
    #[serde(default)]
    pub tie: bool,
}

/// A note as a name or MIDI number.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum NoteInput {
    Number(u8),
    Name(String),
}

impl NoteInput {
    pub fn midi(&self) -> Result<u8, String> {
        match self {
            Self::Number(note) if *note <= 127 => Ok(*note),
            Self::Number(note) => Err(format!("Note number must be 0-127, got {note}")),
            Self::Name(name) => parse_note_name(name),
        }
    }
}

/// One gated-sequencer track as a tool describes it.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct GatedTrackInput {
    /// Track number 1-4. Track 1 also drives the envelope gate.
    pub track: u8,
    /// Modulation destination name (as listed by describe_synth), "Off", or
    /// "Slew" (tracks 2 and 4 only: slews the previous track).
    pub destination: String,
    /// Up to 16 step values 0-125, or "rest". The track loops after its last step.
    pub steps: Vec<GatedValueInput>,
}

/// A gated step value or `"rest"`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GatedValueInput {
    Value(u8),
    Word(String),
}

/// A sequence change queued for the UI thread.
#[derive(Debug, Clone)]
pub enum SequenceEdit {
    /// Replaces the polyphonic sequence and selects its pattern.
    Poly(Box<PolySequence>),
    /// Replaces the given gated tracks and selects their pattern.
    Gated {
        mode: Option<GatedSequencerMode>,
        tracks: Vec<(usize, GatedTrack)>,
    },
    /// Empties the polyphonic sequence.
    ClearPoly,
    /// Empties every gated track.
    ClearGated,
}

impl SequenceEdit {
    /// Writes the edit into the pattern that is this sequence, or a new one,
    /// and selects it. Patterns that are no Rev2 sequence stay as they are.
    pub fn apply(&self, bank: &mut PatternBank, division: ClockDivision) -> Result<(), String> {
        let kind = self.kind();
        let mut next = LayerSequence::default();
        match self {
            Self::Poly(poly) => {
                next.poly = **poly;
                // Every step given holds something, a rest included.
                next.poly_length = next.poly.implied_length();
            }
            Self::Gated { mode, tracks } => {
                next = rev2_sequence(bank, division).0;
                for (index, track) in tracks {
                    next.gated.tracks[*index] = *track;
                }
                if let Some(mode) = mode {
                    next.gated_mode = *mode;
                }
                next.gated_length = next.gated.implied_length();
            }
            Self::ClearPoly | Self::ClearGated => {
                if kind_of(bank.selected()) == Some(kind) {
                    bank.selected_mut().clear();
                } else if let Some(pattern) = pattern_of(bank, kind, division) {
                    bank.apply(BankEdit::Remove { pattern });
                }
                return Ok(());
            }
        }
        let pattern = if bank.selected().rows.is_empty() {
            write_pattern(&next, kind, division, bank.selected_mut());
            bank.selected_index()
        } else {
            replace_sequence(&next, kind, division, bank).ok_or(
                "The sequence has no notes or values, or the layer has no room for a pattern",
            )?
        };
        bank.apply(BankEdit::Select { pattern, now: true });
        Ok(())
    }

    fn kind(&self) -> SequencerType {
        match self {
            Self::Poly(_) | Self::ClearPoly => SequencerType::Polyphonic,
            Self::Gated { .. } | Self::ClearGated => SequencerType::Gated,
        }
    }
}

/// Builds a polyphonic sequence that loops after the last given step.
pub fn build_poly(steps: &[PolyStepInput]) -> Result<PolySequence, String> {
    if steps.is_empty() || steps.len() > POLY_STEP_COUNT {
        return Err(format!(
            "A polyphonic sequence needs 1-{POLY_STEP_COUNT} steps, got {}",
            steps.len()
        ));
    }
    let mut sequence = PolySequence::default();
    for (index, input) in steps.iter().enumerate() {
        sequence.steps[index] =
            build_poly_step(input).map_err(|error| format!("Step {}: {error}", index + 1))?;
    }
    Ok(sequence)
}

/// Builds replacement gated tracks.
pub fn build_gated_tracks(tracks: &[GatedTrackInput]) -> Result<Vec<(usize, GatedTrack)>, String> {
    tracks
        .iter()
        .map(|input| {
            build_gated_track(input).map_err(|error| format!("Track {}: {error}", input.track))
        })
        .collect()
}

/// Parses a gated mode label such as `Key Step`.
pub fn parse_gated_mode(text: &str) -> Result<GatedSequencerMode, String> {
    let word = |text: &str| text.to_ascii_lowercase().replace(['-', '_', '/', ' '], "");
    GATED_MODES
        .into_iter()
        .find(|mode| word(gated_mode_name(*mode)) == word(text))
        .ok_or_else(|| {
            let names = GATED_MODES.map(gated_mode_name).join(", ");
            format!("mode must be one of {names}, got {text:?}")
        })
}

pub fn gated_mode_name(mode: GatedSequencerMode) -> &'static str {
    match mode {
        GatedSequencerMode::Normal => "Normal",
        GatedSequencerMode::NoReset => "No Reset",
        GatedSequencerMode::NoGate => "No Gate",
        GatedSequencerMode::NoGateNoReset => "No Gate No Reset",
        GatedSequencerMode::KeyStep => "Key Step",
    }
}

/// Musical JSON view of the patterns of a layer that are a Rev2 sequence.
pub fn sequence_json(bank: &PatternBank, division: ClockDivision) -> Value {
    let (sequence, misfit) = rev2_sequence(bank, division);
    let mut view = rev2_json(&sequence);
    view["pattern"] = json!(bank.selected_index() + 1);
    view["patterns"] = json!(bank.patterns().len());
    if let Some(misfit) = misfit {
        view["not_shown"] = json!(format!(
            "The selected pattern plays, but cannot be shown as a sequence: {}",
            misfit.reason()
        ));
    }
    view
}

fn rev2_json(sequence: &LayerSequence) -> Value {
    let poly_length = usize::from(sequence.poly_length);
    let poly_steps: Vec<Value> = sequence.poly.steps[..poly_length]
        .iter()
        .map(poly_step_json)
        .collect();
    let gated_tracks: Vec<Value> = sequence
        .gated
        .tracks
        .iter()
        .enumerate()
        .map(|(index, track)| gated_track_json(index, track, sequence.gated_length))
        .collect();
    json!({
        "active": match sequence.sequencer_type {
            SequencerType::Polyphonic => "polyphonic",
            SequencerType::Gated => "gated",
        },
        "polyphonic": { "length": poly_length, "steps": poly_steps },
        "gated": {
            "length": sequence.gated_length,
            "mode": gated_mode_name(sequence.gated_mode),
            "tracks": gated_tracks,
        },
    })
}

fn build_poly_step(input: &PolyStepInput) -> Result<PolyStep, String> {
    if input.tie {
        if !input.notes.is_empty() {
            return Err("a tie step cannot also play notes".into());
        }
        return Ok(track_one_step(PolyNote::Tie));
    }
    if input.notes.is_empty() {
        return Ok(track_one_step(PolyNote::Note(60)));
    }
    if input.notes.len() > POLY_LANE_COUNT {
        return Err(format!(
            "at most {POLY_LANE_COUNT} notes per step, got {}",
            input.notes.len()
        ));
    }
    if !input.velocities.is_empty() && input.velocities.len() != input.notes.len() {
        return Err("velocities must list one value per note".into());
    }
    let mut step = PolyStep::default();
    for (lane, note) in input.notes.iter().enumerate() {
        let velocity = input
            .velocities
            .get(lane)
            .copied()
            .or(input.velocity)
            .unwrap_or(DEFAULT_VELOCITY);
        if !(1..=127).contains(&velocity) {
            return Err(format!("velocity must be 1-127, got {velocity}"));
        }
        step.lanes[lane] = PolyLaneStep {
            note: PolyNote::Note(note.midi()?),
            velocity: PolyVelocity::Velocity(velocity),
        };
    }
    Ok(step)
}

/// Rests and ties live on lane 1 only, as the Rev2 records them.
fn track_one_step(note: PolyNote) -> PolyStep {
    let mut step = PolyStep::default();
    step.lanes[0] = PolyLaneStep {
        note,
        velocity: PolyVelocity::Rest,
    };
    step
}

fn build_gated_track(input: &GatedTrackInput) -> Result<(usize, GatedTrack), String> {
    let index = usize::from(input.track)
        .checked_sub(1)
        .filter(|index| *index < GATED_TRACK_COUNT)
        .ok_or_else(|| format!("track must be 1-{GATED_TRACK_COUNT}"))?;
    if input.steps.is_empty() || input.steps.len() > GATED_STEP_COUNT {
        return Err(format!(
            "needs 1-{GATED_STEP_COUNT} steps, got {}",
            input.steps.len()
        ));
    }
    let destination = parse_gated_destination(&input.destination)?;
    if destination == GatedDestination::Slew && index % 2 == 0 {
        return Err("Slew is only available on tracks 2 and 4".into());
    }
    let mut track = GatedTrack {
        destination,
        ..GatedTrack::default()
    };
    for (step, value) in input.steps.iter().enumerate() {
        track.steps[step] = match value {
            GatedValueInput::Value(value) if *value <= GATED_VALUE_MAX => GatedStep::Value(*value),
            GatedValueInput::Value(value) => {
                return Err(format!(
                    "step {}: value must be 0-{GATED_VALUE_MAX}, got {value}",
                    step + 1
                ));
            }
            GatedValueInput::Word(word) if word.eq_ignore_ascii_case("rest") => GatedStep::Rest,
            GatedValueInput::Word(word) => {
                return Err(format!(
                    "step {}: expected 0-{GATED_VALUE_MAX} or \"rest\", got {word:?}",
                    step + 1
                ));
            }
        };
    }
    Ok((index, track))
}

fn parse_gated_destination(text: &str) -> Result<GatedDestination, String> {
    if text.trim().eq_ignore_ascii_case("slew") {
        return Ok(GatedDestination::Slew);
    }
    match parse_mod_destination(text)? {
        ModDestination::Off => Ok(GatedDestination::Off),
        destination => Ok(GatedDestination::Modulation(destination)),
    }
}

fn poly_step_json(step: &PolyStep) -> Value {
    let notes: Vec<Value> = step
        .lanes
        .iter()
        .filter_map(|lane| match (lane.note, lane.velocity) {
            (PolyNote::Note(note), PolyVelocity::Velocity(velocity)) => Some(json!({
                "note": note,
                "name": note_name(note),
                "velocity": velocity,
            })),
            _ => None,
        })
        .collect();
    let tied = step
        .lanes
        .iter()
        .any(|lane| lane.note == PolyNote::Tie && lane.velocity != PolyVelocity::Reset);
    match (notes.is_empty(), tied) {
        (false, _) => json!({ "notes": notes }),
        (true, true) => json!({ "tie": true }),
        (true, false) => json!({ "rest": true }),
    }
}

fn gated_track_json(index: usize, track: &GatedTrack, sequence_length: u8) -> Value {
    let length = track
        .steps
        .iter()
        .position(|step| *step == GatedStep::Reset)
        .unwrap_or(GATED_STEP_COUNT)
        .min(usize::from(sequence_length));
    let steps: Vec<Value> = track.steps[..length]
        .iter()
        .map(|step| match step {
            GatedStep::Value(value) => json!(value),
            GatedStep::Rest | GatedStep::Reset => json!("rest"),
        })
        .collect();
    json!({
        "track": index + 1,
        "destination": match track.destination {
            GatedDestination::Off => "Off",
            GatedDestination::Slew => "Slew",
            GatedDestination::Modulation(destination) => destination.name(),
        },
        "steps": steps,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use synth_core::{ClockDivision, sequencer::PatternBank};
    use synth_prophet::rev2::{
        GatedDestination, GatedSequencerMode, GatedStep, ModDestination, PolyNote, PolyVelocity,
    };

    use crate::mcp::sequence::{
        GatedTrackInput, GatedValueInput, NoteInput, PolyStepInput, SequenceEdit,
        build_gated_tracks, build_poly, parse_gated_mode, sequence_json,
    };

    #[test]
    fn poly_steps_encode_notes_ties_and_rests() {
        let poly = build_poly(&[
            step(&["E2", "G2", "B2"], Some(90)),
            PolyStepInput {
                tie: true,
                ..Default::default()
            },
            PolyStepInput::default(),
            step(&["64"], None),
        ])
        .unwrap();

        let chord = poly.steps[0];
        assert_eq!(chord.lanes[0].note, PolyNote::Note(52));
        assert_eq!(chord.lanes[2].note, PolyNote::Note(59));
        assert_eq!(chord.lanes[1].velocity, PolyVelocity::Velocity(90));
        assert_eq!(chord.lanes[3].velocity, PolyVelocity::Reset);
        assert_eq!(poly.steps[1].lanes[0].note, PolyNote::Tie);
        assert_eq!(poly.steps[2].lanes[0].velocity, PolyVelocity::Rest);
        assert_eq!(poly.steps[3].lanes[0].velocity, PolyVelocity::Velocity(100));
        assert!(
            poly.steps[4].is_reset(),
            "the step after the last one loops"
        );
    }

    #[test]
    fn poly_input_errors_name_the_step() {
        let error = build_poly(&[step(&["C3"], None), step(&["Z9"], None)]).unwrap_err();
        assert!(error.starts_with("Step 2"), "{error}");
        assert!(build_poly(&[]).is_err());
        let seven = ["C3", "D3", "E3", "F3", "G3", "A3", "B3"];
        assert!(build_poly(&[step(&seven, None)]).is_err());
        let zero_velocity = PolyStepInput {
            velocity: Some(0),
            ..step(&["C3"], None)
        };
        assert!(build_poly(&[zero_velocity]).is_err());
    }

    #[test]
    fn gated_tracks_parse_destinations_and_rests() {
        let tracks = build_gated_tracks(&[GatedTrackInput {
            track: 1,
            destination: "Filter Cutoff".into(),
            steps: vec![
                GatedValueInput::Value(10),
                GatedValueInput::Word("rest".into()),
                GatedValueInput::Value(125),
            ],
        }])
        .unwrap();
        let (index, track) = tracks[0];
        assert_eq!(index, 0);
        assert_eq!(
            track.destination,
            GatedDestination::Modulation(ModDestination::FilterCutoff)
        );
        assert_eq!(track.steps[1], GatedStep::Rest);
        assert_eq!(track.steps[3], GatedStep::Reset);

        let slew_on_odd = GatedTrackInput {
            track: 3,
            destination: "slew".into(),
            steps: vec![GatedValueInput::Value(1)],
        };
        assert!(build_gated_tracks(&[slew_on_odd]).is_err());
        assert_eq!(
            parse_gated_mode("key step").unwrap(),
            GatedSequencerMode::KeyStep
        );
    }

    #[test]
    fn edits_write_their_own_pattern_and_select_it() {
        let mut bank = PatternBank::default();
        let poly = |note| SequenceEdit::Poly(Box::new(build_poly(&[step(&[note], None)]).unwrap()));
        poly("C3").apply(&mut bank, DIVISION).unwrap();
        let track = |track, value| {
            let input = GatedTrackInput {
                track,
                destination: "Pan".into(),
                steps: vec![GatedValueInput::Value(value)],
            };
            let tracks = build_gated_tracks(&[input]).unwrap();
            SequenceEdit::Gated { mode: None, tracks }
        };
        track(1, 7).apply(&mut bank, DIVISION).unwrap();
        track(2, 9).apply(&mut bank, DIVISION).unwrap();
        assert_eq!((bank.patterns().len(), bank.selected_index()), (2, 1));
        let view = sequence_json(&bank, DIVISION);
        assert_eq!(view["active"], "gated");
        assert_eq!(view["gated"]["tracks"][0]["steps"], json!([7]));
        assert_eq!(view["gated"]["tracks"][1]["steps"], json!([9]));
        assert_eq!(view["polyphonic"]["steps"][0]["notes"][0]["note"], 60);

        // A pattern that is no sequence of a Rev2 is not replaced.
        poly("D3").apply(&mut bank, DIVISION).unwrap();
        assert_eq!((bank.patterns().len(), bank.selected_index()), (2, 0));
        bank.selected_mut().rows[0].settings.step_count = 99;
        assert!(sequence_json(&bank, DIVISION)["not_shown"].is_string());
        poly("E3").apply(&mut bank, DIVISION).unwrap();
        assert_eq!((bank.patterns().len(), bank.selected_index()), (3, 2));

        SequenceEdit::ClearPoly.apply(&mut bank, DIVISION).unwrap();
        assert!(bank.selected().rows.is_empty());
        SequenceEdit::ClearGated.apply(&mut bank, DIVISION).unwrap();
        assert_eq!(bank.patterns().len(), 2);
    }

    #[test]
    fn json_view_reads_back_what_was_written() {
        let poly = build_poly(&[
            step(&["E2"], Some(80)),
            PolyStepInput {
                tie: true,
                ..Default::default()
            },
            PolyStepInput::default(),
        ])
        .unwrap();
        let mut bank = PatternBank::default();
        let edit = SequenceEdit::Poly(Box::new(poly));
        edit.apply(&mut bank, DIVISION).unwrap();
        let view = sequence_json(&bank, DIVISION);
        assert_eq!(view["active"], "polyphonic");
        assert_eq!(view["polyphonic"]["length"], 3);
        assert_eq!(
            view["polyphonic"]["steps"],
            json!([
                {"notes": [{"note": 52, "name": "E2", "velocity": 80}]},
                {"tie": true},
                {"rest": true},
            ])
        );
        assert_eq!(view["gated"]["mode"], "Normal");
        assert_eq!(view["gated"]["tracks"][0]["steps"], json!([]));
    }

    const DIVISION: ClockDivision = ClockDivision::Sixteenth;

    fn step(notes: &[&str], velocity: Option<u8>) -> PolyStepInput {
        PolyStepInput {
            notes: notes
                .iter()
                .map(|note| NoteInput::Name((*note).to_owned()))
                .collect(),
            velocity,
            ..Default::default()
        }
    }
}
