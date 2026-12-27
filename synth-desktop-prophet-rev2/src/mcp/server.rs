//! MCP Streamable HTTP server and its tools.
//!
//! The server runs a small tokio runtime on its own thread. Tools that read or
//! change the live synth go through [`McpBridge`] to the UI thread; describing
//! the parameter catalogue and offline renders need no UI round trip.

use std::{io, path::PathBuf, time::Duration};

use rmcp::{
    ErrorData, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, GetPromptRequestParams, GetPromptResponse, GetPromptResult,
        Implementation, ListPromptsResult, ListResourcesResult, PaginatedRequestParams, Prompt,
        PromptArgument, PromptMessage, ReadResourceRequestParams, ReadResourceResponse,
        ReadResourceResult, Resource, ResourceContents, Role, ServerCapabilities, ServerConfig,
    },
    service::{RequestContext, RoleServer},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use synth_core::dsp::FilterType;
use synth_prophet::rev2::{LayerId, LayerMode, ModDestination, ModSource};

use synth_desktop_core::mcp::{
    McpSettings, RunningServer,
    analysis::{analyse, base64, spectrogram_png},
    notes::{note_name, parse_note},
};

use crate::mcp::{
    bridge::{
        BufferFrom, LayerChoice, LayerSetup, McpBridge, McpOp, PatchSource, TransportCommand,
    },
    matching::Matching,
    params::{
        catalogue, parse_groups, parse_mod_destination, parse_mod_source, parse_params, parse_route,
    },
    render::{RenderNote, RenderRequest, render_async, save_wav},
    schema::{NoteSchema, ParamValueSchema, SlotSchema},
    semantics::{SEMANTICS_GUIDE, SEMANTICS_URI, semantics},
    sequence::{
        GatedTrackInput, PolyStepInput, SequenceEdit, build_gated_tracks, build_poly,
        parse_gated_mode,
    },
};

/// Git revision this app was built from (with `-dirty` for uncommitted changes).
pub const BUILD_REVISION: &str = env!("NOCTUM_REVISION");
/// Changes when a tool is removed or an argument changes meaning.
pub const INTERFACE_VERSION: u32 = 1;
/// Longest note `play_note` holds.
const MAX_NOTE_MS: u64 = 10_000;
/// Default `play_note` length.
const DEFAULT_NOTE_MS: u64 = 800;
/// Silence added after the last note so releases and effects tails are heard.
const RENDER_TAIL_S: f32 = 1.5;
/// Render length when only the sequencer plays.
const SEQUENCER_RENDER_S: f32 = 6.0;

/// Cookbook served as the `synth://guide/sound-design` resource.
const SOUND_DESIGN_GUIDE: &str = include_str!("sound_design_guide.md");
const GUIDE_URI: &str = "synth://guide/sound-design";
const PARAMETERS_URI: &str = "synth://parameters";
const CURRENT_PATCH_URI: &str = "synth://patch/current";
/// First thing `describe_synth` says, so the rules are read before values are set.
const START_HERE: &str = "Read `semantics` before setting values: it gives the units and depth \
    scales (LFO and matrix depths are in semitones, not percentages), LFO polarity, what each \
    effect parameter does, the sequencer rules and the init patch. Call describe_synth without \
    groups to get it. The same rules as text are in synth://guide/semantics; recipes are in \
    synth://guide/sound-design.";

/// Server instructions sent to clients at initialization. Some clients repeat
/// them in every tool entry, so they stay short; the rules live in
/// `describe_synth` (`semantics`) and `synth://guide/semantics`.
const INSTRUCTIONS: &str = "\
Noctum is a Prophet Rev2-style two-layer virtual analog synth running live on the user's computer. \
These tools edit the patch the user hears, unless you pass a buffer. Only save_patch, \
new_patch and the folder tools write to disk.

Workflow: describe_synth once (parameters plus `semantics`: units, depth scales, effects, \
sequencers; read it before setting values). For each round of work new_buffer, then edit it with \
the buffer argument (set_params in batches) and check it with render_preview (source = the buffer \
id); apply_buffer when it is ready, save_patch when the user is happy. To match a recording: \
load_reference, transcribe, compare.

Notes are MIDI numbers or names with C3 = middle C = MIDI 60 (an octave below C4 = 60; \
pass numbers if unsure). Layer arguments are \"A\", \"B\", or omitted for the layer \
selected in the app. Guides: synth://guide/semantics, synth://guide/sound-design.";

/// Binds the port now (so errors reach Settings) and serves the tools on a
/// background thread.
pub fn start(
    settings: &McpSettings,
    bridge: McpBridge,
    matching: Matching,
    captures: PathBuf,
) -> io::Result<RunningServer> {
    synth_desktop_core::mcp::start(
        settings,
        NoctumTools::new(bridge, settings.render_limit_seconds(), matching, captures),
    )
}

/// The MCP tool surface.
#[derive(Clone)]
pub struct NoctumTools {
    pub(crate) bridge: McpBridge,
    pub(crate) max_render_seconds: f32,
    pub(crate) matching: Matching,
    /// Where WAV files of renders go.
    captures: PathBuf,
    tool_router: ToolRouter<Self>,
}

/// Routes an operation to a buffer when the client names one.
fn for_buffer(buffer: &Option<String>, op: McpOp) -> McpOp {
    match buffer.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => McpOp::InBuffer {
            buffer: id.to_owned(),
            op: Box::new(op),
        },
        None => op,
    }
}

impl NoctumTools {
    fn new(
        bridge: McpBridge,
        max_render_seconds: f32,
        matching: Matching,
        captures: PathBuf,
    ) -> Self {
        Self {
            bridge,
            max_render_seconds,
            matching,
            captures,
            tool_router: Self::tool_router() + Self::matching_router(),
        }
    }

