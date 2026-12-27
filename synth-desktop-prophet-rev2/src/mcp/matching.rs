//! Tools for reproducing a sound: load an example of it, read what it is made
//! of, and compare patches with it.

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
    audio::{Audio, db},
    compare::{Comparison, Options, compare},
    features::extract,
    image::{comparison_png, spectrogram_png},
    load::{Clip, ClipRequest, load_clip},
    tempo::Tempo,
    time::{format_time, parse_time},
    transcribe::{DOUBT_CONFIDENCE, Doubt, NoteEvent, Transcription, doubts, transcribe},
};
use synth_desktop_core::mcp::{
    analysis::{Rendered, base64},
    notes::{note_name, parse_note},
    profile::{Sound, changes as profile_changes, profile, write_level_matched},
    references::{Attempt, Reference, ReferenceStore, resolve_audio_path},
    report::{Section, comparison_json, note_features_json, notes_json, overall_json, short},
};
use synth_prophet::rev2::LayerId;

use crate::mcp::{
    bridge::{McpOp, PatchSource, RenderSnapshot, call_json, snapshot},
    hints::hints,
    params::{layer_params, modulation_routes},
    render::{RenderNote, RenderRequest, render_async},
    schema::{NoteRangeSchema, NoteSchema, TimeSchema},
    server::{NoctumTools, error_result, json_result},
};

