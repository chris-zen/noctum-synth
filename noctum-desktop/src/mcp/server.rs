//! The tools, resources and prompts that clients see.
//!
//! Each tool turns its arguments into an operation for the instrument and passes on
//! what it answers. The doc comments of the arguments are what clients read about
//! them.
//!
//! The tools and their descriptions are one fixed list for all instruments, since not
//! every client notices that a list changes. The examples in them are the Prophet
//! Rev2's, and an instrument refuses what it has no use for.
//!
//! Each client has a [`Connection`], which remembers of which instrument it last heard,
//! and makes the [`NoctumTools`] for one call.

use std::{sync::Arc, time::Duration};

use rmcp::{
    ErrorData, ServerHandler,
    handler::server::{router::tool::ToolRouter, tool::ToolCallContext, wrapper::Parameters},
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        GetPromptRequestParams, GetPromptResponse, GetPromptResult, Implementation,
        ListPromptsResult, ListResourcesResult, PaginatedRequestParams, Prompt, PromptArgument,
        PromptMessage, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
        Resource, ResourceContents, Role, ServerCapabilities, ServerConfig,
    },
    service::{RequestContext, RoleServer},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use noctum_desktop_core::mcp::{
    analysis::{analyse, base64, spectrogram_png},
    captures::save_wav,
    notes::{note_name, parse_note},
    op::{
        ArpeggiatorInput, BufferFrom, GatedTrackInput, LayerSetupInput, McpOp, McpReply,
        PatchSource, PolyStepInput, TransportCommand, ZoneInput,
    },
    params::normalize,
    render::{Controllers, RenderNote, RenderRequest},
};

use crate::{
    instrument::InstrumentKind,
    mcp::{
        Answer, AppOp, McpBridge, Reply, Snapshot,
        desks::{Desk, Desks, Heard, other_selected},
        matching::Matching,
        schema::{NoteSchema, ParamValueSchema, SlotSchema},
    },
};

/// Git revision this app was built from (with `-dirty` for uncommitted changes).
const BUILD_REVISION: &str = env!("NOCTUM_REVISION");
/// Changes when a tool is removed or an argument changes meaning.
const INTERFACE_VERSION: u32 = 1;
/// Longest note `play_note` holds.
const MAX_NOTE_MS: u64 = 10_000;
/// Default `play_note` length.
const DEFAULT_NOTE_MS: u64 = 800;
/// Silence added after the last note so releases and effects tails are heard.
const RENDER_TAIL_S: f32 = 1.5;
/// Render length when only the sequencer plays.
const SEQUENCER_RENDER_S: f32 = 6.0;
/// How long `select_instrument` waits for the audio to start with another engine.
const SELECT_TIMEOUT: Duration = Duration::from_secs(30);
/// These tell of the selected instrument themselves, so a client may call them without
/// knowing that it is another one now.
const TELL_THE_INSTRUMENT: [&str; 3] = ["describe_synth", "get_status", "select_instrument"];

const SEMANTICS_URI: &str = "synth://guide/semantics";
const GUIDE_URI: &str = "synth://guide/sound-design";
const PARAMETERS_URI: &str = "synth://parameters";
const CURRENT_PATCH_URI: &str = "synth://patch/current";

/// Server instructions sent to clients at initialization. Some clients repeat
/// them in every tool entry, so they stay short; the rules live in
/// `describe_synth` (`semantics`) and `synth://guide/semantics`.
const INSTRUCTIONS: &str = "\
Noctum plays one of several synths live on the user's computer. describe_synth tells which is \
selected and what it has; names and depths in tool descriptions are examples of one of them. \
The tools edit the patch the user hears, unless you pass a buffer. Only save_patch, \
new_patch and the folder tools write to disk.

Workflow: describe_synth once (parameters plus `semantics`: read it before setting values). For \
each round of work new_buffer, then edit it with the buffer argument (set_params in batches) and \
check it with render_preview (source = the buffer id); apply_buffer when it is ready, save_patch \
when the user is happy. To match a recording: load_reference, transcribe, compare.

Notes are MIDI numbers or names with C3 = middle C = MIDI 60 (an octave below C4 = 60; \
pass numbers if unsure). Guides: synth://guide/semantics, synth://guide/sound-design.";

/// A client that is connected.
pub struct Connection {
    bridge: McpBridge,
    desks: Desks,
    heard: Heard,
    max_render_seconds: f32,
    matching: Matching,
    router: Arc<ToolRouter<NoctumTools>>,
}

impl Connection {
    pub fn new(
        bridge: McpBridge,
        desks: Desks,
        max_render_seconds: f32,
        matching: Matching,
    ) -> Self {
        Self {
            bridge,
            heard: desks.new_client(),
            desks,
            max_render_seconds,
            matching,
            router: Arc::new(NoctumTools::router()),
        }
    }

    /// One for another client, which has heard of no other instrument yet.
    pub fn for_new_client(&self) -> Self {
        Self {
            bridge: self.bridge.clone(),
            desks: self.desks.clone(),
            heard: self.desks.new_client(),
            max_render_seconds: self.max_render_seconds,
            matching: self.matching.clone(),
            router: self.router.clone(),
        }
    }

    /// The tools for a call that is about `instrument`.
    fn tools(&self, instrument: InstrumentKind, heard: Heard) -> NoctumTools {
        NoctumTools {
            bridge: self.bridge.clone(),
            desks: self.desks.clone(),
            instrument,
            heard,
            max_render_seconds: self.max_render_seconds,
            matching: self.matching.clone(),
        }
    }
}

/// The tools, for one call. The whole call is about one instrument, also if another is
/// selected before it ends.
pub struct NoctumTools {
    bridge: McpBridge,
    desks: Desks,
    pub(super) instrument: InstrumentKind,
    /// What the client is told, for its next call.
    heard: Heard,
    pub(super) max_render_seconds: f32,
    pub(super) matching: Matching,
}

/// Routes an operation to a buffer when the client names one.
fn for_buffer(buffer: Option<String>, op: McpOp) -> McpOp {
    match buffer.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => McpOp::InBuffer {
            buffer: id.to_owned(),
            op: Box::new(op),
        },
        None => op,
    }
}

impl NoctumTools {
    fn router() -> ToolRouter<Self> {
        Self::tool_router() + Self::matching_router()
    }

    /// The files, references and attempts of the instrument.
    pub(super) fn desk(&self) -> &Desk {
        self.desks.of(self.instrument)
    }

