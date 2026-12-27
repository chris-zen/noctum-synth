//! The MCP tools, served over the shared transport.

use std::{io, time::Duration};

use rmcp::{
    ErrorData, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use synth_chimera::{ParamId, Patch};
use synth_core::param::ParamKind;
use synth_desktop_core::{
    config::instrument_dir,
    mcp::{
        McpSettings, RunningServer,
        analysis::{analyse, base64, spectrogram_png},
        captures,
        notes::{note_name, parse_note},
    },
};

use crate::{
    config::INSTRUMENT,
    mcp::{
        McpBridge, SERVER_NAME,
        dispatch::{McpOp, McpReply, param_json, parse_key},
        render::{Controllers, RenderNote, render},
    },
};

/// Longest note `play_note` holds.
const MAX_NOTE_MS: u64 = 10_000;
const DEFAULT_NOTE_MS: u64 = 800;
/// Most notes one call plays or renders.
const MAX_NOTES: usize = 64;
/// Silence added after the last note so that its ring is heard.
const RENDER_TAIL_S: f32 = 1.5;
const DEFAULT_RENDER_NOTE: u8 = 48;
const DEFAULT_RENDER_NOTE_S: f32 = 1.0;
const DEFAULT_VELOCITY: u8 = 100;

const INSTRUCTIONS: &str = "\
Noctum Chimera is a mono synth running live on the user's computer: an exciter (saw, noise, \
mallet, FM, wavetable or additive) drives a resonator (string, modal, filter, comb, tube or none), \
with an LFO, an envelope, velocity, mod wheel and aftertouch to modulate them, and an \
arpeggiator, a delay and a reverb. These tools change \
the sound the user hears. Only save_patch writes to disk. The patches under Factory/ come with \
the synth and are read-only: load one to start from it.

Workflow: describe_synth once, then set_params, check with render_preview, play_note so the user \
hears it, and save_patch when they are happy.

Notes are MIDI numbers or names with C3 = middle C = MIDI 60.";

const GUIDE: &str = "\
Signal flow: exciter, then resonator, then delay, then reverb, then output. The synth is mono: the \
last key sounds. play_glide, play_legato and play_damper set how the keys play.
The arpeggiator, a synced LFO and a synced delay share one clock: the tempo is bpm, and \
clock_divide is the length of a step. With arp_enabled the held keys play one after another, a \
step each; arp_hold keeps them playing after release. With lfo_clock_sync on, a cycle of the LFO \
lasts lfo_sync_division, in those steps, in place of lfo_rate; turn lfo_retrigger off to let a \
cycle span several notes. \
delay_mix and reverb_mix are 0 when an effect is off. delay_sync makes the echo a note value at \
bpm, whatever clock_divide is; delay_time applies when it is Off. The reverb is stereo. \
play_note holds its notes for duration_ms, so an arpeggio is heard for that long. When the app \
follows MIDI clock, that tempo replaces bpm on the live synth; render_preview always uses bpm, \
and give it a duration_s to hear more of a long tail.
Modulation is 8 routes, mod1 to mod8, each a source (Off, LFO, Envelope, Velocity, Mod Wheel, \
Aftertouch), a destination (Colour, Shape, Contour, Structure, Brightness, Damping, Pitch, Level) \
and an amount from -1 to 1, which adds to the knob. For the pitch the amount is 24 semitones \
times its cube: 0.2 is a vibrato, 0.35 a semitone, 0.79 an octave. For the level it is a depth \
below resonator_level: above 0 the source opens the level from 1 minus the amount up to full (an \
envelope swell), below 0 it turns it down. lfo_rate, lfo_wave, lfo_retrigger, lfo_clock_sync and lfo_sync_division set the LFO, env_attack, \
env_decay, env_sustain and env_release the envelope; they do nothing without a route from them. \
Velocity already makes a key louder and brighter without a route. To hear a route from the wheel \
or the aftertouch, give render_preview mod_wheel or aftertouch.
Each module has an engine, three macros from 0 to 1 and a level. What a macro does depends on \
the engine; see each description.
exciter_contour near 0 is a pluck or a strike; near 1 it sustains while the key is held, like \
bow or breath.
exciter_engine Mallet is a blow on a Hertzian contact: Colour its hardness, Shape from rough to \
smooth, Contour from one blow over bounces to a roll while the key is held. FM is two sine \
operators: Colour the index, Shape the ratio (0 clangs, 1 is 1:1). Wavetable: Shape morphs from \
glass over two vowels, a narrow pulse, an organ, a near sine and a square to a saw. Additive: Shape \
from stretched, bell-like partials to harmonic ones at 1.
resonator_engine Dry passes the exciter through, which shows what the exciter alone does. Filter is two \
resonant lowpasses that ring: one at the note, one that Structure moves over the harmonics. Comb is \
two feedback delays: one at the note, and one that Structure takes from unison over a beating pair, \
a minor third and a fifth to the octave. Tube is a wind instrument's bore: with Noise and \
Contour near 1 a reed sounds it while the key is held, and more Damping leaves only breath; the \
other exciters ring it. Structure takes it from a widening bore, the fullest, over a straight one \
(odd partials, as a clarinet) to a narrowing, hollow one.
Each engine also has settings of its own, named after it (saw_, noise_, mallet_, fm_, wavetable_, \
additive_; string_, modal_, filter_, comb_, tube_). They do nothing while another engine is \
chosen, a patch keeps them all, and their defaults leave the macros as described above. Exciters: \
saw_scrape adds bow noise and saw_width a second edge, thin and hollow; noise_density goes from \
grains to a wash; mallet_weight makes the head light or heavy; fm_fine detunes the modulator for \
beats and fm_feedback makes it brighter, towards a buzz; wavetable_bank swaps the waves that Shape \
goes over (Sweep a moving formant, Sparse few high partials) and wavetable_detune adds a second \
copy; additive_partials is how many, additive_odd_even their balance. Resonators: string_strike and \
modal_strike move where it is hit, string_pickup and modal_pickup where it is heard; filter_mode \
is Low, Band or High and filter_drive its distortion; comb_polarity Negative is hollow, with odd \
partials only, and comb_tuning moves the second comb from Structure's interval by 12 semitones \
times its cube (0.63 is 3 semitones); tube_breath is the air in the tone and tube_reed the stiffness, for a \
tube that Noise blows.
render_preview renders offline at full volume (the app's volume knob does not apply) and does \
not sound through the speakers.";

/// Binds the port now (so errors reach the settings) and serves the tools on a
/// background thread.
pub fn start(settings: &McpSettings, bridge: McpBridge) -> io::Result<RunningServer> {
    synth_desktop_core::mcp::start(
        settings,
        ChimeraTools::new(bridge, settings.render_limit_seconds()),
    )
}

#[derive(Clone)]
pub struct ChimeraTools {
    bridge: McpBridge,
    max_render_seconds: f32,
    tool_router: ToolRouter<Self>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParamValue {
    Number(f64),
    Switch(bool),
    /// The name of an engine, or on or off.
    Name(String),
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Note {
    Number(u8),
    Name(String),
}

impl Note {
    fn midi(&self) -> Result<u8, String> {
        match self {
            Self::Number(number) => parse_note(&json!(number)),
            Self::Name(name) => parse_note(&json!(name)),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetParamsArgs {
    /// Parameter key to value, e.g. {"resonator_engine": "Modal", "resonator_damping": 0.3}.
    pub params: std::collections::BTreeMap<String, ParamValue>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ListPatchesArgs {
    /// Only patches whose path contains this.
    #[serde(default)]
    pub filter: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadPatchArgs {
    /// Path such as "Bass/Thud", or a name only one patch has.
    pub name: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SavePatchArgs {
    /// "Folder/Name" or "Name"; omit to save over the loaded patch.
    #[serde(default)]
    pub name: Option<String>,
    /// Needed to replace a patch that was not saved through these tools.
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlayNoteArgs {
    /// Notes started together; as the synth is mono, the last one sounds.
    pub notes: Vec<Note>,
    /// 1-127.
    #[serde(default)]
    pub velocity: Option<u8>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TimedNote {
    pub note: Note,
    /// 1-127.
    #[serde(default)]
    pub velocity: Option<u8>,
    #[serde(default)]
    pub start_s: f32,
    #[serde(default)]
    pub length_s: Option<f32>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct RenderPreviewArgs {
    /// A saved patch to render; omit for the live sound.
    #[serde(default)]
    pub patch: Option<String>,
    /// Notes to play; omit for one second of C2.
    #[serde(default)]
    pub notes: Vec<TimedNote>,
    /// Omit to end 1.5 s after the last note.
    #[serde(default)]
    pub duration_s: Option<f32>,
    /// Mod wheel throughout the render, 0 to 1 (default 0).
    #[serde(default)]
    pub mod_wheel: Option<f32>,
    /// Aftertouch throughout the render, 0 to 1 (default 0).
    #[serde(default)]
    pub aftertouch: Option<f32>,
    /// Attach a spectrogram image (default true).
    #[serde(default)]
    pub spectrogram: Option<bool>,
    /// Also keep the audio as a WAV file and report its path.
    #[serde(default)]
    pub save_wav: bool,
}

impl RenderPreviewArgs {
    fn controllers(&self) -> Controllers {
        Controllers {
            mod_wheel: self.mod_wheel.unwrap_or(0.0),
            aftertouch: self.aftertouch.unwrap_or(0.0),
        }
    }
}

#[tool_router]
impl ChimeraTools {
    fn new(bridge: McpBridge, max_render_seconds: f32) -> Self {
        Self {
            bridge,
            max_render_seconds,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Call once first: what the synth is and every parameter with its range, \
                       choices, default and meaning."
    )]
    async fn describe_synth(&self) -> Result<CallToolResult, ErrorData> {
        Ok(json_result(&describe()))
    }

    #[tool(description = "The live sound: its patch name and every parameter.")]
    async fn get_patch(&self) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::GetPatch).await
    }

    #[tool(
        description = "Sets parameters of the live sound, all or none of them. Engines are set \
                       by name and switches with true or false; values outside a range are \
                       clamped."
    )]
    async fn set_params(
        &self,
        Parameters(args): Parameters<SetParamsArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        match parse_params(&args) {
            Ok(values) => self.run(McpOp::SetParams(values)).await,
            Err(error) => Ok(error_result(error)),
        }
    }

    #[tool(description = "The saved patches.")]
    async fn list_patches(
        &self,
        Parameters(args): Parameters<ListPatchesArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::ListPatches {
            filter: args.filter,
        })
        .await
    }

    #[tool(description = "Makes a saved patch the live sound, replacing unsaved changes.")]
    async fn load_patch(
        &self,
        Parameters(args): Parameters<LoadPatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::LoadPatch { name: args.name }).await
    }

    #[tool(description = "Saves the live sound as a patch. Save only when the user wants it.")]
    async fn save_patch(
        &self,
        Parameters(args): Parameters<SavePatchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(McpOp::SavePatch {
            name: args.name,
            overwrite: args.overwrite,
        })
        .await
    }

    #[tool(description = "Plays notes on the live synth, through the user's speakers.")]
    async fn play_note(
        &self,
        Parameters(args): Parameters<PlayNoteArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let notes: Result<Vec<u8>, String> = args.notes.iter().map(Note::midi).collect();
        let notes = match notes {
            Ok(notes) if !notes.is_empty() && notes.len() <= MAX_NOTES => notes,
            Ok(_) => return Ok(error_result(format!("Give 1-{MAX_NOTES} notes"))),
            Err(error) => return Ok(error_result(error)),
        };
        let velocity = velocity(args.velocity);
        let duration = args.duration_ms.unwrap_or(DEFAULT_NOTE_MS).min(MAX_NOTE_MS);
        for &note in &notes {
            if let Err(error) = self.bridge.call(McpOp::NoteOn { note, velocity }).await {
                return Ok(error_result(error));
            }
        }
        // A task of its own, so that a cancelled call leaves no note hanging.
        let bridge = self.bridge.clone();
        let held = notes.clone();
        let release = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(duration)).await;
            for note in held {
                bridge.call(McpOp::NoteOff { note }).await?;
            }
            Ok::<(), String>(())
        });
        match release.await {
            Ok(Ok(())) => Ok(json_result(&json!({
                "played": notes.iter().map(|&note| note_name(note)).collect::<Vec<_>>(),
                "duration_ms": duration,
            }))),
            Ok(Err(error)) => Ok(error_result(error)),
            Err(error) => Ok(error_result(format!("The note was not released: {error}"))),
        }
    }

    #[tool(
        description = "Renders a sound offline and measures it: levels, envelope, spectrum, \
                       pitch and onsets, with a spectrogram image. The envelope numbers describe \
                       the whole render, so with several notes read the onsets and the image."
    )]
    async fn render_preview(
        &self,
        Parameters(args): Parameters<RenderPreviewArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        let (notes, duration_s) = match render_request(&args, self.max_render_seconds) {
            Ok(request) => request,
            Err(error) => return Ok(error_result(error)),
        };
        let controllers = args.controllers();
        let name = args.patch.filter(|name| !name.trim().is_empty());
        let (patch, name, sample_rate) = match self.bridge.call(McpOp::Snapshot { name }).await {
            Ok(McpReply::Snapshot {
                patch,
                name,
                sample_rate,
            }) => (patch, name, sample_rate),
            Ok(McpReply::Json(_)) => return Ok(error_result("Unexpected reply")),
            Err(error) => return Ok(error_result(error)),
        };
        let want_image = args.spectrogram.unwrap_or(true);
        let save = args.save_wav;
        let task = tokio::task::spawn_blocking(move || {
            let rendered = render(&patch, sample_rate, &notes, controllers, duration_s)?;
            let mut report = analyse(&rendered);
            let image = want_image
                .then(|| spectrogram_png(&rendered.mono(), sample_rate as f32))
                .flatten();
            if save {
                let saved = instrument_dir(INSTRUMENT)
                    .ok_or_else(|| "No configuration folder for captures".to_owned())
                    .and_then(|dir| {
                        captures::save_wav(&rendered, &dir.join("captures"), "preview")
                    });
                report["wav_file"] = match saved {
                    Ok(path) => json!(path.display().to_string()),
                    Err(error) => json!(format!("not saved: {error}")),
                };
            }
            report["patch"] = json!(name);
            report["played"] = json!(
                notes
                    .iter()
                    .map(|note| json!({
                        "name": note_name(note.note),
                        "start_s": note.start_s,
                        "length_s": note.length_s,
                    }))
                    .collect::<Vec<_>>()
            );
            Ok::<_, String>((report, image))
        });
        let (report, image) = match task.await {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => return Ok(error_result(error)),
            Err(error) => return Ok(error_result(format!("Render failed: {error}"))),
        };
        let mut result = json_result(&report);
        if let Some(png) = image {
            result
                .content
                .push(ContentBlock::image(base64(&png), "image/png"));
        }
        Ok(result)
    }

    async fn run(&self, op: McpOp) -> Result<CallToolResult, ErrorData> {
        Ok(match self.bridge.call(op).await {
            Ok(McpReply::Json(value)) => json_result(&value),
            Ok(McpReply::Snapshot { .. }) => error_result("Unexpected reply"),
            Err(error) => error_result(error),
        })
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for ChimeraTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(SERVER_NAME, env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

fn describe() -> Value {
    let default = Patch::default();
    let params: Vec<Value> = ParamId::ALL
        .into_iter()
        .map(|id| {
            let spec = id.spec();
            let mut param = json!({
                "key": spec.key,
                "group": spec.group,
                "label": spec.label,
                "default": param_json(id, default.param(id)),
                "description": spec.description,
            });
            match spec.kind {
                ParamKind::Choice { count, label } => {
                    param["choices"] = json!((0..count).map(label).collect::<Vec<_>>());
                }
                ParamKind::Toggle => param["choices"] = json!([false, true]),
                ParamKind::Continuous(_) => {
                    param["min"] = json!(spec.min);
                    param["max"] = json!(spec.max);
                }
            }
            param
        })
        .collect();
    json!({ "guide": GUIDE, "parameters": params })
}

fn parse_params(args: &SetParamsArgs) -> Result<Vec<(ParamId, f32)>, String> {
    args.params
        .iter()
        .map(|(key, value)| {
            let id = parse_key(key)?;
            let spec = id.spec();
            let is_switch = matches!(spec.kind, ParamKind::Toggle);
            let value = match value {
                ParamValue::Number(number) if number.is_finite() => spec.clamp(*number as f32),
                ParamValue::Number(number) => return Err(format!("{key} cannot be {number}")),
                ParamValue::Switch(on) if is_switch => f32::from(*on),
                ParamValue::Switch(on) => return Err(format!("{key} cannot be {on}")),
                ParamValue::Name(name) if is_switch => match name.to_lowercase().as_str() {
                    "on" | "true" => 1.0,
                    "off" | "false" => 0.0,
                    _ => return Err(format!("{key} is true or false, not {name:?}")),
                },
                ParamValue::Name(name) => spec
                    .choice_index(name)
                    .map(|index| index as f32)
                    .ok_or_else(|| format!("{key} cannot be {name:?}"))?,
            };
            Ok((id, value))
        })
        .collect()
}

fn velocity(midi: Option<u8>) -> f32 {
    f32::from(midi.unwrap_or(DEFAULT_VELOCITY).clamp(1, 127)) / 127.0
}

/// The notes and the length of a render.
fn render_request(
    args: &RenderPreviewArgs,
    max_seconds: f32,
) -> Result<(Vec<RenderNote>, f32), String> {
    if args.notes.len() > MAX_NOTES {
        return Err(format!("At most {MAX_NOTES} notes"));
    }
    let mut notes = args
        .notes
        .iter()
        .map(|timed| {
            let length_s = timed.length_s.unwrap_or(DEFAULT_RENDER_NOTE_S);
            if !(timed.start_s >= 0.0 && length_s > 0.0) {
                return Err("Notes need start_s >= 0 and length_s > 0".to_owned());
            }
            Ok(RenderNote {
                note: timed.note.midi()?,
                velocity: velocity(timed.velocity),
                start_s: timed.start_s,
                length_s,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if notes.is_empty() {
        notes.push(RenderNote {
            note: DEFAULT_RENDER_NOTE,
            velocity: velocity(None),
            start_s: 0.0,
            length_s: DEFAULT_RENDER_NOTE_S,
        });
    }
    let end = notes
        .iter()
        .map(|note| note.start_s + note.length_s)
        .fold(0.0_f32, f32::max);
    let duration = args.duration_s.unwrap_or(end + RENDER_TAIL_S);
    if !(duration > 0.0 && duration <= max_seconds) {
        return Err(format!(
            "A render is 0 to {max_seconds} s long, not {duration} s"
        ));
    }
    Ok((notes, duration))
}

fn json_result(value: &Value) -> CallToolResult {
    CallToolResult::structured(value.clone())
}

fn error_result(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_takes_booleans_and_their_names() {
        for (value, expected) in [
            ("true", 1.0),
            ("false", 0.0),
            (r#""On""#, 1.0),
            (r#""off""#, 0.0),
            ("1", 1.0),
        ] {
            let values = parse(&format!(r#"{{"play_legato": {value}}}"#)).unwrap();
            assert_eq!(values, [(ParamId::PlayLegato, expected)], "{value}");
        }
        assert!(parse(r#"{"play_legato": "Modal"}"#).is_err());
        assert!(parse(r#"{"resonator_damping": true}"#).is_err());
        assert!(parse(r#"{"resonator_engine": false}"#).is_err());
    }

    #[test]
    fn a_route_is_set_by_the_names_of_its_ends() {
        let values = parse(
            r#"{"mod2_source": "mod wheel", "mod2_destination": "Pitch", "mod2_amount": -3}"#,
        )
        .unwrap();
        assert_eq!(
            values,
            [
                (ParamId::Mod2Amount, -1.0),
                (ParamId::Mod2Destination, 6.0),
                (ParamId::Mod2Source, 4.0),
            ]
        );
    }

    #[test]
    fn a_render_takes_each_controller_from_its_own_argument() {
        let args: RenderPreviewArgs =
            serde_json::from_str(r#"{"mod_wheel": 0.25, "aftertouch": 0.75}"#).unwrap();
        let expected = Controllers {
            mod_wheel: 0.25,
            aftertouch: 0.75,
        };
        assert_eq!(args.controllers(), expected);
        assert_eq!(
            RenderPreviewArgs::default().controllers(),
            Controllers::default()
        );
    }

    #[test]
    fn a_switch_is_described_as_one() {
        let description = describe();
        let legato = description["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|param| param["key"] == "play_legato")
            .unwrap();
        assert_eq!(legato["default"], json!(false));
        assert_eq!(legato["choices"], json!([false, true]));
        assert_eq!(legato.get("min"), None);
    }

    fn parse(params: &str) -> Result<Vec<(ParamId, f32)>, String> {
        let args = format!(r#"{{"params": {params}}}"#);
        parse_params(&serde_json::from_str(&args).unwrap())
    }
}