/// Rate references are analysed and candidates rendered at, whatever the audio
/// device uses.
pub const ANALYSIS_RATE: u32 = 48_000;
/// Most notes a reference can be given.
const MAX_NOTES: usize = 128;
/// Steps a polyphonic sequence holds.
const MAX_STEPS: usize = 64;
/// Velocity candidates are played at.
const DEFAULT_VELOCITY: u8 = 100;
/// A left-out note this close after the one before it is part of that note's time.
const JOIN_GAP_S: f32 = 0.05;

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
    #[schemars(with = "Option<TimeSchema>")]
    pub start: Option<Value>,
    /// Where it ends. Omit for 8 seconds after the start; at most 30 seconds.
    #[serde(default)]
    #[schemars(with = "Option<TimeSchema>")]
    pub end: Option<Value>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteInput {
    /// MIDI number (60 = middle C) or note name (C3 = middle C).
    #[schemars(with = "NoteSchema")]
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

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct CompareArgs {
    /// Reference id; omit for the last one loaded.
    #[serde(default)]
    pub reference: Option<String>,
    /// "current" (default) for the sound being edited, a buffer id, or the name of a saved patch.
    #[serde(default)]
    pub source: Option<String>,
    /// What this attempt tries, to recognise it in list_attempts.
    #[serde(default)]
    pub label: Option<String>,
    /// Velocity 1-127 the notes are played with (default 100).
    #[serde(default)]
    pub velocity: Option<u8>,
    /// Include an image: reference, candidate and difference spectrograms (default false).
    #[serde(default)]
    pub spectrogram: bool,
    /// Notes the transcription doubts (listed in the report) are left out of the comparison.
    /// Notes to compare anyway: indices as transcribe lists them, or ranges such as "3-5".
    #[serde(default)]
    #[schemars(with = "Option<Vec<NoteRangeSchema>>")]
    pub include_notes: Option<Vec<Value>>,
    /// More notes to leave out, as indices or ranges such as "3-5".
    #[serde(default)]
    #[schemars(with = "Option<Vec<NoteRangeSchema>>")]
    pub leave_out_notes: Option<Vec<Value>>,
    /// Notes whose pitch confidence is below this are doubted (default 0.7; 0 trusts them all).
    #[serde(default)]
    pub min_confidence: Option<f32>,
    /// Compare every note as transcribed, doubted or not (default false).
    #[serde(default)]
    pub all_notes: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ListAttemptsArgs {
    /// Reference id; omit for the last one loaded.
    #[serde(default)]
    pub reference: Option<String>,
    /// Two attempt ids, to see what changed between them: the parameters, and how attack,
    /// centroid, upper harmonics and crest factor moved, toward the reference or away.
    #[serde(default)]
    pub between: Option<Vec<String>>,
    /// With between: also write the reference and both attempts as WAV files at the
    /// reference's loudness, for the user to open (default false). Only the newest attempts
    /// keep their audio.
    #[serde(default)]
    pub listen: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApplyAttemptArgs {
    /// Attempt id such as "try3".
    pub attempt: String,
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

    #[tool(
        name = "compare",
        description = "Plays the reference's notes on a patch, offline, and compares the result with the reference: a score 0-100 (only meaningful against the same reference), a distance per aspect (1 = clearly audible), and up to five differences, each with controls to try. Notes the transcription doubts (too short, far from the rest of the line, unclear pitch) are left out and listed under transcription; include_notes or all_notes brings them back. Records the attempt. The live synth and what the user hears do not change."
    )]
    async fn compare_patch(
        &self,
        Parameters(args): Parameters<CompareArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match self.attempt(args).await {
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

    #[tool(
        description = "The attempts made at a reference with their scores, or with between: [a, b], which parameters and distances differ between two of them and how attack, centroid, upper harmonics and crest factor moved, toward the reference or away; with listen: true it also writes the reference and both attempts as WAV files at one loudness for the user to open."
    )]
    async fn list_attempts(
        &self,
        Parameters(args): Parameters<ListAttemptsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match self.attempts(args) {
            Ok(report) => Ok(json_result(&report)),
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "Loads the patch of an attempt into the live synth, replacing the sound being edited; unsaved changes are lost, so ask the user first if they may have some. Nothing is written to disk until save_patch."
    )]
    async fn apply_attempt(
        &self,
        Parameters(args): Parameters<ApplyAttemptArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let found = self
            .matching
            .store
            .lock()
            .attempt(args.attempt.trim())
            .map(|attempt| McpOp::ApplyPatch {
                patch: Box::new(attempt.patch.patch.clone()),
                edit_layer: attempt.patch.edit_layer,
                filter_type: attempt.patch.filter_type,
            });
        match found {
            Ok(op) => match call_json(&self.bridge, op).await {
                Ok(summary) => Ok(json_result(&summary)),
                Err(error) => Ok(error_result(error)),
            },
            Err(error) => Ok(error_result(error)),
        }
    }
}

impl NoctumTools {
    async fn attempt(&self, args: CompareArgs) -> Result<(Value, Option<Vec<u8>>), String> {
        let reference = self.matching.store.lock().get(args.reference.as_deref())?;
        let source = match args.source.as_deref().map(str::trim) {
            None | Some("") | Some("current") => PatchSource::Current,
            Some(name) => PatchSource::Named(name.to_owned()),
        };
        let mut snapshot = snapshot(&self.bridge, source).await?;
        snapshot.sample_rate = ANALYSIS_RATE;
        let choice = NoteChoice::new(&args, &reference)?;
        let plan = Playback::new(
            &reference,
            self.max_render_seconds,
            args.velocity.unwrap_or(DEFAULT_VELOCITY),
            &choice,
        )?;
        let rendered = render_async(snapshot.clone(), plan.request.clone()).await?;
        let tuning_cents = reference.heard.tuning_cents;
        let audio = Arc::clone(&reference.audio);
        let want_image = args.spectrogram;
        let warnings = plan.warnings.clone();
        let transcription = plan.transcription_json(&reference);
        let Judged {
            comparison,
            image,
            sound,
        } = self
            .matching
            .run(move || judge(&audio, &plan, rendered, tuning_cents, want_image))
            .await?;

        let label = args
            .label
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| snapshot.name.clone());
        let (mut report, differences) = comparison_json(&comparison);
        let differences: Vec<Value> = differences
            .into_iter()
            .zip(&comparison.differences)
            .map(|(mut entry, difference)| {
                entry.insert("try".into(), json!(hints(difference, &snapshot)));
                Value::Object(entry)
            })
            .collect();
        report.insert("differences".into(), Value::Array(differences));
        report.insert("reference".into(), json!(reference.id));
        report.insert("patch".into(), json!(snapshot.name));
        report.insert("transcription".into(), transcription);
        if tuning_cents.abs() > 5.0 {
            report.insert(
                "reference_tuning_cents_not_matched".into(),
                short(tuning_cents),
            );
        }
        if !warnings.is_empty() {
            report.insert("warnings".into(), json!(warnings));
        }
        let mut store = self.matching.store.lock();
        report.insert(
            "best_before".into(),
            store.best(&reference.id).map_or(Value::Null, summary_json),
        );
        let id = store.record(&reference.id, label, comparison, snapshot);
        store.set_sound(&id, sound);
        report.insert("attempt".into(), json!(id));
        Ok((Value::Object(report), image))
    }

    fn attempts(&self, args: ListAttemptsArgs) -> Result<Value, String> {
        let store = self.matching.store.lock();
        if let Some(between) = &args.between {
            let [first, second] = between.as_slice() else {
                return Err("between takes two attempt ids".to_owned());
            };
            let (first, second) = (store.attempt(first.trim())?, store.attempt(second.trim())?);
            let mut report = changes_json(first, second);
            if let (Some(a), Some(b)) = (&first.sound, &second.sound) {
                report["sound_changes"] = profile_changes(&a.profile, &b.profile, &b.reference);
                report["sound_changes_about"] = json!(
                    "Measured relative within each note, so loudness does not matter: attack \
                     in s, centroid in Hz, upper_harmonics = harmonics above the 4th in dB \
                     of the whole, crest = peak over RMS in dB"
                );
            }
            if args.listen {
                let reference = store.get(Some(&first.reference_id))?;
                let folder =
                    self.matching.folder.clone().ok_or(
                        "There is no references folder to write the WAV files in".to_owned(),
                    )?;
                let (Some(a), Some(b)) = (
                    first.sound.as_ref().and_then(|s| s.audio.clone()),
                    second.sound.as_ref().and_then(|s| s.audio.clone()),
                ) else {
                    return Err("Only the newest attempts keep their audio; \
                        make the attempts again to listen"
                        .to_owned());
                };
                report["files"] = json!(write_level_matched(
                    &folder.join("compare"),
                    &reference.id,
                    &reference.audio,
                    &[(&first.id, &a), (&second.id, &b)],
                )?);
            }
            return Ok(report);
        }
        let reference = store.get(args.reference.as_deref())?;
        let attempts: Vec<Value> = store.attempts(&reference.id).map(summary_json).collect();
        Ok(json!({
            "reference": reference.id,
            "attempts": attempts,
            "best": store.best(&reference.id).map(|attempt| attempt.id.clone()),
        }))
    }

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
        report["notes"] = flagged_notes_json(&reference);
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
        report["notes"] = flagged_notes_json(&reference);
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

/// What a candidate is asked to play, and the notes both sides are measured by.
struct Playback {
    request: RenderRequest,
    wanted: Vec<NoteEvent>,
    played: Vec<NoteEvent>,
    warnings: Vec<String>,
    left_out: Vec<LeftOut>,
}

/// A note of the reference that a comparison does not play.
struct LeftOut {
    index: usize,
    reason: &'static str,
}

/// Which notes of a reference a comparison plays.
struct NoteChoice {
    /// Per note: why it is doubted, if it is.
    doubts: Vec<Option<Doubt>>,
    include: Vec<usize>,
    leave_out: Vec<usize>,
    all: bool,
}

impl NoteChoice {
    fn new(args: &CompareArgs, reference: &Reference) -> Result<Self, String> {
        let count = reference.notes.len();
        let min_confidence = args.min_confidence.unwrap_or(DOUBT_CONFIDENCE);
        Ok(Self {
            doubts: doubted(reference, min_confidence),
            include: note_indices(args.include_notes.as_deref(), count)?,
            leave_out: note_indices(args.leave_out_notes.as_deref(), count)?,
            all: args.all_notes,
        })
    }

    /// Why note `index` is not played, or `None` if it is.
    fn left_out(&self, index: usize) -> Option<&'static str> {
        if self.all {
            return None;
        }
        if self.leave_out.contains(&index) {
            return Some("left out as asked");
        }
        match self.doubts[index] {
            Some(doubt) if !self.include.contains(&index) => Some(doubt.reason()),
            _ => None,
        }
    }
}