    /// What the instrument says to `op`, as the answer of a tool.
    async fn run(&self, op: McpOp) -> Result<CallToolResult, ErrorData> {
        Ok(reply(self.ask(op).await))
    }

    /// The instrument's answer to an operation other than a snapshot.
    async fn ask(&self, op: McpOp) -> Result<Value, String> {
        let of = self.instrument;
        self.json(AppOp::Instrument { of, op }).await
    }

    pub(super) async fn json(&self, op: AppOp) -> Result<Value, String> {
        match self.call(op).await? {
            McpReply::Json(value) => Ok(value),
            McpReply::Snapshot(_) => Err("Unexpected snapshot reply".into()),
        }
    }

    /// Fetches a sound and the engine settings for an offline render.
    pub(super) async fn snapshot(&self, source: PatchSource) -> Result<Snapshot, String> {
        let (of, op) = (self.instrument, McpOp::Snapshot { source });
        match self.call(AppOp::Instrument { of, op }).await? {
            McpReply::Snapshot(snapshot) => Ok(*snapshot),
            McpReply::Json(_) => Err("Unexpected JSON reply".into()),
        }
    }

    async fn call(&self, op: AppOp) -> Result<Reply, String> {
        match self.bridge.call(op).await? {
            Answer::Instrument(reply) => Ok(reply),
            Answer::OtherSelected(kind) => {
                self.heard.set(kind);
                Err(other_selected(kind))
            }
            Answer::Selected => Err("Unexpected reply".into()),
        }
    }

    /// The answer of a tool that says which instrument is selected.
    fn about(&self, instrument: InstrumentKind, value: Value) -> CallToolResult {
        self.heard.set(instrument);
        with_instrument(instrument, value)
    }

    /// Name and save state of the live patch, for tools that tell more than that.
    async fn program(&self) -> Value {
        let groups = Some(Vec::new());
        match self
            .ask(McpOp::GetPatch {
                layer: None,
                groups,
            })
            .await
        {
            Ok(patch) => ["name", "modified", "layer_mode"]
                .into_iter()
                .filter_map(|key| Some((key.to_owned(), patch.get(key)?.clone())))
                .collect::<Map<_, _>>()
                .into(),
            Err(error) => json!({ "unavailable": error }),
        }
    }
}

/// An answer that begins with the selected instrument.
fn with_instrument(instrument: InstrumentKind, mut value: Value) -> CallToolResult {
    let name = |kind: InstrumentKind| kind.info().name;
    let others: Vec<_> = instrument.others().map(name).collect();
    // The names of an object are sorted, so that the text is put together here.
    let mut text = format!(
        r#"{{"instrument":{},"other_instruments":{}"#,
        json!(name(instrument)),
        json!(others)
    );
    let rest = value.to_string();
    if rest != "{}" {
        text.push(',');
    }
    text.push_str(rest.strip_prefix('{').expect("an object"));
    value["instrument"] = json!(name(instrument));
    value["other_instruments"] = json!(others);
    let mut result = CallToolResult::structured(value);
    result.content = vec![ContentBlock::text(text)];
    result
}