    async fn run(&self, op: McpOp) -> Result<CallToolResult, ErrorData> {
        Ok(reply(self.bridge.call_json(op).await))
    }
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
        let snapshot = match self.bridge.snapshot(source).await {
            Ok(snapshot) => snapshot,
            Err(error) => return Ok(error_result(error)),
        };
        let name = snapshot.name.clone();
        let rendered = match render_async(snapshot, request.clone()).await {
            Ok(rendered) => rendered,
            Err(error) => return Ok(error_result(error)),
        };
        let want_image = args.spectrogram.unwrap_or(true);
        let save = args.save_wav;
        let captures = self.captures.clone();
        let analysis = tokio::task::spawn_blocking(move || {
            let mut report = analyse(&rendered);
            let image = want_image
                .then(|| spectrogram_png(&rendered.mono(), rendered.sample_rate as f32))
                .flatten();
            if save {
                report["wav_file"] = match save_wav(&rendered, &captures, &name) {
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
        let groups = match args.groups.as_deref().map(parse_groups).transpose() {
            Ok(groups) => groups,
            Err(error) => return Ok(error_result(error)),
        };
        let mut description = json!({
            "start_here": START_HERE,
            "parameters": catalogue(groups.as_deref()),
        });
        if groups.is_none() {
            description["semantics"] = semantics();
            description["modulation_sources"] = json!(
                ModSource::ALL
                    .iter()
                    .map(|source| source.name())
                    .collect::<Vec<_>>()
            );
            description["modulation_destinations"] = json!(
                ModDestination::ALL
                    .iter()
                    .map(|destination| destination.name())
                    .collect::<Vec<_>>()
            );
            description["dedicated_modulation_slots"] =
                json!(["mod_wheel", "pressure", "breath", "velocity", "footswitch"]);
            description["layer_modes"] = json!(["normal", "stack", "split"]);
            description["filter_models"] = json!(
                FilterType::ALL
                    .iter()
                    .filter(|model| model.is_implemented())
                    .map(|model| model.name())
                    .collect::<Vec<_>>()
            );
            description["notes"] = json!(
                "Note names use C3 = middle C = MIDI 60. Envelope times are seconds, cutoff is Hz, \
                 oscillator frequency is a note index (24 = no transposition with key tracking on). \
                 Modulation depths are in semitones: see semantics."
            );
        }
        Ok(json_result(&description))
    }

    #[tool(
        description = "Current program: name, modified flag, layer mode and split point, and per layer every parameter value and active modulation route."
    )]
    async fn get_patch(
        &self,
        Parameters(args): Parameters<GetPatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let layer = match args.layer.as_deref().map(parse_layer).transpose() {
            Ok(layer) => layer,
            Err(error) => return Ok(error_result(error)),
        };
        let groups = match args.groups.as_deref().map(parse_groups).transpose() {
            Ok(groups) => groups,
            Err(error) => return Ok(error_result(error)),
        };
        self.run(for_buffer(&args.buffer, McpOp::GetPatch { layer, groups }))
            .await
    }

    #[tool(
        description = "Sets parameters on one layer of the live patch, e.g. {\"params\": {\"filter_cutoff\": 900, \"amp_eg_attack\": 0.002, \"osc1_waveform\": \"Pulse\"}}. Keys, ranges, units and choice labels come from describe_synth. Numbers outside the range are clamped, and the reply lists the stored values and which were clamped. Toggles take true/false; choices take a label or an index. An unknown key or label is an error and nothing is changed. Depths are not percentages: read describe_synth semantics before setting lfoN_depth or the effect parameters."
    )]
    async fn set_params(
        &self,
        Parameters(args): Parameters<SetParamsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let layer = match layer_or_edit(args.layer.as_deref()) {
            Ok(layer) => layer,
            Err(error) => return Ok(error_result(error)),
        };
        let parsed = match parse_params(&args.params) {
            Ok(parsed) => parsed,
            Err(error) => return Ok(error_result(error)),
        };
        let clamped: Vec<&str> = parsed
            .iter()
            .filter(|value| value.clamped)
            .map(|value| value.id.spec().key)
            .collect();
        let values = parsed.iter().map(|value| (value.id, value.value)).collect();
        let mut result = match self
            .bridge
            .call_json(for_buffer(&args.buffer, McpOp::SetParams { layer, values }))
            .await
        {
            Ok(value) => value,
            Err(error) => return Ok(error_result(error)),
        };
        if !clamped.is_empty() {
            result["clamped"] = json!(clamped);
        }
        Ok(json_result(&result))
    }

    #[tool(
        description = "Layer topology and app-wide settings. mode: normal (only the selected layer sounds), stack (both layers on every key) or split (A below the split point, B from it up). Also the split point, which layer the app edits, the filter model and master_volume. master_volume is the app's output volume: it is not saved with the patch and render_preview ignores it. The per-layer level saved with the patch is the program_volume parameter (set_params)."
    )]
    async fn set_layer_setup(
        &self,
        Parameters(args): Parameters<LayerSetupArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match layer_setup(&args) {
            Ok(setup) => {
                self.run(for_buffer(&args.buffer, McpOp::SetLayerSetup(setup)))
                    .await
            }
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "Resets the program (or one layer) to the init patch; the patch name is kept. Init is one saw on oscillator 1 with oscillator 2 off (osc2_enabled false, osc_mix 0), no sub or noise, the filter fully open with no envelope amount, an organ-like amplifier envelope, no LFO depth and the effect off. Enable oscillator 2 and raise osc_mix yourself if the design needs it."
    )]
    async fn init_patch(
        &self,
        Parameters(args): Parameters<InitArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match args.layer.as_deref().map(parse_layer).transpose() {
            Ok(layer) => {
                self.run(for_buffer(&args.buffer, McpOp::InitPatch { layer }))
                    .await
            }
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "Stored patches, as paths of folders and a name, and the folders with their patch counts. Factory patches are under Factory/ (Prophet-Rev2 and Prophet-08); they can be loaded but never overwritten."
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
        description = "Saves the current sound. Without a name it saves under the loaded patch's name; a name may be \"Folder/Name\". Factory patches are read-only. Replacing an existing patch needs overwrite: true and the app setting that allows the AI to overwrite patches; a patch created over MCP in this session can be updated without either."
    )]
    async fn save_patch(
        &self,
        Parameters(args): Parameters<SavePatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(for_buffer(
            &args.buffer,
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
        let layer = match layer_or_edit(args.layer.as_deref()) {
            Ok(layer) => layer,
            Err(error) => return Ok(error_result(error)),
        };
        let patch = match self
            .bridge
            .call_json(for_buffer(
                &args.buffer,
                McpOp::GetPatch {
                    layer: Some(layer),
                    groups: None,
                },
            ))
            .await
        {
            Ok(patch) => patch,
            Err(error) => return Ok(error_result(error)),
        };
        let routes = patch["layers"]
            .as_object()
            .and_then(|layers| layers.values().next())
            .map(|layer| layer["modulation"].clone())
            .unwrap_or_else(|| json!([]));
        Ok(json_result(&json!({ "routes": routes })))
    }

    #[tool(
        description = "Sets a matrix route: slot 1-8, or a dedicated slot (mod_wheel, pressure, breath, velocity, footswitch) whose source is fixed. The signal is source x amount x the destination's full scale. Amount is -1..1 and a negative amount inverts. Full scales: oscillator pitch 63.5 semitones (0.02 is vibrato, 0.19 about an octave); filter cutoff 127 semitones (0.1 is 12.7 semitones); most others add to a 0..1 parameter. An LFO source is already scaled by its lfoN_depth, so that depth must be above 0. The sources Noise and Audio Out always produce zero. Direct routes are parameters, not matrix slots: lfoN_destination with lfoN_depth (unipolar; pitch 15.875 semitones at depth 1) and aux_eg_destination with aux_eg_amount (bipolar)."
    )]
    async fn set_modulation(
        &self,
        Parameters(args): Parameters<SetModulationArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = (|| {
            Ok::<_, String>(McpOp::SetModulation {
                layer: layer_or_edit(args.layer.as_deref())?,
                route: parse_route(&args.slot)?,
                source: match args.source.as_deref() {
                    Some(source) => parse_mod_source(source)?,
                    None => ModSource::Off,
                },
                destination: parse_mod_destination(&args.destination)?,
                amount: args.amount,
            })
        })();
        match op {
            Ok(op) => self.run(for_buffer(&args.buffer, op)).await,
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(description = "Turns off one modulation slot.")]
    async fn clear_modulation(
        &self,
        Parameters(args): Parameters<ClearModulationArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let op = (|| {
            Ok::<_, String>(McpOp::SetModulation {
                layer: layer_or_edit(args.layer.as_deref())?,
                route: parse_route(&args.slot)?,
                source: ModSource::Off,
                destination: ModDestination::Off,
                amount: 0.0,
            })
        })();
        match op {
            Ok(op) => self.run(for_buffer(&args.buffer, op)).await,
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "Configures the arpeggiator of a layer in one call (any field may be omitted). The arpeggiator plays held keys at the layer bpm and clock_divide; it is bypassed while the polyphonic sequencer runs. Arpeggio notes glide when glide_enabled is on. Audition with play_note (a held chord) or render_preview with held notes."
    )]
    async fn set_arpeggiator(
        &self,
        Parameters(args): Parameters<ArpeggiatorArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let layer = match layer_or_edit(args.layer.as_deref()) {
            Ok(layer) => layer,
            Err(error) => return Ok(error_result(error)),
        };
        let mut params = Map::new();
        if let Some(enabled) = args.enabled {
            params.insert("arp_enabled".into(), json!(enabled));
        }
        if let Some(mode) = args.mode {
            params.insert("arp_mode".into(), json!(mode));
        }
        if let Some(octaves) = args.octaves {
            params.insert("arp_range".into(), json!(f32::from(octaves) - 1.0));
        }
        if let Some(repeats) = args.repeats {
            params.insert("arp_repeats".into(), json!(f32::from(repeats) - 1.0));
        }
        if let Some(hold) = args.hold {
            params.insert("arp_hold".into(), json!(hold));
        }
        insert_tempo(&mut params, args.bpm, args.clock_divide);
        self.set_layer_params(layer, &args.buffer, &params).await
    }

    #[tool(
        description = "Replaces the whole polyphonic step sequence of a layer and selects its pattern. 1-64 steps of up to 6 notes: a step is {\"notes\": [...]}, {\"tie\": true} to hold the previous step, or {} for a rest (there is no rest field). Each note gates for half a step unless the next step is a tie. Notes play as written; keys do not transpose them. Steps take the layer's clock_divide when they are written, so pass it here. Sequencer notes never glide, whatever glide_enabled says. With unison on, a step plays as one stacked voice. Start it with sequencer_transport."
    )]
    async fn set_sequence(
        &self,
        Parameters(args): Parameters<SetSequenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let layer = match layer_or_edit(args.layer.as_deref()) {
            Ok(layer) => layer,
            Err(error) => return Ok(error_result(error)),
        };
        let poly = match build_poly(&args.steps) {
            Ok(poly) => poly,
            Err(error) => return Ok(error_result(error)),
        };
        let mut params = Map::new();
        insert_tempo(&mut params, args.bpm, args.clock_divide);
        if !params.is_empty() {
            let parsed = match parse_params(&params) {
                Ok(parsed) => parsed,
                Err(error) => return Ok(error_result(error)),
            };
            let values = parsed.iter().map(|value| (value.id, value.value)).collect();
            if let Err(error) = self
                .bridge
                .call_json(for_buffer(&args.buffer, McpOp::SetParams { layer, values }))
                .await
            {
                return Ok(error_result(error));
            }
        }
        self.run(for_buffer(
            &args.buffer,
            McpOp::EditSequence {
                layer,
                edit: SequenceEdit::Poly(Box::new(poly)),
            },
        ))
        .await
    }

    #[tool(
        description = "Writes gated (modulation) sequencer tracks of a layer and selects their pattern; tracks not listed keep their steps. Four tracks of up to 16 values 0-125 (125 = full scale, unipolar) or \"rest\"; 0 is a value, not a rest. Each track goes to a modulation destination, \"Off\", or \"Slew\" (tracks 2 and 4 only: track 2 smooths track 1, track 4 smooths track 3). On oscillator pitch destinations one unit is half a semitone (14 = 7 semitones, 24 = one octave). Track 1 also gates the envelopes, and a rest on it skips the gate. It advances only while a key is held, or one step per key press in Key Step mode, so render_preview needs held notes."
    )]
    async fn set_gated_sequence(
        &self,
        Parameters(args): Parameters<SetGatedSequenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let edit = (|| {
            Ok::<_, String>((
                layer_or_edit(args.layer.as_deref())?,
                SequenceEdit::Gated {
                    mode: args.mode.as_deref().map(parse_gated_mode).transpose()?,
                    tracks: build_gated_tracks(&args.tracks)?,
                },
            ))
        })();
        match edit {
            Ok((layer, edit)) => {
                self.run(for_buffer(
                    &args.buffer,
                    McpOp::EditSequence { layer, edit },
                ))
                .await
            }
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(
        description = "The polyphonic and the gated sequence of a layer as notes and values, plus its tempo and which pattern is selected. A pattern that uses more than these have is reported under not_shown. Each polyphonic note is an object with its MIDI number, name (C3 = MIDI 60) and velocity; set_sequence takes just names or numbers. A rest reads {\"rest\": true}: write it back to set_sequence as {}."
    )]
    async fn get_sequence(
        &self,
        Parameters(args): Parameters<LayerArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match layer_or_edit(args.layer.as_deref()) {
            Ok(layer) => {
                self.run(for_buffer(&args.buffer, McpOp::GetSequence { layer }))
                    .await
            }
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(description = "Empties the polyphonic or the gated sequence of a layer.")]
    async fn clear_sequence(
        &self,
        Parameters(args): Parameters<ClearSequenceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let layer = match layer_or_edit(args.layer.as_deref()) {
            Ok(layer) => layer,
            Err(error) => return Ok(error_result(error)),
        };
        let edit = match args.sequencer.trim().to_ascii_lowercase().as_str() {
            "polyphonic" | "poly" => SequenceEdit::ClearPoly,
            "gated" => SequenceEdit::ClearGated,
            other => {
                return Ok(error_result(format!(
                    "sequencer must be \"polyphonic\" or \"gated\", got {other:?}"
                )));
            }
        };
        self.run(for_buffer(
            &args.buffer,
            McpOp::EditSequence { layer, edit },
        ))
        .await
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
        match args.layer.as_deref().map(parse_layer).transpose() {
            Ok(layer) => self.run(McpOp::Transport { layer, command }).await,
            Err(error) => Ok(error_result(error)),
        }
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
        for &note in &notes {
            if let Err(error) = self
                .bridge
                .call_json(McpOp::NoteOn { note, velocity })
                .await
            {
                return Ok(error_result(error));
            }
        }
        tokio::time::sleep(Duration::from_millis(duration)).await;
        for &note in &notes {
            if let Err(error) = self.bridge.call_json(McpOp::NoteOff { note }).await {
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
        let program = match self
            .bridge
            .call_json(McpOp::GetPatch {
                layer: None,
                groups: Some(Vec::new()),
            })
            .await
        {
            Ok(patch) => json!({
                "name": patch["name"],
                "modified": patch["modified"],
                "layer_mode": patch["layer_mode"],
            }),
            Err(error) => json!({ "unavailable": error }),
        };
        let mut tools: Vec<String> = self
            .tool_router
            .list_all()
            .iter()
            .map(|tool| tool.name.to_string())
            .collect();
        tools.sort();
        Ok(json_result(&json!({
            "app": "noctum-synth",
            "version": env!("CARGO_PKG_VERSION"),
            "revision": BUILD_REVISION,
            "interface_version": INTERFACE_VERSION,
            "reference_matching": tools.iter().any(|tool| tool == "load_reference"),
            "tools": tools,
            "program": program,
        })))
    }

    #[tool(description = "Silences every playing note on the live synth.")]
    async fn all_notes_off(&self) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::AllNotesOff).await
    }
}

impl NoctumTools {
    async fn set_layer_params(
        &self,
        layer: LayerChoice,
        buffer: &Option<String>,
        params: &Map<String, Value>,
    ) -> Result<CallToolResult, ErrorData> {
        if params.is_empty() {
            return Ok(error_result("Nothing to change"));
        }
        match parse_params(params) {
            Ok(parsed) => {
                let values = parsed.iter().map(|value| (value.id, value.value)).collect();
                self.run(for_buffer(buffer, McpOp::SetParams { layer, values }))
                    .await
            }
            Err(error) => Ok(error_result(error)),
        }
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for NoctumTools {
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
        let (text, mime) = match request.uri.as_str() {
            SEMANTICS_URI => (SEMANTICS_GUIDE.to_owned(), "text/markdown"),
            GUIDE_URI => (SOUND_DESIGN_GUIDE.to_owned(), "text/markdown"),
            PARAMETERS_URI => (pretty(&catalogue(None)), "application/json"),
            CURRENT_PATCH_URI => {
                let patch = self
                    .bridge
                    .call_json(McpOp::GetPatch {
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
            Use set_arpeggiator (mode, octaves, repeats, bpm, clock_divide) and add movement such as a filter LFO if \
            it helps (LFO depth on the cutoff is in semitones: 0.1 is 12.7). Check it with render_preview holding a chord, then play_note a chord for a few seconds so I can \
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
    })
}

fn insert_tempo(params: &mut Map<String, Value>, bpm: Option<f32>, clock_divide: Option<String>) {
    if let Some(bpm) = bpm {
        params.insert("bpm".into(), json!(bpm));
    }
    if let Some(division) = clock_divide {
        params.insert("clock_divide".into(), json!(division));
    }
}

fn layer_setup(args: &LayerSetupArgs) -> Result<LayerSetup, String> {
    Ok(LayerSetup {
        mode: args
            .mode
            .as_deref()
            .map(|mode| match mode.trim().to_ascii_lowercase().as_str() {
                "normal" | "single" => Ok(LayerMode::Normal),
                "stack" => Ok(LayerMode::Stack),
                "split" => Ok(LayerMode::Split),
                other => Err(format!(
                    "mode must be \"normal\", \"stack\" or \"split\", got {other:?}"
                )),
            })
            .transpose()?,
        split_point: args.split_point.as_ref().map(parse_note).transpose()?,
        edit_layer: args
            .edit_layer
            .as_deref()
            .map(|layer| match parse_layer(layer)? {
                LayerChoice::B => Ok::<_, String>(LayerId::B),
                LayerChoice::A | LayerChoice::Edit => Ok(LayerId::A),
            })
            .transpose()?,
        filter_type: args
            .filter_model
            .as_deref()
            .map(|name| {
                FilterType::ALL
                    .into_iter()
                    .find(|model| model.name().eq_ignore_ascii_case(name.trim()))
                    .ok_or_else(|| format!("Unknown filter model {name:?}; see describe_synth"))
            })
            .transpose()?,
        master_volume: args.master_volume,
    })
}

fn layer_or_edit(layer: Option<&str>) -> Result<LayerChoice, String> {
    layer.map_or(Ok(LayerChoice::Edit), parse_layer)
}

fn parse_layer(text: &str) -> Result<LayerChoice, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "a" => Ok(LayerChoice::A),
        "b" => Ok(LayerChoice::B),
        "" | "edit" | "current" => Ok(LayerChoice::Edit),
        _ => Err(format!("layer must be \"A\" or \"B\", got {text:?}")),
    }
}

fn reply(result: Result<Value, String>) -> CallToolResult {
    match result {
        Ok(value) => json_result(&value),
        Err(error) => error_result(error),
    }
}

pub(crate) fn json_result(value: &Value) -> CallToolResult {
    if value.is_object() {
        // Clients that read structuredContent get the object; the others get the same as text.
        CallToolResult::structured(value.clone())
    } else {
        CallToolResult::success(vec![ContentBlock::text(value.to_string())])
    }
}

pub(crate) fn error_result(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        io::{Read, Write},
        net::TcpStream,
        path::PathBuf,
        sync::mpsc,
    };

    use eframe::egui;
    use serde_json::{Value, json};

    use synth_analysis::{audio::Audio, load::wav::write_wav};
    use synth_core::dsp::{FilterOversampling, FilterType};
    use synth_desktop_core::mcp::McpSettings;
    use synth_prophet::rev2::{LayerId, Patch, Program};

    use crate::{
        engine::create_synth_engine_bridge,
        mcp::{
            bridge::{LayerChoice, McpBridge, McpRequest, RenderSnapshot},
            dispatch::{McpContext, handle},
            matching::Matching,
            params::parse_params,
            render::{RenderNote, RenderRequest, render},
            semantics::SEMANTICS_VERSION,
            server::{
                BUILD_REVISION, INSTRUCTIONS, INTERFACE_VERSION, LayerSetupArgs, RenderNoteArgs,
                RenderPreviewArgs, SOUND_DESIGN_GUIDE, layer_setup, parse_layer, render_request,
                start,
            },
        },
        patch_store,
        render_threads::RenderThreads,
        ui::params::ParamsState,
    };

    #[test]
    fn http_clients_can_list_and_call_tools() {
        let (sender, requests) = mpsc::channel::<McpRequest>();
        let ui = std::thread::spawn(move || fake_ui_thread(requests));
        let settings = McpSettings {
            enabled: true,
            port: free_port(),
            ..McpSettings::default()
        };
        let server = start(
            &settings,
            McpBridge::new(sender, egui::Context::default()),
            Matching::new(Default::default(), None, false),
            PathBuf::new(),
        )
        .unwrap();
        let port = server.address().port();

        let (headers, body) = post(
            port,
            None,
            &json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "test", "version": "1"}
                }
            }),
        );
        assert_eq!(body["result"]["serverInfo"]["name"], "noctum-synth");
        assert!(
            body["result"]["instructions"]
                .as_str()
                .unwrap()
                .contains("C3 = middle C")
        );
        let session = header(&headers, "mcp-session-id").expect("session id");
        post_notification(
            port,
            &session,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );

        let (_, tools) = post(
            port,
            Some(&session),
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        let names: Vec<&str> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        for expected in [
            "describe_synth",
            "set_params",
            "save_patch",
            "create_folder",
            "move_patch",
            "delete_patch",
            "set_sequence",
            "render_preview",
        ] {
            assert!(
                names.contains(&expected),
                "{expected} missing from {names:?}"
            );
        }

        // No argument may be left without a type: clients guess one (a note list
        // was once declared as strings).
        for tool in tools["result"]["tools"].as_array().unwrap() {
            let schema = tool["inputSchema"].to_string();
            let untyped = schema.contains("\":true") || schema.contains("\"items\":{}");
            assert!(
                !untyped,
                "{} has an untyped argument: {schema}",
                tool["name"]
            );
        }
        let play = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "play_note")
            .unwrap();
        let notes = play["inputSchema"]["$defs"]["NoteSchema"].to_string();
        assert!(
            play["inputSchema"]["properties"]["notes"]["items"]["$ref"]
                .as_str()
                .unwrap()
                .ends_with("NoteSchema")
        );
        assert!(
            notes.contains("integer") && notes.contains("string"),
            "play_note notes: {notes}"
        );

        let (_, guide) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 5, "method": "resources/read",
                "params": {"uri": "synth://guide/sound-design"}
            }),
        );
        let guide_text = guide["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(guide_text.contains("Berlin-school pluck"));
        let (_, rules) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 7, "method": "resources/read",
                "params": {"uri": "synth://guide/semantics"}
            }),
        );
        let rules_text = rules["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(rules_text.contains("127 semitones"), "{rules_text}");
        let (_, described) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 8, "method": "tools/call",
                "params": {"name": "describe_synth", "arguments": {}}
            }),
        );
        let described: Value =
            serde_json::from_str(described["result"]["content"][0]["text"].as_str().unwrap())
                .unwrap();
        assert_eq!(described["semantics"]["version"], SEMANTICS_VERSION);
        for section in ["lfos", "effects", "sequencers", "init_patch", "modulation"] {
            assert!(
                described["semantics"][section].is_object(),
                "{section} missing"
            );
        }
        assert!(
            described["start_here"]
                .as_str()
                .unwrap()
                .contains("semantics")
        );
        for kept in [
            "parameters",
            "modulation_sources",
            "modulation_destinations",
            "dedicated_modulation_slots",
            "layer_modes",
            "filter_models",
            "notes",
        ] {
            assert!(!described[kept].is_null(), "{kept} missing");
        }
        let (_, status) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 9, "method": "tools/call",
                "params": {"name": "get_status", "arguments": {}}
            }),
        );
        let status = &status["result"]["structuredContent"];
        assert_eq!(status["revision"], BUILD_REVISION, "{status}");
        assert_eq!(status["interface_version"], INTERFACE_VERSION);
        assert_eq!(status["reference_matching"], json!(true));
        assert!(
            status["tools"]
                .as_array()
                .unwrap()
                .contains(&json!("get_status"))
        );
        assert!(status["program"]["name"].is_string(), "{status}");
        assert!(
            body["result"]["serverInfo"]["version"]
                .as_str()
                .unwrap()
                .ends_with(BUILD_REVISION)
        );
        let descriptions: Vec<(&str, &str)> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| {
                (
                    tool["name"].as_str().unwrap(),
                    tool["description"].as_str().unwrap(),
                )
            })
            .collect();
        for (tool, phrases) in [
            (
                "set_sequence",
                &[
                    "half a step",
                    "never glide",
                    "{} for a rest",
                    "stacked voice",
                ][..],
            ),
            (
                "set_gated_sequence",
                &[
                    "tracks 2 and 4 only",
                    "half a semitone",
                    "while a key is held",
                ][..],
            ),
            (
                "render_preview",
                &[
                    "whole render as one event",
                    "strongest_partials",
                    "program_volume",
                ][..],
            ),
            (
                "set_modulation",
                &[
                    "63.5 semitones",
                    "127 semitones",
                    "negative amount inverts",
                    "always produce zero",
                ][..],
            ),
            ("init_patch", &["oscillator 2 off"][..]),
            ("set_layer_setup", &["program_volume"][..]),
            ("get_sequence", &["{\"rest\": true}"][..]),
        ] {
            let description = descriptions
                .iter()
                .find(|(name, _)| *name == tool)
                .unwrap_or_else(|| panic!("{tool} missing"))
                .1;
            for phrase in phrases {
                assert!(
                    description.contains(phrase),
                    "{tool} description lacks {phrase:?}: {description}"
                );
            }
        }
        let (_, prompt) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 6, "method": "prompts/get",
                "params": {"name": "design_sound", "arguments": {"brief": "a deep bass"}}
            }),
        );
        let prompt_text = prompt["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(prompt_text.contains("a deep bass"), "{prompt_text}");

        let (_, set) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": {"name": "set_params", "arguments": {"params": {"filter_cutoff": 99999}}}
            }),
        );
        let text = set["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"clamped\""), "{text}");
        assert_ne!(set["result"]["isError"], json!(true));

        let (_, bad) = post(
            port,
            Some(&session),
            &json!({
                "jsonrpc": "2.0", "id": 4, "method": "tools/call",
                "params": {"name": "set_params", "arguments": {"params": {"filter_cutof": 1}}}
            }),
        );
        assert_eq!(bad["result"]["isError"], json!(true));

        drop(server);
        ui.join().unwrap();
    }

    #[test]
    fn a_rendered_patch_is_matched_over_http() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("example.wav");
        write_example(&path, &[("filter_cutoff", json!(1500))]);
        let (sender, requests) = mpsc::channel::<McpRequest>();
        let _ui = std::thread::spawn(move || fake_ui_thread(requests));
        let settings = McpSettings {
            enabled: true,
            port: free_port(),
            ..McpSettings::default()
        };
        let server = start(
            &settings,
            McpBridge::new(sender, egui::Context::default()),
            Matching::new(Default::default(), Some(folder.path().to_path_buf()), true),
            PathBuf::new(),
        )
        .unwrap();
        let client = Client::connect(server.address().port());

        let loaded = client.call("load_reference", json!({"path": "example.wav"}));
        assert_eq!(loaded["reference"], "ref1", "{loaded}");
        assert_eq!(loaded["notes"].as_array().unwrap().len(), 1, "{loaded}");
        assert_eq!(loaded["notes"][0]["note"], "C2", "{loaded}");
        let described = client.call("describe_audio", json!({"reference": "ref1"}));
        assert!(
            described["note"]["envelope"]["attack_s"].is_number(),
            "{described}"
        );

        client.call("set_params", json!({"params": {"filter_cutoff": 1500}}));
        let same = client.call("compare", json!({"label": "same"}));
        // Not yet 100: the note-off heard in the reference is a little off, which
        // reads as a different sustain.
        assert!(same["score"].as_f64().unwrap() >= 90.0, "{same}");

        client.call("set_params", json!({"params": {"filter_cutoff": 250}}));
        let dark = client.call("compare", json!({"label": "closed", "spectrogram": false}));
        assert!(dark["score"].as_f64().unwrap() < 80.0, "{dark}");
        let words: Vec<&str> = dark["differences"]
            .as_array()
            .unwrap()
            .iter()
            .map(|difference| difference["candidate_is"].as_str().unwrap())
            .collect();
        assert!(
            words
                .iter()
                .take(2)
                .any(|word| ["darker", "less_high", "less_mid"].contains(word)),
            "{dark}"
        );
        assert!(dark.to_string().contains("raise filter_cutoff"), "{dark}");
        assert_eq!(dark["best_before"]["attempt"], "try1");

        let between = client.call("list_attempts", json!({"between": ["try1", "try2"]}));
        assert_eq!(between["changed"][0]["param"], "filter_cutoff", "{between}");

        client.call("apply_attempt", json!({"attempt": "try1"}));
        let patch = client.call("get_patch", json!({"layer": "A", "groups": ["filter"]}));
        let cutoff = patch["layers"]["A"]["params"]["filter_cutoff"]
            .as_f64()
            .unwrap();
        assert!((cutoff - 1500.0).abs() < 1.0, "{patch}");
    }

    #[test]
    fn the_guide_states_the_rules_agents_got_wrong() {
        for phrase in [
            "0.08 is about 10 semitones",
            "Reverse Saw starts at 1 and falls",
            "the feedback is soft-clipped",
            "left and right are summed to mono",
            "Sequencer notes do not glide",
            "`hard_sync` restarts oscillator 1 every time oscillator 2",
            "C3 = middle C = MIDI 60",
            "`effect_clock_sync` only affects the three delays",
            "\"Noise\" and \"Audio Out\" always produce zero",
            "`master_volume` comes after the limiter",
        ] {
            assert!(
                SOUND_DESIGN_GUIDE.contains(phrase),
                "guide lacks {phrase:?}"
            );
        }
    }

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
    fn a_session_from_before_a_restart_is_refused_so_clients_start_again() {
        let (sender, _requests) = mpsc::channel::<McpRequest>();
        let settings = McpSettings {
            enabled: true,
            port: free_port(),
            ..McpSettings::default()
        };
        let launch = || {
            start(
                &settings,
                McpBridge::new(sender.clone(), egui::Context::default()),
                Matching::new(Default::default(), None, false),
                PathBuf::new(),
            )
            .unwrap()
        };
        let first = launch();
        let (headers, _) = post(
            settings.port,
            None,
            &json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "test", "version": "1"}
                }
            }),
        );
        let session = header(&headers, "mcp-session-id").expect("session id");
        drop(first);
        let _second = launch();
        let session_header = format!("Mcp-Session-Id: {session}");
        let (head, _) = raw_post(
            settings.port,
            &[&session_header],
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        // The MCP rules: an unknown session is 404, and the client then initialises again.
        assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    }

    #[test]
    fn a_configured_token_is_required() {
        let (sender, _requests) = mpsc::channel::<McpRequest>();
        let settings = McpSettings {
            enabled: true,
            port: free_port(),
            auth_token: "secret-token".into(),
            ..McpSettings::default()
        };
        let server = start(
            &settings,
            McpBridge::new(sender, egui::Context::default()),
            Matching::new(Default::default(), None, false),
            PathBuf::new(),
        )
        .unwrap();
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        let (status, _) = raw_post(server.address().port(), &[], &request);
        assert!(status.starts_with("HTTP/1.1 401"), "{status}");
    }

    /// Answers bridge requests with real dispatch against a private patch.
    /// A client that has completed the handshake.
    struct Client {
        port: u16,
        session: String,
        next_id: std::cell::Cell<u32>,
    }

    impl Client {
        fn connect(port: u16) -> Self {
            let (headers, _) = post(
                port,
                None,
                &json!({
                    "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": {"name": "test", "version": "1"}
                    }
                }),
            );
            let session = header(&headers, "mcp-session-id").expect("session id");
            post_notification(
                port,
                &session,
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            );
            Self {
                port,
                session,
                next_id: std::cell::Cell::new(2),
            }
        }

        /// Calls a tool that is expected to succeed and returns its JSON.
        fn call(&self, tool: &str, arguments: Value) -> Value {
            let id = self.next_id.replace(self.next_id.get() + 1);
            let (_, body) = post(
                self.port,
                Some(&self.session),
                &json!({
                    "jsonrpc": "2.0", "id": id, "method": "tools/call",
                    "params": {"name": tool, "arguments": arguments}
                }),
            );
            let result = &body["result"];
            assert_ne!(result["isError"], json!(true), "{tool}: {body}");
            let text = result["content"][0]["text"].as_str().expect("text content");
            serde_json::from_str(text).expect("JSON content")
        }
    }

    /// Renders a low C on the patch `fake_ui_thread` starts with, changed by
    /// `params`, and writes it to `path`.
    fn write_example(path: &std::path::Path, params: &[(&str, Value)]) {
        let mut patch = Patch::default();
        let params = params
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        for parsed in parse_params(&params).unwrap() {
            patch
                .layer_mut(LayerId::A)
                .set_param(parsed.id, parsed.value);
        }
        let params_state = ParamsState::default();
        let snapshot = RenderSnapshot {
            patch: patch.into(),
            name: "example".into(),
            edit_layer: LayerId::A,
            filter_type: FilterType::default(),
            filter_oversampling: FilterOversampling::Auto,
            reverb_algorithm: Default::default(),
            source_engine: params_state.source_engine,
            blep_method: params_state.blep_method,
            measured_bank: params_state.measured_bank,
            sample_rate: 48_000,
            render_threads: RenderThreads::AUTO,
        };
        let request = RenderRequest {
            notes: vec![RenderNote {
                note: 48,
                velocity: 100.0 / 127.0,
                start_s: 0.2,
                length_s: 1.0,
            }],
            duration_s: 2.0,
            run_sequencer: false,
        };
        let rendered = std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(move || render(&snapshot, &request).unwrap())
            .unwrap()
            .join()
            .unwrap();
        let audio = Audio::stereo_from(rendered.sample_rate, rendered.left, rendered.right);
        write_wav(path, &audio).unwrap();
    }

    fn fake_ui_thread(requests: mpsc::Receiver<McpRequest>) {
        let (_audio, bridge) = create_synth_engine_bridge(8);
        let dir = tempfile::tempdir().unwrap();
        let mut patch = Program::default();
        let mut edit_layer = LayerId::A;
        let mut patch_mgr = patch_store::open_at(dir.path());
        let mut params_state = ParamsState::default();
        let mut filter_type = FilterType::default();
        let mut master_volume = 1.0;
        let mut created = BTreeSet::new();
        let mut buffers = crate::mcp::buffers::Buffers::default();
        for McpRequest { op, reply } in requests {
            let mut ctx = McpContext {
                patch: &mut patch,
                edit_layer: &mut edit_layer,
                patch_mgr: &mut patch_mgr,
                engine: &bridge.control,
                params_state: &mut params_state,
                filter_type: &mut filter_type,
                master_volume: &mut master_volume,
                muted: false,
                filter_oversampling: FilterOversampling::Auto,
                reverb_algorithm: Default::default(),
                sample_rate: 48_000,
                render_threads: RenderThreads::AUTO,
                allow_overwrite: false,
                created_patches: &mut created,
                buffers: &mut buffers,
                changes: &mut Vec::new(),
                live: true,
            };
            let _ = reply.send(handle(&mut ctx, op));
        }
    }

    fn post(port: u16, session: Option<&str>, body: &Value) -> (String, Value) {
        let session_header = session.map(|id| format!("Mcp-Session-Id: {id}"));
        let headers: Vec<&str> = session_header.iter().map(String::as_str).collect();
        let (head, payload) = raw_post(port, &headers, body);
        assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{payload}");
        let json_text = payload
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .find(|data| data.starts_with('{'))
            .map_or(payload.trim().to_owned(), str::to_owned);
        (head, serde_json::from_str(&json_text).unwrap())
    }

    fn post_notification(port: u16, session: &str, body: &Value) {
        let header = format!("Mcp-Session-Id: {session}");
        let (head, _) = raw_post(port, &[&header], body);
        assert!(head.starts_with("HTTP/1.1 202"), "{head}");
    }

    /// Long enough for a heavy tool call (rendering and matching audio) in a debug
    /// build on a slow CI runner.
    const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

    fn is_timeout(error: &std::io::Error) -> bool {
        matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        )
    }

    /// Minimal HTTP/1.1 POST; returns the status line plus headers, and the body.
    fn raw_post(port: u16, extra_headers: &[&str], body: &Value) -> (String, String) {
        let body = body.to_string();
        let mut request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\n\
             Connection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        for header in extra_headers {
            request.push_str(header);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        request.push_str(&body);
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(READ_TIMEOUT)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = Vec::new();
        let mut chunk = [0u8; 4096];
        // SSE responses stay open after the reply; stop once a whole message arrived.
        loop {
            match stream.read(&mut chunk) {
                Ok(0) => break,
                Err(error) if is_timeout(&error) => panic!(
                    "no complete reply within {READ_TIMEOUT:?}; got so far: {}",
                    String::from_utf8_lossy(&response)
                ),
                Err(_) => break,
                Ok(read) => {
                    response.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&response).into_owned();
                    let Some((head, rest)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    if !head.starts_with("HTTP/1.1 200") {
                        break;
                    }
                    let body = decode_body(head, rest);
                    let complete = if head.to_ascii_lowercase().contains("text/event-stream") {
                        body.lines()
                            .any(|line| line.starts_with("data:") && line.contains("\"jsonrpc\""))
                            && body.contains("}\n\n")
                    } else {
                        serde_json::from_str::<Value>(body.trim()).is_ok()
                    };
                    if complete {
                        break;
                    }
                }
            }
        }
        let text = String::from_utf8_lossy(&response).into_owned();
        let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        (head.to_owned(), decode_body(head, rest))
    }

    /// Undoes chunked transfer encoding of a (possibly partial) body.
    fn decode_body(head: &str, rest: &str) -> String {
        if !head
            .to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
        {
            return rest.to_owned();
        }
        let mut body = String::new();
        let mut remaining = rest;
        while let Some((size_line, after)) = remaining.split_once("\r\n") {
            let Ok(size) = usize::from_str_radix(size_line.trim(), 16) else {
                break;
            };
            if size == 0 || after.len() < size {
                body.push_str(&after[..after.len().min(size)]);
                break;
            }
            body.push_str(&after[..size]);
            remaining = after[size..].strip_prefix("\r\n").unwrap_or(&after[size..]);
        }
        body
    }

    fn header(head: &str, name: &str) -> Option<String> {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    }

    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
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

    #[test]
    fn layers_parse_case_insensitively() {
        assert_eq!(parse_layer("a").unwrap(), LayerChoice::A);
        assert_eq!(parse_layer("B").unwrap(), LayerChoice::B);
        assert_eq!(parse_layer("edit").unwrap(), LayerChoice::Edit);
        assert!(parse_layer("C").is_err());
    }

    #[test]
    fn layer_setup_parses_notes_and_modes() {
        let setup = layer_setup(&LayerSetupArgs {
            mode: Some("Split".into()),
            split_point: Some(json!("C3")),
            ..LayerSetupArgs::default()
        })
        .unwrap();
        assert_eq!(setup.split_point, Some(60));
        assert!(
            layer_setup(&LayerSetupArgs {
                mode: Some("triple".into()),
                ..LayerSetupArgs::default()
            })
            .is_err()
        );
    }
}