/// Why each note of the reference is doubted. Notes a client gave are not.
fn doubted(reference: &Reference, min_confidence: f32) -> Vec<Option<Doubt>> {
    if reference.corrected {
        vec![None; reference.notes.len()]
    } else {
        doubts(&reference.notes, min_confidence)
    }
}

/// Indices such as 4, or ranges such as "3-5" (both ends included), in a note list of `count`.
fn note_indices(values: Option<&[Value]>, count: usize) -> Result<Vec<usize>, String> {
    let mut found = Vec::new();
    for value in values.unwrap_or_default() {
        let (first, last) = match value {
            Value::Number(number) => {
                let index = number.as_u64().ok_or("Notes are numbered from 0")? as usize;
                (index, index)
            }
            Value::String(text) => {
                let (first, last) = text.split_once('-').unwrap_or((text, text));
                let parse = |part: &str| {
                    part.trim()
                        .parse::<usize>()
                        .map_err(|_| format!("\"{text}\" is not a note index or a range like 3-5"))
                };
                (parse(first)?, parse(last)?)
            }
            other => return Err(format!("Expected a note index or range, got {other}")),
        };
        if first > last || last >= count {
            return Err(format!(
                "Notes {first}-{last} are not in the reference, which has {count} notes (0-{})",
                count.saturating_sub(1)
            ));
        }
        found.extend(first..=last);
    }
    Ok(found)
}