/// The instrument that a client means: a name, or enough of one.
fn parse_instrument(name: &str) -> Result<InstrumentKind, String> {
    let wanted = normalize(name);
    let all = InstrumentKind::ALL.into_iter();
    let mut found = all.filter(|kind| {
        let info = kind.info();
        !wanted.is_empty() && normalize(info.name).contains(&wanted)
            || normalize(info.folder) == wanted
    });
    match (found.next(), found.next()) {
        (Some(kind), None) => Ok(kind),
        _ => {
            let names = InstrumentKind::ALL.map(|kind| kind.info().name).join(", ");
            Err(format!("No instrument {name:?}; there are {names}"))
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SelectInstrumentArgs {
    /// Name of the instrument as get_status lists it, e.g. "Selkie".
    pub instrument: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DescribeArgs {
    /// Only these parameter groups (e.g. ["filter", "amp_envelope"]); omit for all.
    #[serde(default)]
    pub groups: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct GetPatchArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for every audible layer.
    #[serde(default)]
    pub layer: Option<String>,
    /// Only these parameter groups; omit for all parameters plus modulation.
    #[serde(default)]
    pub groups: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetParamsArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// Parameter key to value, e.g. {"filter_cutoff": 900, "osc1_waveform": "Saw", "glide_enabled": true}.
    #[schemars(with = "std::collections::BTreeMap<String, ParamValueSchema>")]
    pub params: Map<String, Value>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct LayerSetupArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "normal" (one layer), "stack" (both layers on every key) or "split".
    #[serde(default)]
    pub mode: Option<String>,
    /// Split point note (name or MIDI number); layer A plays below it, B from it up.
    #[serde(default)]
    #[schemars(with = "Option<NoteSchema>")]
    pub split_point: Option<Value>,
    /// Layer selected for editing in the app: "A" or "B".
    #[serde(default)]
    pub edit_layer: Option<String>,
    /// Filter model name as listed by describe_synth.
    #[serde(default)]
    pub filter_model: Option<String>,
    /// App output volume 0-1. Not saved with the patch and not applied by render_preview;
    /// the per-layer level is the program_volume parameter.
    #[serde(default)]
    pub master_volume: Option<f32>,
    /// Selkie only: how many layers play together, 1, 2 or 4.
    #[serde(default)]
    pub layers: Option<u8>,
    /// Selkie only: where each layer is played.
    #[serde(default)]
    pub zones: Vec<ZoneInput>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct LayerArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct InitArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B" to reset one layer; omit to reset the whole program to a single init layer.
    #[serde(default)]
    pub layer: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ListPatchesArgs {
    /// Case-insensitive text the path must contain, e.g. "bass" or "Prophet-08".
    #[serde(default)]
    pub filter: Option<String>,
    /// Folder to list, e.g. "Factory/Prophet-Rev2/Bank 1"; omit for the whole library.
    #[serde(default)]
    pub folder: Option<String>,
    /// Also list what is in the folders below (default true).
    #[serde(default)]
    pub recursive: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FolderArgs {
    /// Folder to make, e.g. "Bass/Acid"; missing parents are made too.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MoveArgs {
    /// Patch or folder to move: its path, or a patch's bare name if only one
    /// has it. End with '/' to mean the folder.
    pub from: String,
    /// Its new path, a bare name being at the top of the library; or a folder
    /// ending with '/' to move into it under the same name.
    pub to: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NameArgs {
    /// Patch path as list_patches shows it, or the bare name if only one patch has it.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NewPatchArgs {
    /// Name such as "Soft pad", or "Folder/Name"; none of \ : * ? " < > |.
    /// Missing folders are created.
    pub name: String,
    /// "init" (default) starts from the init patch; "current" keeps the sound being edited.
    #[serde(default)]
    pub from: Option<String>,
    /// "program" (default) keeps everything, sequences included; "tone" empties the
    /// sequencers and patterns and turns the arpeggiators off first (only with from "current").
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SavePatchArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// Name to save under; omit to save under the loaded patch's name.
    #[serde(default)]
    pub name: Option<String>,
    /// Replace an existing patch of that name (also needs the app's overwrite setting).
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NewBufferArgs {
    /// "current" (default), "init" or the name of a saved patch.
    #[serde(default)]
    pub from: Option<String>,
    /// "program" (default) or "tone" (empty sequencers and patterns, arpeggiators off).
    #[serde(default)]
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApplyBufferArgs {
    /// Buffer id such as "buf1".
    pub buffer: String,
    /// What this round did, shown in the history.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetModulationArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// Free slot 1-8, or a dedicated source: "mod_wheel", "pressure", "breath", "velocity", "footswitch".
    #[schemars(with = "SlotSchema")]
    pub slot: Value,
    /// Source name as listed by describe_synth (ignored for dedicated slots). "Noise" and
    /// "Audio Out" always produce zero.
    #[serde(default)]
    pub source: Option<String>,
    /// Destination name as listed by describe_synth.
    pub destination: String,
    /// Depth -1..1; negative inverts. Full scale is 63.5 semitones on oscillator pitch and
    /// 127 semitones on filter cutoff.
    pub amount: f32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClearModulationArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// Slot 1-8 or a dedicated source name.
    #[schemars(with = "SlotSchema")]
    pub slot: Value,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ArpeggiatorArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// Turns the arpeggiator on or off.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// "Up", "Down", "Up/Down", "Random" or "Assign".
    #[serde(default)]
    pub mode: Option<String>,
    /// Octave range 1-3.
    #[serde(default)]
    pub octaves: Option<u8>,
    /// Times each note repeats, 1-3.
    #[serde(default)]
    pub repeats: Option<u8>,
    /// Keeps arpeggiating after keys are released.
    #[serde(default)]
    pub hold: Option<bool>,
    /// Tempo in BPM (30-250), shared with the sequencer.
    #[serde(default)]
    pub bpm: Option<f32>,
    /// Note length per step, e.g. "1/16", "1/8", "1/16 Trip"; see describe_synth for labels.
    #[serde(default)]
    pub clock_divide: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetSequenceArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// 1-64 steps; the sequence loops after the last. Each step: {"notes": ["E2","G2"], "velocity": 100},
    /// {"tie": true} to hold the previous step, or {} for a rest. Notes gate for half a step.
    pub steps: Vec<PolyStepInput>,
    /// Tempo in BPM (30-250).
    #[serde(default)]
    pub bpm: Option<f32>,
    /// Step length label such as "1/16" or "1/8".
    #[serde(default)]
    pub clock_divide: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetGatedSequenceArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// "Normal", "No Reset", "No Gate", "No Gate No Reset" or "Key Step"; describe_synth
    /// semantics says which restart on a new key and which gate the envelopes.
    #[serde(default)]
    pub mode: Option<String>,
    /// Tracks to replace; tracks not listed keep their steps.
    pub tracks: Vec<GatedTrackInput>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClearSequenceArgs {
    /// Edit this buffer (from new_buffer) instead of the live sound.
    #[serde(default)]
    pub buffer: Option<String>,
    /// "A" or "B"; omit for the layer selected in the app.
    #[serde(default)]
    pub layer: Option<String>,
    /// "polyphonic" or "gated".
    pub sequencer: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TransportArgs {
    /// "start" or "stop".
    pub action: String,
    /// "A" or "B"; omit to drive every audible layer.
    #[serde(default)]
    pub layer: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayNoteArgs {
    /// Notes to play together: MIDI numbers (60 = middle C) or names (C3 = middle C).
    #[schemars(with = "Vec<NoteSchema>")]
    pub notes: Vec<Value>,
    /// Velocity 1-127 (default 100).
    #[serde(default)]
    pub velocity: Option<u8>,
    /// How long to hold the notes, in ms (default 800, at most 10000).
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderNoteArgs {
    /// MIDI number (60 = middle C) or note name (C3 = middle C).
    #[schemars(with = "NoteSchema")]
    pub note: Value,
    /// Velocity 1-127 (default 100).
    #[serde(default)]
    pub velocity: Option<u8>,
    /// Start time in seconds (default 0).
    #[serde(default)]
    pub start_s: Option<f32>,
    /// How long the key is held, in seconds (default 1).
    #[serde(default)]
    pub length_s: Option<f32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RenderPreviewArgs {
    /// Stored patch name or buffer id to render instead of the live sound.
    #[serde(default)]
    pub source: Option<String>,
    /// Keys to play. Default: C3 (MIDI 60) held for 1 s (none when use_sequencer is true).
    #[serde(default)]
    pub notes: Option<Vec<RenderNoteArgs>>,
    /// Starts the sequencers at time 0 (the gated sequencer also needs held notes). The
    /// envelope numbers are then unreliable; read the onsets instead.
    #[serde(default)]
    pub use_sequencer: bool,
    /// Total length in seconds; default covers the notes plus a 1.5 s tail. Capped by the app setting.
    #[serde(default)]
    pub duration_s: Option<f32>,
    /// Include a spectrogram image (default true).
    #[serde(default)]
    pub spectrogram: Option<bool>,
    /// Also write a WAV file to the app's captures folder.
    #[serde(default)]
    pub save_wav: bool,
    /// Where the mod wheel stands during the render, 0-1 (default 0).
    #[serde(default)]
    pub mod_wheel: Option<f32>,
    /// How hard the keys are pressed after they are down, 0-1 (default 0).
    #[serde(default)]
    pub aftertouch: Option<f32>,
}

#[tool_router]
impl NoctumTools {
    #[tool(
        description = "Renders the sound offline in a private engine (not through the speakers; master_volume is not applied) and measures it: peak/RMS level and limiter, envelope (attack, decay, sustain, release), spectrum (centroid, rolloff, flatness, band energy, strongest partials), pitch, note onsets with pitches, rhythm, stereo width, amplitude modulation, plus a log-frequency spectrogram image (time left to right, 30 Hz bottom to 20 kHz top). Use it after each design step. Arpeggios need held notes; sequences need use_sequencer, and the gated sequencer also needs held notes. Caveats: the envelope numbers describe the whole render as one event, so with use_sequencer, an arpeggio or several notes read the onsets and the spectrogram instead. pitch is a single estimate that chords, a sub oscillator, detune or short notes can fool; confirm with strongest_partials. If the limiter engaged, lower program_volume, not master_volume."
    )]
    async fn render_preview(
        &self,
        Parameters(args): Parameters<RenderPreviewArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let request = match render_request(&args, self.max_render_seconds) {
            Ok(request) => request,
            Err(error) => return Ok(error_result(error)),
        };
        let source = match args.source.as_deref().map(str::trim) {
            None | Some("") | Some("current") => PatchSource::Current,
            Some(name) => PatchSource::Named(name.to_owned()),
        };
        let snapshot = match self.snapshot(source).await {
            Ok(snapshot) => snapshot,
            Err(error) => return Ok(error_result(error)),
        };
        let name = snapshot.name().to_owned();
        let file_name = snapshot.file_name();
        let rendered = match snapshot.render(request.clone()).await {
            Ok(rendered) => rendered,
            Err(error) => return Ok(error_result(error)),
        };
        let want_image = args.spectrogram.unwrap_or(true);
        let save = args.save_wav;
        let captures = self.desk().captures();
        let analysis = tokio::task::spawn_blocking(move || {
            let mut report = analyse(&rendered);
            let image = want_image
                .then(|| spectrogram_png(&rendered.mono(), rendered.sample_rate as f32))
                .flatten();
            if save {
                report["wav_file"] = match save_wav(&rendered, &captures, &file_name) {
                    Ok(path) => json!(path.display().to_string()),
                    Err(error) => json!(format!("not saved: {error}")),
                };
            }
            report["patch"] = json!(name);
            (report, image)
        })
        .await;
        let (mut report, image) = match analysis {
            Ok(result) => result,
            Err(error) => return Ok(error_result(format!("Analysis failed: {error}"))),
        };
        report["played"] = json!(
            request
                .notes
                .iter()
                .map(|note| json!({
                    "note": note.note,
                    "name": note_name(note.note),
                    "start_s": note.start_s,
                    "length_s": note.length_s,
                }))
                .collect::<Vec<_>>()
        );
        report["sequencer_running"] = json!(request.run_sequencer);
        let mut result = json_result(&report);
        if let Some(png) = image {
            result
                .content
                .push(ContentBlock::image(base64(&png), "image/png"));
        }
        Ok(result)
    }

    #[tool(
        description = "Call once before designing. Returns start_here, the parameter catalogue (key, group, range and unit or choices, default, meaning), and semantics: versioned rules for note names, modulation depth scales in semitones, modulation sources with their support status, LFO polarity and sync, effect parameter tables, sequencer rules, init patch values and how to read renders. Also lists modulation sources and destinations, layer modes and filter models. With groups it returns only those parameter groups, without semantics."
    )]
    async fn describe_synth(
        &self,
        Parameters(args): Parameters<DescribeArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let described = self.instrument.guide().describe(args.groups.as_deref());
        Ok(match described {
            Ok(description) => self.about(self.instrument, description),
            Err(error) => error_result(error),
        })
    }

    #[tool(
        description = "Current program: name, modified flag, layer mode and split point, and per layer every parameter value and active modulation route."
    )]
    async fn get_patch(
        &self,
        Parameters(args): Parameters<GetPatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::GetPatch {
            layer: args.layer,
            groups: args.groups,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Sets parameters on one layer of the live patch, e.g. {\"params\": {\"filter_cutoff\": 900, \"amp_eg_attack\": 0.002, \"osc1_waveform\": \"Pulse\"}}. Keys, ranges, units and choice labels come from describe_synth. Numbers outside the range are clamped, and the reply lists the stored values and which were clamped. Toggles take true/false; choices take a label or an index. An unknown key or label is an error and nothing is changed. Depths are not percentages: read describe_synth semantics before setting lfoN_depth or the effect parameters."
    )]
    async fn set_params(
        &self,
        Parameters(args): Parameters<SetParamsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::SetParams {
            layer: args.layer,
            params: args.params,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Layer topology and app-wide settings. mode: normal (only the selected layer sounds), stack (both layers on every key) or split (A below the split point, B from it up). Also the split point, which layer the app edits, the filter model and master_volume. master_volume is the app's output volume: it is not saved with the patch and render_preview ignores it. The per-layer level saved with the patch is the program_volume parameter (set_params). Selkie has 1, 2 or 4 layers instead of a mode: set layers, and give each in zones its keys (low, high), MIDI channel, level, pan, transpose and, with patch, a saved sound. Its layers are named 1 to 4. Talos has no layers and takes master_volume only."
    )]
    async fn set_layer_setup(
        &self,
        Parameters(args): Parameters<LayerSetupArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::SetLayerSetup(LayerSetupInput {
            mode: args.mode,
            split_point: args.split_point,
            edit_layer: args.edit_layer,
            filter_model: args.filter_model,
            master_volume: args.master_volume,
            layers: args.layers,
            zones: args.zones,
        });
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Resets the program (or one layer) to the init patch; the patch name is kept. Init is one saw on oscillator 1 with oscillator 2 off (osc2_enabled false, osc_mix 0), no sub or noise, the filter fully open with no envelope amount, an organ-like amplifier envelope, no LFO depth and the effect off. Enable oscillator 2 and raise osc_mix yourself if the design needs it."
    )]
    async fn init_patch(
        &self,
        Parameters(args): Parameters<InitArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::InitPatch { layer: args.layer };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Stored patches, as paths of folders and a name, and the folders with their patch counts. Factory patches are under Factory/ (Prophet-Rev2 and Prophet-08); they can be loaded, and overwritten only if the app setting that lets factory patches be edited is on."
    )]
    async fn list_patches(
        &self,
        Parameters(args): Parameters<ListPatchesArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::ListPatches {
            filter: args.filter,
            folder: args.folder,
            recursive: args.recursive.unwrap_or(true),
        })
        .await
    }

    #[tool(
        description = "Loads a stored patch into the synth, replacing the current sound; unsaved edits are lost. Give the path as list_patches shows it, or the bare name if only one patch has it. Factory patches can be loaded."
    )]
    async fn load_patch(
        &self,
        Parameters(args): Parameters<NameArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::LoadPatch { name: args.name }).await
    }

    #[tool(
        description = "Writes a new named patch file to disk at once, from the init sound (default) or from the current sound, and makes it the loaded patch so later save_patch calls update it. from current copies the sequences and arpeggiator too; scope \"tone\" empties the sequencers and patterns and turns the arpeggiators off first (this changes the live sound as well). Factory/ is refused, and so is the name of an existing patch unless that patch was created over MCP in this session."
    )]
    async fn new_patch(
        &self,
        Parameters(args): Parameters<NewPatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let from_current = match args.from.as_deref().map(str::trim) {
            None | Some("") | Some("init") => false,
            Some("current") => true,
            Some(other) => {
                return Ok(error_result(format!(
                    "from must be \"init\" or \"current\", got {other:?}"
                )));
            }
        };
        let tone_only = match args.scope.as_deref().map(str::trim) {
            None | Some("") | Some("program") => false,
            Some("tone") => true,
            Some(other) => {
                return Ok(error_result(format!(
                    "scope must be \"program\" or \"tone\", got {other:?}"
                )));
            }
        };
        self.run(McpOp::NewPatch {
            name: args.name,
            from_current,
            tone_only,
        })
        .await
    }

    #[tool(
        description = "Saves the current sound. Without a name it saves under the loaded patch's name; a name may be \"Folder/Name\". Factory patches are read-only unless the app setting that lets them be edited is on. Replacing an existing patch needs overwrite: true and the app setting that allows the AI to overwrite patches; a patch created over MCP in this session can be updated without either."
    )]
    async fn save_patch(
        &self,
        Parameters(args): Parameters<SavePatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(for_buffer(
            args.buffer,
            McpOp::SavePatch {
                name: args.name,
                overwrite: args.overwrite,
            },
        ))
        .await
    }

    #[tool(
        description = "Makes a folder for patches. A name may hold spaces, but none of \\ : * ? \" < > |. Factory/ is refused."
    )]
    async fn create_folder(
        &self,
        Parameters(args): Parameters<FolderArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::CreateFolder { path: args.path }).await
    }

    #[tool(
        description = "Moves or renames a patch or a folder. Nothing is replaced: a taken path is refused. Factory content cannot be moved. Moving a patch you did not create, or a folder holding one, needs the app setting that allows the AI to overwrite patches; ask the user first."
    )]
    async fn move_patch(
        &self,
        Parameters(args): Parameters<MoveArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::MovePatch {
            from: args.from,
            to: args.to,
        })
        .await
    }

    #[tool(
        description = "Moves a patch an AI created to the trash, from which the user can restore it in the app. Patches the user made cannot be deleted from here."
    )]
    async fn delete_patch(
        &self,
        Parameters(args): Parameters<NameArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::DeletePatch { name: args.name }).await
    }

    #[tool(
        description = "Active modulation routes of a layer (slot, source, destination, amount)."
    )]
    async fn get_modulation(
        &self,
        Parameters(args): Parameters<LayerArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::GetModulation { layer: args.layer };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Sets a matrix route: slot 1-8, or a dedicated slot (mod_wheel, pressure, breath, velocity, footswitch) whose source is fixed. The signal is source x amount x the destination's full scale. Amount is -1..1 and a negative amount inverts. Full scales: oscillator pitch 63.5 semitones (0.02 is vibrato, 0.19 about an octave); filter cutoff 127 semitones (0.1 is 12.7 semitones); most others add to a 0..1 parameter. An LFO source is already scaled by its lfoN_depth, so that depth must be above 0. The sources Noise and Audio Out always produce zero. Direct routes are parameters, not matrix slots: lfoN_destination with lfoN_depth (unipolar; pitch 15.875 semitones at depth 1) and aux_eg_destination with aux_eg_amount (bipolar)."
    )]
    async fn set_modulation(
        &self,
        Parameters(args): Parameters<SetModulationArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::SetModulation {
            layer: args.layer,
            slot: args.slot,
            source: args.source,
            destination: args.destination,
            amount: args.amount,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(description = "Turns off one modulation slot.")]
    async fn clear_modulation(
        &self,
        Parameters(args): Parameters<ClearModulationArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::ClearModulation {
            layer: args.layer,
            slot: args.slot,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Configures the arpeggiator of a layer in one call (any field may be omitted). The arpeggiator plays held keys at the layer bpm and clock_divide; it is bypassed while the polyphonic sequencer runs. Arpeggio notes glide when glide_enabled is on. Audition with play_note (a held chord) or render_preview with held notes."
    )]
    async fn set_arpeggiator(
        &self,
        Parameters(args): Parameters<ArpeggiatorArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::SetArpeggiator {
            layer: args.layer,
            arpeggiator: ArpeggiatorInput {
                enabled: args.enabled,
                mode: args.mode,
                octaves: args.octaves,
                repeats: args.repeats,
                hold: args.hold,
                bpm: args.bpm,
                clock_divide: args.clock_divide,
            },
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Replaces the whole polyphonic step sequence of a layer and selects its pattern. 1-64 steps of up to 6 notes: a step is {\"notes\": [...]}, {\"tie\": true} to hold the previous step, or {} for a rest (there is no rest field). Each note gates for half a step unless the next step is a tie. Notes play as written; keys do not transpose them. Steps take the layer's clock_divide when they are written, so pass it here. Sequencer notes never glide, whatever glide_enabled says. With unison on, a step plays as one stacked voice. Start it with sequencer_transport."
    )]
    async fn set_sequence(
        &self,
        Parameters(args): Parameters<SetSequenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::SetSequence {
            layer: args.layer,
            steps: args.steps,
            bpm: args.bpm,
            clock_divide: args.clock_divide,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Writes gated (modulation) sequencer tracks of a layer and selects their pattern; tracks not listed keep their steps. Four tracks of up to 16 values 0-125 (125 = full scale, unipolar) or \"rest\"; 0 is a value, not a rest. Each track goes to a modulation destination, \"Off\", or \"Slew\" (tracks 2 and 4 only: track 2 smooths track 1, track 4 smooths track 3). On oscillator pitch destinations one unit is half a semitone (14 = 7 semitones, 24 = one octave). Track 1 also gates the envelopes, and a rest on it skips the gate. It advances only while a key is held, or one step per key press in Key Step mode, so render_preview needs held notes."
    )]
    async fn set_gated_sequence(
        &self,
        Parameters(args): Parameters<SetGatedSequenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::SetGatedSequence {
            layer: args.layer,
            mode: args.mode,
            tracks: args.tracks,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "The polyphonic and the gated sequence of a layer as notes and values, plus its tempo and which pattern is selected. A pattern that uses more than these have is reported under not_shown. Each polyphonic note is an object with its MIDI number, name (C3 = MIDI 60) and velocity; set_sequence takes just names or numbers. A rest reads {\"rest\": true}: write it back to set_sequence as {}."
    )]
    async fn get_sequence(
        &self,
        Parameters(args): Parameters<LayerArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::GetSequence { layer: args.layer };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(description = "Empties the polyphonic or the gated sequence of a layer.")]
    async fn clear_sequence(
        &self,
        Parameters(args): Parameters<ClearSequenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = McpOp::ClearSequence {
            layer: args.layer,
            sequencer: args.sequencer,
        };
        self.run(for_buffer(args.buffer, op)).await
    }

    #[tool(
        description = "Starts or stops sequencer playback in the app so the user can hear it. Without a layer it drives every audible layer."
    )]
    async fn sequencer_transport(
        &self,
        Parameters(args): Parameters<TransportArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let command = match args.action.trim().to_ascii_lowercase().as_str() {
            "start" | "play" => TransportCommand::Start,
            "stop" => TransportCommand::Stop,
            other => {
                return Ok(error_result(format!(
                    "action must be \"start\" or \"stop\", got {other:?}"
                )));
            }
        };
        self.run(McpOp::Transport {
            layer: args.layer,
            command,
        })
        .await
    }

    #[tool(
        description = "Plays notes on the live synth through the user's speakers and releases them after duration_ms. Use it to let the user hear a sound; use render_preview to measure it yourself."
    )]
    async fn play_note(
        &self,
        Parameters(args): Parameters<PlayNoteArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let notes: Result<Vec<u8>, String> = args.notes.iter().map(parse_note).collect();
        let notes = match notes {
            Ok(notes) if !notes.is_empty() && notes.len() <= 16 => notes,
            Ok(_) => return Ok(error_result("Give 1-16 notes")),
            Err(error) => return Ok(error_result(error)),
        };
        let velocity = f32::from(args.velocity.unwrap_or(100).clamp(1, 127)) / 127.0;
        let duration = args.duration_ms.unwrap_or(DEFAULT_NOTE_MS).min(MAX_NOTE_MS);
        let mut held = HeldNotes {
            tools: self,
            notes: Vec::with_capacity(notes.len()),
        };
        for &note in &notes {
            held.notes.push(note);
            if let Err(error) = self.ask(McpOp::NoteOn { note, velocity }).await {
                return Ok(error_result(error));
            }
        }
        tokio::time::sleep(Duration::from_millis(duration)).await;
        for &note in &notes {
            held.notes.retain(|&other| other != note);
            if let Err(error) = self.ask(McpOp::NoteOff { note }).await {
                return Ok(error_result(error));
            }
        }
        Ok(json_result(&json!({
            "played": notes.iter().map(|note| json!({"note": note, "name": note_name(*note)})).collect::<Vec<_>>(),
            "duration_ms": duration,
        })))
    }

    #[tool(
        description = "Opens a working copy of a sound that the live synth does not hear, and returns its id. from: \"current\" (default), \"init\" or a saved patch name. scope: \"program\" (default) keeps everything; \"tone\" starts with empty sequencers and the arpeggiators off. Edit it by passing the id as buffer to set_params, set_modulation, set_layer_setup, init_patch, the arpeggiator and sequence tools and get_patch; render_preview and compare take it as source. When it sounds right, apply_buffer replaces the live sound in one step, or save_patch with the buffer saves it as a preset without touching the live sound. Start a new buffer for each round; they are lost after 30 minutes unused or when the app closes."
    )]
    async fn new_buffer(
        &self,
        Parameters(args): Parameters<NewBufferArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let from = match args.from.as_deref().map(str::trim) {
            None | Some("") | Some("current") => BufferFrom::Current,
            Some("init") => BufferFrom::Init,
            Some(name) => BufferFrom::Named(name.to_owned()),
        };
        let tone_only = match args.scope.as_deref().map(str::trim) {
            None | Some("") | Some("program") => false,
            Some("tone") => true,
            Some(other) => {
                return Ok(error_result(format!(
                    "scope must be \"program\" or \"tone\", got {other:?}"
                )));
            }
        };
        self.run(McpOp::NewBuffer { from, tone_only }).await
    }

    #[tool(
        description = "Replaces the live sound with a buffer, the way load_patch would: unsaved edits of the live sound stay in the app's history, which the user can go back through. label says what this round did (for example \"darker bass, more drive\") and is shown in that history. The buffer stays open as the base for another round. Nothing is saved until save_patch."
    )]
    async fn apply_buffer(
        &self,
        Parameters(args): Parameters<ApplyBufferArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::ApplyBuffer {
            buffer: args.buffer.trim().to_owned(),
            label: args.label,
        })
        .await
    }

    #[tool(
        description = "Which build of the app answers: revision, interface version, the tools it has and the program being edited. Call it first after a reconnect or restart; a tool the client lists but this does not (for example load_reference) belongs to another build, so refresh the client's tool list."
    )]
    async fn get_status(&self) -> Result<CallToolResult, ErrorData> {
        let program = self.program().await;
        let mut tools: Vec<String> = Self::router()
            .list_all()
            .iter()
            .map(|tool| tool.name.to_string())
            .collect();
        tools.sort();
        let status = json!({
            "app": "noctum-synth",
            "version": env!("CARGO_PKG_VERSION"),
            "revision": BUILD_REVISION,
            "interface_version": INTERFACE_VERSION,
            "reference_matching": tools.iter().any(|tool| tool == "load_reference"),
            "tools": tools,
            "program": program,
        });
        Ok(self.about(self.instrument, status))
    }

    #[tool(
        description = "Selects another instrument, as the user does in the app's top bar, and answers once it plays, or with the error and what is selected then. Use it only when the user asks for that instrument: it ends the sound that plays. The one that is left keeps its patch, unsaved edits included, and its buffers, references and attempts, for when it is selected again. Every other tool then works on the new one: call describe_synth, for its parameters are others."
    )]
    async fn select_instrument(
        &self,
        Parameters(args): Parameters<SelectInstrumentArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let kind = match parse_instrument(&args.instrument) {
            Ok(kind) => kind,
            Err(error) => return Ok(error_result(error)),
        };
        let selecting = self.bridge.call_within(AppOp::Select(kind), SELECT_TIMEOUT);
        Ok(match selecting.await {
            Ok(_) => self.about(
                kind,
                json!({ "next": "Call describe_synth for its parameters." }),
            ),
            Err(error) => error_result(error),
        })
    }

    #[tool(description = "Silences every playing note on the live synth.")]
    async fn all_notes_off(&self) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::AllNotesOff).await
    }
}

