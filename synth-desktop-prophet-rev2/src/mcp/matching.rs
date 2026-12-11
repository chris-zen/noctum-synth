//! Tools for reproducing a sound: load an example of it and read what it is
//! made of.

use std::{path::PathBuf, sync::Arc};

use parking_lot::Mutex;
use rmcp::{
    ErrorData,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    tool, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use synth_analysis::{
    audio::db,
    features::extract,
    image::spectrogram_png,
    load::{Clip, ClipRequest, load_clip},
    tempo::Tempo,
    time::{format_time, parse_time},
    transcribe::{NoteEvent, Transcription, transcribe},
};
use synth_desktop_core::mcp::{
    analysis::base64,
    notes::parse_note,
    references::{Reference, ReferenceStore, resolve_audio_path},
    report::{Section, note_features_json, notes_json, overall_json, short},
};

use crate::mcp::{
    bridge::RenderSnapshot,
    server::{NoctumTools, error_result, json_result},
};

/// Rate references are analysed and candidates rendered at, whatever the audio
/// device uses.
pub const ANALYSIS_RATE: u32 = 48_000;
/// Most notes a reference can be given.
const MAX_NOTES: usize = 128;
/// Steps a polyphonic sequence holds.
const MAX_STEPS: usize = 64;

/// References and attempts, kept while the app runs.
pub type SharedStore = Arc<Mutex<ReferenceStore<RenderSnapshot>>>;

/// What the matching tools share between calls.
#[derive(Clone)]
pub struct Matching {
    pub store: SharedStore,
    /// Where file names without a folder are looked up.
    pub folder: Option<PathBuf>,
    /// Network clients may only read files inside `folder`.
    pub restricted: bool,
    /// One analysis at a time, so the live audio keeps its share of the machine.
    jobs: Arc<tokio::sync::Mutex<()>>,
}

impl Matching {
    pub fn new(store: SharedStore, folder: Option<PathBuf>, restricted: bool) -> Self {
        Self {
            store,
            folder,
            restricted,
            jobs: Default::default(),
        }
    }

    /// Runs heavy work off the server's threads.
    pub async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, String> {
        let _turn = self.jobs.lock().await;
        tokio::task::spawn_blocking(work)
            .await
            .map_err(|error| format!("Analysis failed: {error}"))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadReferenceArgs {
    /// Path of a .wav file; "~/..." works, and a bare name is looked up in the app's
    /// references folder.
    pub path: String,
    /// Where the part starts: seconds (83.5) or "1:23". Omit for the beginning.
    #[serde(default)]
    pub start: Option<Value>,
    /// Where it ends. Omit for 8 seconds after the start; at most 30 seconds.
    #[serde(default)]
    pub end: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteInput {
    /// Note name (C3 = middle C) or MIDI number.
    pub note: Value,
    /// Seconds from the start of the reference; omit to follow the previous note.
    #[serde(default)]
    pub start_s: Option<f32>,
    /// How long the key is held; omit to hold until the next note or the end.
    #[serde(default)]
    pub length_s: Option<f32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct TranscribeArgs {
    /// Reference id; omit for the last one loaded.
    #[serde(default)]
    pub reference: Option<String>,
    /// Corrected notes, replacing what was heard; comparisons then play these.
    #[serde(default)]
    pub notes: Option<Vec<NoteInput>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DescribeAudioArgs {
    /// Reference id; omit to list the loaded references.
    #[serde(default)]
    pub reference: Option<String>,
    /// Index of the note to describe, as transcribe lists it; omit for the longest.
    #[serde(default)]
    pub note: Option<usize>,
    /// Any of "envelope", "pitch", "harmonics", "spectrum"; omit for all.
    #[serde(default)]
    pub sections: Option<Vec<String>>,
    /// Include a spectrogram image (default false).
    #[serde(default)]
    pub spectrogram: bool,
}

#[tool_router(router = matching_router, vis = "pub(crate)")]
impl NoctumTools {
    #[tool(
        description = "Loads part of a WAV file as a reference sound to reproduce, and listens to it: notes, tempo, tuning and level. The sound must play alone (a single note, a stem, a solo passage); in a full mix or with chords the notes and comparisons are unreliable. Give start and end as seconds or \"1:23\". Nothing on the synth changes."
    )]
    async fn load_reference(
        &self,
        Parameters(args): Parameters<LoadReferenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match self.load(args).await {
            Ok(report) => Ok(json_result(&report)),
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "The notes of a reference: pitch, start, held length, level and confidence, with tempo, tuning offset and, when there is a tempo, arguments ready for set_sequence. Pass notes to correct what was heard; compare then plays the corrected notes."
    )]
    async fn transcribe(
        &self,
        Parameters(args): Parameters<TranscribeArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match self.notes_of(args) {
            Ok(report) => Ok(json_result(&report)),
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "What a reference sounds like in numbers, for one of its notes: envelope times and curve, pitch and vibrato, harmonic levels over time, spectrum, brightness over time, noise and stereo width. Without a reference id, lists the loaded references."
    )]
    async fn describe_audio(
        &self,
        Parameters(args): Parameters<DescribeAudioArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match self.describe(args).await {
            Ok((report, image)) => {
                let mut result = json_result(&report);
                if let Some(png) = image {
                    result
                        .content
                        .push(ContentBlock::image(base64(&png), "image/png"));
                }
                Ok(result)
            }
            Err(error) => Ok(error_result(error)),
        }
    }
}

impl NoctumTools {
    async fn load(&self, args: LoadReferenceArgs) -> Result<Value, String> {
        let folder = self.matching.folder.clone();
        if let Some(folder) = &folder
            && self.matching.restricted
        {
            // So that there is somewhere to put the file the error asks for.
            let _ = std::fs::create_dir_all(folder);
        }
        let path = resolve_audio_path(&args.path, folder.as_deref(), self.matching.restricted)?;
        let request = ClipRequest {
            start_s: time_argument(args.start.as_ref())?,
            end_s: time_argument(args.end.as_ref())?,
            padding_s: 0.0,
            sample_rate: ANALYSIS_RATE,
        };
        let file = path.clone();
        let (clip, heard) = self
            .matching
            .run(move || {
                load_clip(&file, &request).map(|clip| {
                    let heard = transcribe(&clip.audio);
                    (clip, heard)
                })
            })
            .await?
            .map_err(|error| error.to_string())?;
        let Clip {
            audio,
            region,
            mut warnings,
            ..
        } = clip;
        let channels = if audio.is_stereo() { "stereo" } else { "mono" };
        let peak_db = db(audio.peak());
        if heard.notes.is_empty() {
            warnings.push(
                "No notes were heard; give them with transcribe's notes before comparing"
                    .to_owned(),
            );
        }
        if heard.unpitched > 0 {
            warnings.push(format!(
                "{} sounds had no clear pitch and are not in the notes",
                heard.unpitched
            ));
        }
        let reference = self.matching.store.lock().add(path, region, audio, heard);
        let mut report = reference_json(&reference);
        report["channels"] = json!(channels);
        report["peak_db"] = short(peak_db);
        report["tempo_bpm"] = tempo_json(reference.heard.tempo);
        report["tuning_cents"] = short(reference.heard.tuning_cents);
        report["notes"] = notes_json(&reference.notes);
        report["warnings"] = json!(warnings);
        Ok(report)
    }

    fn notes_of(&self, args: TranscribeArgs) -> Result<Value, String> {
        let mut reference = self.matching.store.lock().get(args.reference.as_deref())?;
        if let Some(inputs) = &args.notes {
            reference.notes = corrected_notes(inputs, &reference)?;
            self.matching
                .store
                .lock()
                .set_notes(&reference.id, reference.notes.clone());
        }
        let Transcription {
            tempo,
            tuning_cents,
            ..
        } = *reference.heard;
        let mut report = reference_json(&reference);
        report["tempo_bpm"] = tempo_json(tempo);
        report["tuning_cents"] = short(tuning_cents);
        report["notes"] = notes_json(&reference.notes);
        report["set_sequence"] =
            sequence_arguments(&reference.notes, tempo, tuning_cents).unwrap_or(Value::Null);
        Ok(report)
    }

    async fn describe(&self, args: DescribeAudioArgs) -> Result<(Value, Option<Vec<u8>>), String> {
        let Some(id) = args.reference else {
            let store = self.matching.store.lock();
            let references: Vec<Value> = store.references().map(reference_json).collect();
            return Ok((
                json!({
                    "references": references,
                    "references_folder": self.matching.folder,
                }),
                None,
            ));
        };
        let reference = self.matching.store.lock().get(Some(&id))?;
        let sections = match &args.sections {
            Some(names) if !names.is_empty() => names
                .iter()
                .map(|name| Section::parse(name))
                .collect::<Result<Vec<_>, _>>()?,
            _ => Section::ALL.to_vec(),
        };
        let chosen = match args.note {
            Some(index) if index < reference.notes.len() => index,
            Some(index) => {
                return Err(format!(
                    "There is no note {index}; the reference has {}",
                    reference.notes.len()
                ));
            }
            None => (0..reference.notes.len())
                .max_by(|a, b| {
                    reference.notes[*a]
                        .length_s
                        .total_cmp(&reference.notes[*b].length_s)
                })
                .ok_or("The reference has no notes; give them with transcribe")?,
        };
        let audio = Arc::clone(&reference.audio);
        let notes = reference.notes.clone();
        let want_image = args.spectrogram;
        let (features, image) = self
            .matching
            .run(move || {
                let features = extract(&audio, &notes);
                let image = want_image
                    .then(|| spectrogram_png(&audio.mono(), audio.sample_rate as f32))
                    .flatten();
                (features, image)
            })
            .await?;
        let start_s = reference.notes[chosen].start_s;
        let note = features
            .notes
            .iter()
            .find(|note| note.note.start_s == start_s)
            .ok_or("That note lies outside the reference")?;
        let mut report = overall_json(&features);
        report["reference"] = json!(reference.id);
        report["notes_total"] = json!(reference.notes.len());
        report["note_index"] = json!(chosen);
        report["note"] = note_features_json(note, &sections);
        Ok((report, image))
    }
}

fn reference_json(reference: &Reference) -> Value {
    json!({
        "reference": reference.id,
        "file": reference.path.display().to_string(),
        "from": format_time(reference.region.start_s),
        "to": format_time(reference.region.end_s),
        "seconds": short(reference.region.duration_s() as f32),
        "note_count": reference.notes.len(),
    })
}

fn tempo_json(tempo: Option<Tempo>) -> Value {
    tempo.map_or(Value::Null, |tempo| {
        json!({
            "bpm": short(tempo.bpm),
            "fit": short(tempo.fit),
            "about": "half or double this may be the intended tempo",
        })
    })
}

fn time_argument(value: Option<&Value>) -> Result<Option<f64>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => Ok(number.as_f64()),
        Some(Value::String(text)) => parse_time(text).map(Some).map_err(|e| e.to_string()),
        Some(other) => Err(format!("Expected a time, got {other}")),
    }
}

/// The notes a client gave, with the gaps filled in.
fn corrected_notes(inputs: &[NoteInput], reference: &Reference) -> Result<Vec<NoteEvent>, String> {
    if inputs.is_empty() || inputs.len() > MAX_NOTES {
        return Err(format!("Give 1 to {MAX_NOTES} notes"));
    }
    let duration_s = reference.audio.duration_s() as f32;
    // Notes are given as meant; the reference may be tuned away from that.
    let tuning = reference.heard.tuning_cents / 100.0;
    let level_db = db(reference.audio.peak());
    let mut notes: Vec<NoteEvent> = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        let start_s = input.start_s.unwrap_or_else(|| {
            notes
                .last()
                .map_or(0.0, |note| note.start_s + note.length_s)
        });
        if !(0.0..duration_s).contains(&start_s) {
            return Err(format!(
                "Note {index} starts at {start_s} s, outside the {duration_s:.2} s reference"
            ));
        }
        if notes.last().is_some_and(|note| start_s <= note.start_s) {
            return Err("Give the notes in the order they start, one at a time".to_owned());
        }
        let next_s = inputs.get(index + 1).and_then(|next| next.start_s);
        let length_s = input
            .length_s
            .unwrap_or_else(|| next_s.unwrap_or(duration_s) - start_s)
            .clamp(0.02, duration_s - start_s);
        notes.push(NoteEvent {
            midi: f32::from(parse_note(&input.note)?) + tuning,
            start_s,
            length_s,
            level_db,
            confidence: 1.0,
        });
    }
    Ok(notes)
}

/// The notes on a sixteenth-note grid, as `set_sequence` takes them. A step
/// gates for half its length and each tie adds a whole step.
fn sequence_arguments(
    notes: &[NoteEvent],
    tempo: Option<Tempo>,
    tuning_cents: f32,
) -> Option<Value> {
    let bpm = tempo?.bpm;
    let first_s = notes.first()?.start_s;
    let step_s = 15.0 / bpm;
    let step_of = |time_s: f32| ((time_s - first_s) / step_s).round() as usize;
    let mut steps: Vec<Value> = Vec::new();
    let mut truncated = false;
    for (index, note) in notes.iter().enumerate() {
        let at = step_of(note.start_s);
        if at >= MAX_STEPS {
            truncated = true;
            break;
        }
        let next = notes.get(index + 1).map(|next| step_of(next.start_s));
        let held = ((note.length_s / step_s + 0.5).round() as usize).max(1);
        let end = (at + held).min(next.unwrap_or(MAX_STEPS)).min(MAX_STEPS);
        steps.resize(steps.len().max(at), json!({}));
        steps.truncate(at);
        let midi = (note.midi - tuning_cents / 100.0).round() as u8;
        steps.push(json!({"notes": [midi]}));
        steps.resize(steps.len().max(end), json!({"tie": true}));
    }
    // Finish the bar, so that the loop keeps time.
    steps.resize(steps.len().next_multiple_of(16).min(MAX_STEPS), json!({}));
    Some(json!({
        "bpm": short(bpm),
        "clock_divide": "1/16",
        "steps": steps,
        "truncated": truncated,
    }))
}

#[cfg(test)]
mod tests {
    use synth_analysis::{tempo::Tempo, transcribe::NoteEvent};

    use crate::mcp::{
        matching::sequence_arguments,
        sequence::{PolyStepInput, build_poly},
    };

    #[test]
    fn notes_become_steps_the_sequencer_accepts() {
        // At 120 BPM a sixteenth is 0.125 s.
        let tempo = Tempo {
            bpm: 120.0,
            fit: 1.0,
        };
        let notes = [
            note(40.2, 0.1, 0.06),
            note(43.2, 0.35, 0.44),
            note(45.2, 1.1, 0.06),
        ];
        let arguments = sequence_arguments(&notes, Some(tempo), 20.0).unwrap();
        let steps = arguments["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 16);
        assert_eq!(steps[0]["notes"][0], 40);
        assert_eq!(steps[1], serde_json::json!({}));
        assert_eq!(steps[2]["notes"][0], 43);
        for tied in &steps[3..6] {
            assert_eq!(tied["tie"], true);
        }
        assert_eq!(steps[6], serde_json::json!({}));
        assert_eq!(steps[8]["notes"][0], 45);
        let parsed: Vec<PolyStepInput> =
            serde_json::from_value(arguments["steps"].clone()).unwrap();
        build_poly(&parsed).unwrap();
        assert_eq!(sequence_arguments(&notes, None, 0.0), None);
    }

    fn note(midi: f32, start_s: f32, length_s: f32) -> NoteEvent {
        NoteEvent {
            midi,
            start_s,
            length_s,
            level_db: -6.0,
            confidence: 1.0,
        }
    }
}