/// The listed notes, with the reason beside each one the transcription doubts.
fn flagged_notes_json(reference: &Reference) -> Value {
    let mut notes = notes_json(&reference.notes);
    for (entry, doubt) in notes
        .as_array_mut()
        .into_iter()
        .flatten()
        .zip(doubted(reference, DOUBT_CONFIDENCE))
    {
        if let Some(doubt) = doubt {
            entry["doubtful"] = json!(doubt.reason());
        }
    }
    notes
}

impl Playback {
    fn new(
        reference: &Reference,
        max_seconds: f32,
        velocity: u8,
        choice: &NoteChoice,
    ) -> Result<Self, String> {
        if reference.notes.is_empty() {
            return Err("The reference has no notes; give them with transcribe".to_owned());
        }
        let full_s = reference.audio.duration_s() as f32;
        let duration_s = full_s.min(max_seconds);
        let mut warnings = Vec::new();
        if duration_s < full_s {
            warnings.push(format!(
                "Only the first {duration_s} s were compared: the app's render limit"
            ));
        }
        let tuning = reference.heard.tuning_cents / 100.0;
        let mut wanted: Vec<NoteEvent> = Vec::new();
        let mut left_out = Vec::new();
        for (index, note) in reference.notes.iter().enumerate() {
            if note.start_s >= duration_s {
                continue;
            }
            let Some(reason) = choice.left_out(index) else {
                wanted.push(*note);
                continue;
            };
            left_out.push(LeftOut { index, reason });
            // The note before it goes on sounding through the gap.
            if let Some(before) = wanted.last_mut()
                && before.start_s + before.length_s >= note.start_s - JOIN_GAP_S
            {
                let end_s = (note.start_s + note.length_s).max(before.start_s + before.length_s);
                before.length_s = end_s - before.start_s;
            }
        }
        if wanted.is_empty() {
            return Err(
                "Every note is doubted or left out; pass all_notes: true, or include_notes, to \
                 compare them anyway"
                    .to_owned(),
            );
        }
        let played: Vec<NoteEvent> = wanted
            .iter()
            .map(|note| NoteEvent {
                midi: (note.midi - tuning).round().clamp(0.0, 127.0),
                ..*note
            })
            .collect();
        let notes = played
            .iter()
            .map(|note| RenderNote {
                note: note.midi as u8,
                velocity: f32::from(velocity.clamp(1, 127)) / 127.0,
                start_s: note.start_s,
                length_s: note.length_s,
            })
            .collect();
        Ok(Self {
            request: RenderRequest {
                notes,
                duration_s,
                run_sequencer: false,
            },
            wanted,
            played,
            warnings,
            left_out,
        })
    }