#[tool_handler(router = self.router)]
impl ServerHandler for Connection {
    /// Refuses a call if the client does not know which instrument is selected.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let heard = self.desks.memory_of(&self.heard, &context);
        let selected = self.desks.selected();
        let instrument = if TELL_THE_INSTRUMENT.contains(&request.name.as_ref()) {
            selected
        } else {
            match heard.call_for(selected) {
                Ok(instrument) => instrument,
                Err(refusal) => return Ok(error_result(refusal).into()),
            }
        };
        let tools = self.tools(instrument, heard);
        let call = ToolCallContext::new(&tools, request, context);
        self.router.call(call).await
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new(
            "noctum-synth",
            format!("{}+{BUILD_REVISION}", env!("CARGO_PKG_VERSION")),
        ))
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(vec![
            Resource::new(SEMANTICS_URI, "semantics")
                .with_description("What parameters and tools mean: note names, modulation depth scales, LFOs, effects, sequencers, init patch, renders. Read before designing")
                .with_mime_type("text/markdown"),
            Resource::new(GUIDE_URI, "sound-design-guide")
                .with_description("Recipes for common sounds, arpeggios and sequences, and how to read render_preview")
                .with_mime_type("text/markdown"),
            Resource::new(PARAMETERS_URI, "parameters")
                .with_description("Every parameter key with range, unit or choices, default and meaning")
                .with_mime_type("application/json"),
            Resource::new(CURRENT_PATCH_URI, "current-patch")
                .with_description("The live program: layers, parameter values and modulation")
                .with_mime_type("application/json"),
        ]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        // Reading changes nothing, so it is about whichever instrument is selected.
        let instrument = self.desks.selected();
        let guide = instrument.guide();
        let (text, mime) = match request.uri.as_str() {
            SEMANTICS_URI => (guide.semantics().to_owned(), "text/markdown"),
            GUIDE_URI => (guide.sound_design().to_owned(), "text/markdown"),
            PARAMETERS_URI => (pretty(&guide.parameters()), "application/json"),
            CURRENT_PATCH_URI => {
                let patch = self
                    .tools(instrument, self.desks.new_client())
                    .ask(McpOp::GetPatch {
                        layer: None,
                        groups: None,
                    })
                    .await
                    .map_err(|error| ErrorData::internal_error(error, None))?;
                (pretty(&patch), "application/json")
            }
            other => {
                return Err(ErrorData::resource_not_found(
                    format!("Unknown resource {other}"),
                    None,
                ));
            }
        };
        let contents = match ResourceContents::text(text, request.uri) {
            ResourceContents::TextResourceContents {
                uri, text, meta, ..
            } => ResourceContents::TextResourceContents {
                uri,
                mime_type: Some(mime.into()),
                text,
                meta,
            },
            other => other,
        };
        Ok(ReadResourceResult::new(vec![contents]).into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        Ok(ListPromptsResult::with_all_items(
            PROMPTS
                .iter()
                .map(|prompt| {
                    Prompt::new(
                        prompt.name,
                        Some(prompt.description),
                        Some(
                            prompt
                                .arguments
                                .iter()
                                .map(|(name, about, required)| {
                                    PromptArgument::new(*name)
                                        .with_description(*about)
                                        .with_required(*required)
                                })
                                .collect(),
                        ),
                    )
                })
                .collect(),
        ))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        let prompt = PROMPTS
            .iter()
            .find(|prompt| prompt.name == request.name)
            .ok_or_else(|| {
                ErrorData::invalid_params(format!("Unknown prompt {}", request.name), None)
            })?;
        let arguments = request.arguments.unwrap_or_default();
        let mut text = prompt.template.to_owned();
        for (name, _, required) in prompt.arguments {
            let value = arguments.get(*name).and_then(Value::as_str).unwrap_or("");
            if *required && value.trim().is_empty() {
                return Err(ErrorData::invalid_params(
                    format!("Argument {name} is required"),
                    None,
                ));
            }
            text = text.replace(&format!("{{{name}}}"), value.trim());
        }
        let mut result = GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]);
        result.description = Some(prompt.description.to_owned());
        Ok(result.into())
    }
}

