//! Sequencer edits for MCP tools.
//!
//! Tools describe sequences musically (notes, ties, rests); this module turns
//! them into the lossless Rev2 sequence model and back, and diffs two sequences
//! into the typed [`SequenceUpdate`]s the engine applies without stopping playback.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use synth_prophet::rev2::{
    GatedDestination, GatedSequence, GatedSequencerMode, GatedStep, GatedTrack, LayerSequence,
    ModDestination, ParamId, PolyLaneStep, PolyNote, PolySequence, PolyStep, PolyVelocity,
    SequenceUpdate, SequencerParam, SequencerType,
    sequencer::model::{GATED_STEP_COUNT, GATED_TRACK_COUNT, POLY_LANE_COUNT, POLY_STEP_COUNT},
};

use synth_desktop_core::mcp::notes::{note_name, parse_note_name};

use crate::mcp::params::parse_mod_destination;

/// Velocity used when a step gives none.
pub const DEFAULT_VELOCITY: u8 = 100;
/// Largest gated step value; 126 and 127 encode reset and rest.
const GATED_VALUE_MAX: u8 = 125;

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
    /// Replaces the polyphonic sequence and selects the polyphonic sequencer.
    Poly(Box<PolySequence>),
    /// Replaces the given gated tracks and selects the gated sequencer.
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
    /// The sequence `current` becomes after this edit.
    pub fn apply(&self, current: &LayerSequence) -> LayerSequence {
        let mut next = *current;
        match self {
            Self::Poly(poly) => {
                next.poly = **poly;
                // Every step given holds something, a rest included.
                next.poly_length = next.poly.implied_length();
                next.sequencer_type = SequencerType::Polyphonic;
            }
            Self::Gated { mode, tracks } => {
                for (index, track) in tracks {
                    next.gated.tracks[*index] = *track;
                }
                if let Some(mode) = mode {
                    next.gated_mode = *mode;
                }
                next.gated_length = next.gated.implied_length();
                next.sequencer_type = SequencerType::Gated;
            }
            Self::ClearPoly => next.poly = PolySequence::default(),
            Self::ClearGated => next.gated = GatedSequence::default(),
        }
        next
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
    let spec = ParamId::Sequencer(SequencerParam::GatedMode).spec();
    crate::mcp::params::parse_param(spec.key, &json!(text))
        .map(|parsed| GatedSequencerMode::from_index(parsed.value as usize))
}

/// Musical JSON view of both sequencers of a layer.
pub fn sequence_json(sequence: &LayerSequence) -> Value {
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
            "mode": ParamId::Sequencer(SequencerParam::GatedMode)
                .spec()
                .choice_label(sequence.gated_mode.index()),
            "tracks": gated_tracks,
        },
    })
}

/// Typed updates that turn `old` into `new`, changed fields only.
pub fn sequence_updates(old: &LayerSequence, new: &LayerSequence) -> Vec<SequenceUpdate> {
    let mut updates = Vec::new();
    if old.sequencer_type != new.sequencer_type {
        updates.push(SequenceUpdate::Type(new.sequencer_type));
    }
    if old.gated_mode != new.gated_mode {
        updates.push(SequenceUpdate::GatedMode(new.gated_mode));
    }
    for (track, (old_track, new_track)) in
        old.gated.tracks.iter().zip(&new.gated.tracks).enumerate()
    {
        if old_track.destination != new_track.destination {
            updates.push(SequenceUpdate::GatedDestination {
                track: track as u8,
                destination: new_track.destination,
            });
        }
        for (step, (old_step, new_step)) in old_track.steps.iter().zip(&new_track.steps).enumerate()
        {
            if old_step != new_step {
                updates.push(SequenceUpdate::GatedStep {
                    track: track as u8,
                    step: step as u8,
                    value: *new_step,
                });
            }
        }
    }
    for (step, (old_step, new_step)) in old.poly.steps.iter().zip(&new.poly.steps).enumerate() {
        for (lane, (old_lane, new_lane)) in old_step.lanes.iter().zip(&new_step.lanes).enumerate() {
            if old_lane != new_lane {
                updates.push(SequenceUpdate::PolyLaneStep {
                    step: step as u8,
                    lane: lane as u8,
                    value: *new_lane,
                });
            }
        }
    }
    if old.poly_length != new.poly_length {
        updates.push(SequenceUpdate::PolyLength(new.poly_length));
    }
    if old.gated_length != new.gated_length {
        updates.push(SequenceUpdate::GatedLength(new.gated_length));
    }
    updates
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

    use synth_prophet::rev2::{
        GatedDestination, GatedSequencerMode, GatedStep, LayerSequence, ModDestination, PolyNote,
        PolyVelocity, SequenceUpdate, SequencerType,
    };

    use crate::mcp::sequence::{
        GatedTrackInput, GatedValueInput, NoteInput, PolyStepInput, SequenceEdit,
        build_gated_tracks, build_poly, parse_gated_mode, sequence_json, sequence_updates,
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
    fn edits_select_the_sequencer_and_diff_to_lane_updates() {
        let old = LayerSequence {
            sequencer_type: SequencerType::Gated,
            ..LayerSequence::default()
        };
        let poly = build_poly(&[step(&["C3", "E3"], None)]).unwrap();
        let new = SequenceEdit::Poly(Box::new(poly)).apply(&old);
        assert_eq!(new.sequencer_type, SequencerType::Polyphonic);

        let updates = sequence_updates(&old, &new);
        assert_eq!(updates[0], SequenceUpdate::Type(SequencerType::Polyphonic));
        assert_eq!(
            updates.len(),
            4,
            "type, two changed lanes and the length: {updates:?}"
        );
        assert_eq!(updates[3], SequenceUpdate::PolyLength(1));
        let mut replayed = old;
        for update in updates {
            replayed.apply(update);
        }
        assert_eq!(replayed, new);
        assert!(sequence_updates(&new, &new).is_empty());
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
        let sequence = SequenceEdit::Poly(Box::new(poly)).apply(&LayerSequence::default());
        let view = sequence_json(&sequence);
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