    /// How much of the transcription the score rests on.
    fn transcription_json(&self, reference: &Reference) -> Value {
        let mean_confidence =
            self.wanted.iter().map(|note| note.confidence).sum::<f32>() / self.wanted.len() as f32;
        let mut report = json!({
            "notes_compared": self.wanted.len(),
            "notes_in_reference": reference.notes.len(),
            "mean_confidence": short(mean_confidence),
        });
        if !self.left_out.is_empty() {
            report["left_out"] = self
                .left_out
                .iter()
                .map(|left| {
                    let note = &reference.notes[left.index];
                    json!({
                        "note": left.index,
                        "name": note_name(note.midi.round().clamp(0.0, 127.0) as u8),
                        "start_s": short(note.start_s),
                        "confidence": short(note.confidence),
                        "reason": left.reason,
                    })
                })
                .collect();
            report["about"] = json!(
                "The score covers the notes compared only. Left-out notes can be compared with \
                 include_notes or all_notes, or corrected with transcribe"
            );
        }
        report
    }
}

/// What judging a render found.
struct Judged {
    comparison: Comparison,
    image: Option<Vec<u8>>,
    sound: Sound,
}

fn judge(
    reference: &Audio,
    plan: &Playback,
    rendered: Rendered,
    tuning_cents: f32,
    want_image: bool,
) -> Judged {
    let candidate = Audio::stereo_from(rendered.sample_rate, rendered.left, rendered.right);
    let heard = extract(reference, &plan.wanted);
    let made = extract(&candidate, &plan.played);
    let comparison = compare(&heard, &made, Options { tuning_cents });
    let image = want_image
        .then(|| {
            comparison_png(
                &reference.mono(),
                &candidate.mono(),
                reference.sample_rate as f32,
            )
        })
        .flatten();
    let sound = Sound {
        profile: profile(&made, &candidate),
        reference: profile(&heard, reference),
        audio: Some(Arc::new(candidate)),
    };
    Judged {
        comparison,
        image,
        sound,
    }
}

fn summary_json(attempt: &Attempt<RenderSnapshot>) -> Value {
    json!({
        "attempt": attempt.id,
        "label": attempt.label,
        "score": short(attempt.comparison.score),
        "differences": attempt
            .comparison
            .differences
            .iter()
            .map(|difference| difference.word())
            .collect::<Vec<_>>(),
    })
}