/// Notes that `play_note` started. Those left when it ends are released: it may
/// fail, and a server that stops ends it at any point.
struct HeldNotes<'a> {
    tools: &'a NoctumTools,
    notes: Vec<u8>,
}

impl Drop for HeldNotes<'_> {
    fn drop(&mut self) {
        let of = self.tools.instrument;
        for note in self.notes.drain(..) {
            let op = McpOp::NoteOff { note };
            self.tools.bridge.post(AppOp::Instrument { of, op });
        }
    }
}

/// A canned request that walks the client through a design task.
struct PromptTemplate {
    name: &'static str,
    description: &'static str,
    /// (name, description, required)
    arguments: &'static [(&'static str, &'static str, bool)],
    template: &'static str,
}

const PROMPTS: &[PromptTemplate] = &[
    PromptTemplate {
        name: "design_sound",
        description: "Design a sound from a description, checking it with renders",
        arguments: &[
            (
                "brief",
                "What the sound is for, e.g. 'a pluck for Berlin-school sequences'",
                true,
            ),
            ("patch_name", "Name to save it under (optional)", false),
        ],
        template: "Design a sound on the Noctum synth for this brief: {brief}\n\n\
            Read synth://guide/semantics and synth://guide/sound-design first. Start from init_patch (or new_patch if a name is given: {patch_name}). \
            Set parameters in batches, then call render_preview with notes that suit the role and compare the \
            measurements with the brief; iterate until they match. Finally play_note so I can hear it, and save it \
            if a patch name was given.",
    },
    PromptTemplate {
        name: "match_sound",
        description: "Reproduce a recorded sound on the synth, comparing renders with the recording",
        arguments: &[
            (
                "file",
                "WAV file of a sound playing alone (a note, a stem or a solo line)",
                true,
            ),
            (
                "start",
                "Where the part begins, seconds or 1:23 (optional)",
                false,
            ),
            ("end", "Where it ends (optional)", false),
        ],
        template: "Reproduce the sound in {file} on the Noctum synth (part from {start} to {end}, if given).\n\n\
            Read synth://guide/semantics and synth://guide/sound-design first. load_reference the part, then read its \
            notes with transcribe: correct any that are wrong by passing notes, and ask me if the line is not clear. \
            Work in a buffer: new_buffer (scope tone), set_params in batches, then compare with source set to the \
            buffer, and follow the differences it lists. The score only means something against the same reference, \
            and covers only the notes compared; read transcription.left_out. Use list_attempts with between to see \
            which way a change moved the sound, and describe_audio when a number needs a closer look. \
            When the score stops improving, apply_buffer so I can play it, and list_attempts with listen: true if I \
            want to hear the reference beside the attempt. save_patch only when I am happy.",
    },
    PromptTemplate {
        name: "design_sequence",
        description: "Write a polyphonic sequence for a patch",
        arguments: &[
            (
                "description",
                "Style, key and feel, e.g. 'catchy, E minor, 16 steps'",
                true,
            ),
            ("patch_name", "Patch to load first (optional)", false),
        ],
        template: "Write a sequence on the Noctum synth: {description}\n\n\
            If a patch name is given ({patch_name}), load_patch it first. Use set_sequence (pitches as you want to \
            hear them, ties for long notes, {} for rests; notes gate for half a step and never glide), set a fitting bpm and clock_divide, then render_preview \
            with use_sequencer: true and check that the onsets and pitches match what you wrote. Start the transport \
            with sequencer_transport so I can hear it, and save_patch when done.",
    },
    PromptTemplate {
        name: "design_arpeggio",
        description: "Create an arpeggio for the current patch",
        arguments: &[(
            "description",
            "Feel or style of the arpeggio (optional)",
            false,
        )],
        template: "Create an interesting arpeggio for the current Noctum patch. {description}\n\n\
            Use set_arpeggiator (mode, octaves, repeats, bpm, clock_divide) and add movement such as an LFO on the \
            brightness if it helps (describe_synth has the depths). Check it with render_preview holding a chord, then play_note a chord for a few seconds so I can \
            hear it.",
    },
];

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// Turns tool arguments into a bounded render request.
fn render_request(args: &RenderPreviewArgs, max_seconds: f32) -> Result<RenderRequest, String> {
    let default_notes = if args.use_sequencer {
        Vec::new()
    } else {
        vec![RenderNoteArgs {
            note: json!(60),
            velocity: None,
            start_s: None,
            length_s: None,
        }]
    };
    let inputs = args.notes.as_deref().unwrap_or(&default_notes);
    if inputs.len() > 256 {
        return Err("At most 256 notes per render".into());
    }
    let notes = inputs
        .iter()
        .map(|input| {
            Ok(RenderNote {
                note: parse_note(&input.note)?,
                velocity: f32::from(input.velocity.unwrap_or(100).clamp(1, 127)) / 127.0,
                start_s: input.start_s.unwrap_or(0.0).clamp(0.0, max_seconds),
                length_s: input.length_s.unwrap_or(1.0).clamp(0.0, max_seconds),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let last_release = notes
        .iter()
        .map(|note| note.start_s + note.length_s)
        .fold(0.0f32, f32::max);
    let default_duration = if args.use_sequencer {
        SEQUENCER_RENDER_S.max(last_release + RENDER_TAIL_S)
    } else {
        last_release + RENDER_TAIL_S
    };
    let duration_s = args
        .duration_s
        .unwrap_or(default_duration)
        .clamp(0.1, max_seconds);
    Ok(RenderRequest {
        notes,
        duration_s,
        run_sequencer: args.use_sequencer,
        controllers: Controllers {
            mod_wheel: args.mod_wheel.unwrap_or(0.0).clamp(0.0, 1.0),
            aftertouch: args.aftertouch.unwrap_or(0.0).clamp(0.0, 1.0),
        },
    })
}

fn reply(result: Result<Value, String>) -> CallToolResult {
    match result {
        Ok(value) => json_result(&value),
        Err(error) => error_result(error),
    }
}

pub(super) fn json_result(value: &Value) -> CallToolResult {
    if value.is_object() {
        // Clients that read structuredContent get the object; the others get the same as text.
        CallToolResult::structured(value.clone())
    } else {
        CallToolResult::success(vec![ContentBlock::text(value.to_string())])
    }
}

pub(super) fn error_result(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::mcp::server::{INSTRUCTIONS, RenderNoteArgs, RenderPreviewArgs, render_request};

    #[test]
    fn the_instructions_are_short_and_point_at_semantics() {
        for phrase in [
            "semantics",
            "synth://guide/semantics",
            "C3 = middle C = MIDI 60",
            "new_patch",
        ] {
            assert!(
                INSTRUCTIONS.contains(phrase),
                "instructions lack {phrase:?}"
            );
        }
        assert!(
            INSTRUCTIONS.len() < 900,
            "{} characters: clients may repeat them in every tool entry",
            INSTRUCTIONS.len()
        );
    }

    #[test]
    fn render_requests_default_and_cap_their_length() {
        let request = render_request(&RenderPreviewArgs::default(), 20.0).unwrap();
        assert_eq!(request.notes.len(), 1);
        assert_eq!(request.notes[0].note, 60);
        assert!((request.duration_s - 2.5).abs() < 1e-6);

        let long = RenderPreviewArgs {
            notes: Some(vec![RenderNoteArgs {
                note: json!("E0"),
                velocity: Some(127),
                start_s: Some(0.5),
                length_s: Some(100.0),
            }]),
            ..RenderPreviewArgs::default()
        };
        let request = render_request(&long, 20.0).unwrap();
        assert_eq!(request.notes[0].note, 28);
        assert_eq!(request.duration_s, 20.0);

        let sequenced = RenderPreviewArgs {
            use_sequencer: true,
            ..RenderPreviewArgs::default()
        };
        assert!(render_request(&sequenced, 20.0).unwrap().notes.is_empty());
    }
}