/// What differs between two attempts, in the patch and in the result.
fn changes_json(first: &Attempt<RenderSnapshot>, second: &Attempt<RenderSnapshot>) -> Value {
    let mut changed = Vec::new();
    for (id, name) in [(LayerId::A, "A"), (LayerId::B, "B")] {
        let before = first.patch.patch.layer(id);
        let after = second.patch.patch.layer(id);
        let new = layer_params(after, None);
        for (key, old) in layer_params(before, None) {
            if new.get(&key) != Some(&old) {
                changed.push(json!({
                    "layer": name, "param": key, "from": old, "to": new.get(&key),
                }));
            }
        }
        let routes = (modulation_routes(before), modulation_routes(after));
        if routes.0 != routes.1 {
            changed.push(json!({
                "layer": name, "param": "modulation", "from": routes.0, "to": routes.1,
            }));
        }
    }
    let side = |attempt: &Attempt<RenderSnapshot>| {
        let (mut report, _) = comparison_json(&attempt.comparison);
        report.insert("attempt".into(), json!(attempt.id));
        report.insert("label".into(), json!(attempt.label));
        report.insert(
            "filter_model".into(),
            json!(attempt.patch.filter_type.name()),
        );
        Value::Object(report)
    };
    json!({
        "from": side(first),
        "to": side(second),
        "changed": changed,
    })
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
    use std::{path::PathBuf, sync::Arc};

    use serde_json::json;
    use synth_analysis::{
        audio::Audio,
        tempo::Tempo,
        time::Region,
        transcribe::{NoteEvent, Transcription},
    };
    use synth_desktop_core::mcp::references::Reference;

    use crate::mcp::{
        matching::{CompareArgs, NoteChoice, Playback, flagged_notes_json, sequence_arguments},
        sequence::{PolyStepInput, build_poly},
    };

    fn reference_with(notes: Vec<NoteEvent>, corrected: bool) -> Reference {
        Reference {
            id: "ref1".into(),
            path: PathBuf::from("bass.wav"),
            region: Region {
                start_s: 0.0,
                end_s: 2.0,
            },
            audio: Arc::new(Audio::stereo_from(
                48_000,
                vec![0.0; 96_000],
                vec![0.0; 96_000],
            )),
            heard: Arc::new(Transcription::default()),
            notes,
            corrected,
        }
    }

    /// A bass line, with a short high click between its second and third notes.
    fn bass_with_click() -> Vec<NoteEvent> {
        vec![
            note(36.0, 0.0, 0.5),
            note(38.0, 0.5, 0.5),
            NoteEvent {
                confidence: 0.55,
                ..note(95.0, 0.98, 0.04)
            },
            note(41.0, 1.0, 0.5),
        ]
    }

    fn choice(args: CompareArgs, reference: &Reference) -> NoteChoice {
        NoteChoice::new(&args, reference).unwrap()
    }

    /// A patch compared with the transcription of its own render should score high.
    #[test]
    fn a_render_matches_the_render_of_its_own_transcription() {
        use synth_core::{
            MeasuredBankId,
            dsp::{BandlimitingMethod, FilterOversampling, FilterType},
        };
        use synth_prophet::rev2::{
            EnvId, EnvParam, LayerId, ParamId, Patch, ReverbAlgorithm, SourceEngineKind,
        };

        use crate::{
            mcp::{
                bridge::RenderSnapshot,
                render::{RenderNote, RenderRequest, render},
            },
            render_threads::RenderThreads,
        };

        let (score, heard, wanted) = std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(|| {
                let mut patch = Patch::default();
                patch
                    .layer_a
                    .set_param(ParamId::Env(EnvId::Amp, EnvParam::Release), 0.15);
                let snapshot = RenderSnapshot {
                    reverb_algorithm: ReverbAlgorithm::default(),
                    patch: patch.into(),
                    name: "own".into(),
                    edit_layer: LayerId::A,
                    filter_type: FilterType::default(),
                    filter_oversampling: FilterOversampling::Auto,
                    source_engine: SourceEngineKind::default_engine(),
                    blep_method: BandlimitingMethod::ALL[0],
                    measured_bank: MeasuredBankId::ALL[0].1,
                    sample_rate: 48_000,
                    render_threads: RenderThreads::AUTO,
                };
                let played = [
                    (36u8, 0.0f32, 0.4f32),
                    (38, 0.6, 0.4),
                    (41, 1.2, 0.4),
                    (36, 1.8, 0.2),
                ];
                let request = RenderRequest {
                    notes: played
                        .iter()
                        .map(|&(note, start_s, length_s)| RenderNote {
                            note,
                            velocity: 0.8,
                            start_s,
                            length_s,
                        })
                        .collect(),
                    duration_s: 2.6,
                    run_sequencer: false,
                };
                let rendered = render(&snapshot, &request).unwrap();
                let audio = Audio::stereo_from(48_000, rendered.left, rendered.right);
                let heard = synth_analysis::transcribe::transcribe(&audio);
                let reference = Reference {
                    id: "ref1".into(),
                    path: PathBuf::from("own.wav"),
                    region: Region {
                        start_s: 0.0,
                        end_s: 2.6,
                    },
                    audio: Arc::new(audio.clone()),
                    notes: heard.notes.clone(),
                    heard: Arc::new(heard.clone()),
                    corrected: false,
                };
                let plan = Playback::new(
                    &reference,
                    10.0,
                    100,
                    &choice(CompareArgs::default(), &reference),
                )
                .unwrap();
                let again = render(&snapshot, &plan.request).unwrap();
                let judged =
                    super::judge(&audio, &plan, again, reference.heard.tuning_cents, false);
                (judged.comparison.score, heard.notes, plan.wanted)
            })
            .unwrap()
            .join()
            .unwrap();
        // A slow swell into each note is one note, not two.
        let pitches: Vec<u8> = heard.iter().map(|note| note.midi.round() as u8).collect();
        assert_eq!(pitches, [36, 38, 41, 36], "{heard:?}");
        assert_eq!(wanted.len(), 4);
        // The last, short note is still held a little too long (its release is read as sustain).
        assert!(score >= 93.0, "{score}");
    }

    #[test]
    fn a_high_click_is_left_out_and_its_time_goes_to_the_note_before() {
        let reference = reference_with(bass_with_click(), false);
        let plan = Playback::new(
            &reference,
            10.0,
            100,
            &choice(CompareArgs::default(), &reference),
        )
        .unwrap();
        assert_eq!(plan.wanted.len(), 3);
        assert_eq!(plan.left_out.len(), 1);
        assert_eq!(plan.left_out[0].index, 2);
        // The second note now runs to where the click ended.
        assert!((plan.wanted[1].length_s - 0.52).abs() < 1e-4);
        let report = plan.transcription_json(&reference);
        assert_eq!(report["notes_compared"], 3);
        assert_eq!(report["left_out"][0]["name"], "B5");
        assert!(
            report["left_out"][0]["reason"]
                .as_str()
                .unwrap()
                .contains("register")
        );
    }

    #[test]
    fn a_doubted_note_can_be_brought_back_by_index_range_or_all_notes() {
        let reference = reference_with(bass_with_click(), false);
        for args in [
            CompareArgs {
                include_notes: Some(vec![json!(2)]),
                ..Default::default()
            },
            CompareArgs {
                include_notes: Some(vec![json!("1-2")]),
                ..Default::default()
            },
            CompareArgs {
                all_notes: true,
                ..Default::default()
            },
        ] {
            let plan = Playback::new(&reference, 10.0, 100, &choice(args, &reference)).unwrap();
            assert_eq!(plan.wanted.len(), 4);
        }
        let more = CompareArgs {
            leave_out_notes: Some(vec![json!(0)]),
            ..Default::default()
        };
        let plan = Playback::new(&reference, 10.0, 100, &choice(more, &reference)).unwrap();
        assert_eq!(plan.wanted.len(), 2);
        let outside = CompareArgs {
            include_notes: Some(vec![json!("3-9")]),
            ..Default::default()
        };
        assert!(NoteChoice::new(&outside, &reference).is_err());
    }

    #[test]
    fn notes_a_client_gave_are_not_doubted() {
        let reference = reference_with(bass_with_click(), true);
        let plan = Playback::new(
            &reference,
            10.0,
            100,
            &choice(CompareArgs::default(), &reference),
        )
        .unwrap();
        assert_eq!(plan.wanted.len(), 4);
        assert!(
            plan.transcription_json(&reference)
                .get("left_out")
                .is_none()
        );
        assert!(flagged_notes_json(&reference)[2].get("doubtful").is_none());
        let heard = reference_with(bass_with_click(), false);
        assert!(flagged_notes_json(&heard)[2].get("doubtful").is_some());
    }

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
