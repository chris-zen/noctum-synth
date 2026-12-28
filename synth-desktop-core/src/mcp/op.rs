//! What the tools ask of an instrument.
//!
//! The server knows the tools, and the instrument its parameters. So an [`McpOp`]
//! carries the names and values as the client wrote them: parameter keys, layers,
//! slots, modes. The instrument checks them when it answers on the UI thread,
//! before it changes anything, and tells the client what it would have accepted.
//! What an instrument lacks it refuses in the same way.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::mcp::notes::parse_note_name;

/// An operation that touches the state of the instrument, and therefore runs on
/// the UI thread. A `layer` left out is the one selected in the app, except where
/// it says otherwise.
#[derive(Debug, Clone)]
pub enum McpOp {
    GetPatch {
        /// Every audible one if left out.
        layer: Option<String>,
        /// Parameter groups; none of them gives the names only, and leaving them
        /// out gives all with the modulation.
        groups: Option<Vec<String>>,
    },
    SetParams {
        layer: Option<String>,
        params: Map<String, Value>,
    },
    SetLayerSetup(LayerSetupInput),
    InitPatch {
        /// The whole program if left out.
        layer: Option<String>,
    },
    ListPatches {
        filter: Option<String>,
        folder: Option<String>,
        /// Whether the folders below are listed too.
        recursive: bool,
    },
    LoadPatch {
        name: String,
    },
    NewPatch {
        name: String,
        from_current: bool,
        /// Empties the patterns and turns the arpeggiators off first.
        tone_only: bool,
    },
    SavePatch {
        name: Option<String>,
        overwrite: bool,
    },
    CreateFolder {
        path: String,
    },
    /// Moves or renames a patch or a folder.
    MovePatch {
        from: String,
        to: String,
    },
    DeletePatch {
        name: String,
    },
    GetModulation {
        layer: Option<String>,
    },
    SetModulation {
        layer: Option<String>,
        slot: Value,
        source: Option<String>,
        destination: String,
        amount: f32,
    },
    ClearModulation {
        layer: Option<String>,
        slot: Value,
    },
    SetArpeggiator {
        layer: Option<String>,
        arpeggiator: ArpeggiatorInput,
    },
    GetSequence {
        layer: Option<String>,
    },
    SetSequence {
        layer: Option<String>,
        steps: Vec<PolyStepInput>,
        bpm: Option<f32>,
        clock_divide: Option<String>,
    },
    SetGatedSequence {
        layer: Option<String>,
        mode: Option<String>,
        /// The others keep their steps.
        tracks: Vec<GatedTrackInput>,
    },
    ClearSequence {
        layer: Option<String>,
        sequencer: String,
    },
    Transport {
        /// Every audible one if left out.
        layer: Option<String>,
        command: TransportCommand,
    },
    NoteOn {
        note: u8,
        /// 0..1.
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    AllNotesOff,
    /// Copies a sound for an offline render, answered with
    /// [`McpReply::Snapshot`].
    Snapshot {
        source: PatchSource,
    },
    /// Opens a working copy that the live synth does not hear.
    NewBuffer {
        from: BufferFrom,
        /// Empties the patterns and turns the arpeggiators off first.
        tone_only: bool,
    },
    /// Replaces the live program with a buffer.
    ApplyBuffer {
        buffer: String,
        /// What the round did, for the history.
        label: Option<String>,
    },
    /// Runs an editing operation on a buffer instead of the live program.
    InBuffer {
        buffer: String,
        op: Box<McpOp>,
    },
}

impl McpOp {
    /// The tool that asks for it, as clients name it.
    pub fn tool(&self) -> &'static str {
        match self {
            Self::GetPatch { .. } => "get_patch",
            Self::SetParams { .. } => "set_params",
            Self::SetLayerSetup(_) => "set_layer_setup",
            Self::InitPatch { .. } => "init_patch",
            Self::ListPatches { .. } => "list_patches",
            Self::LoadPatch { .. } => "load_patch",
            Self::NewPatch { .. } => "new_patch",
            Self::SavePatch { .. } => "save_patch",
            Self::CreateFolder { .. } => "create_folder",
            Self::MovePatch { .. } => "move_patch",
            Self::DeletePatch { .. } => "delete_patch",
            Self::GetModulation { .. } => "get_modulation",
            Self::SetModulation { .. } => "set_modulation",
            Self::ClearModulation { .. } => "clear_modulation",
            Self::SetArpeggiator { .. } => "set_arpeggiator",
            Self::GetSequence { .. } => "get_sequence",
            Self::SetSequence { .. } => "set_sequence",
            Self::SetGatedSequence { .. } => "set_gated_sequence",
            Self::ClearSequence { .. } => "clear_sequence",
            Self::Transport { .. } => "sequencer_transport",
            Self::NoteOn { .. } | Self::NoteOff { .. } => "play_note",
            Self::AllNotesOff => "all_notes_off",
            Self::Snapshot { .. } => "render_preview",
            Self::NewBuffer { .. } => "new_buffer",
            Self::ApplyBuffer { .. } => "apply_buffer",
            Self::InBuffer { op, .. } => op.tool(),
        }
    }

    /// The layer that it names.
    pub fn layer(&self) -> Option<&str> {
        let layer = match self {
            Self::GetPatch { layer, .. }
            | Self::SetParams { layer, .. }
            | Self::InitPatch { layer }
            | Self::GetModulation { layer }
            | Self::SetModulation { layer, .. }
            | Self::ClearModulation { layer, .. }
            | Self::SetArpeggiator { layer, .. }
            | Self::GetSequence { layer }
            | Self::SetSequence { layer, .. }
            | Self::SetGatedSequence { layer, .. }
            | Self::ClearSequence { layer, .. }
            | Self::Transport { layer, .. } => layer.as_deref(),
            Self::InBuffer { op, .. } => op.layer(),
            _ => None,
        };
        layer.map(str::trim).filter(|layer| !layer.is_empty())
    }

    /// What the client calls the change, for the history.
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::ApplyBuffer { label, .. } => label.as_deref().filter(|label| !label.is_empty()),
            _ => None,
        }
    }
}

/// Answer to an [`McpOp`], with the snapshots of whoever answers.
#[derive(Debug)]
pub enum McpReply<Snapshot> {
    Json(Value),
    Snapshot(Box<Snapshot>),
}

impl<S> McpReply<S> {
    /// The same answer with a snapshot of another type.
    pub fn map<T>(self, snapshot: impl FnOnce(S) -> T) -> McpReply<T> {
        match self {
            Self::Json(value) => McpReply::Json(value),
            Self::Snapshot(taken) => McpReply::Snapshot(Box::new(snapshot(*taken))),
        }
    }
}

/// Where a render takes its patch from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchSource {
    Current,
    /// A stored patch or a buffer.
    Named(String),
}

/// What a buffer starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BufferFrom {
    Current,
    Init,
    Named(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportCommand {
    Start,
    Stop,
}

/// Layer topology and engine-wide choices to change.
#[derive(Debug, Clone, Default)]
pub struct LayerSetupInput {
    pub mode: Option<String>,
    /// A MIDI number or a name.
    pub split_point: Option<Value>,
    pub edit_layer: Option<String>,
    pub filter_model: Option<String>,
    pub master_volume: Option<f32>,
    /// How many layers to have, where that is a choice.
    pub layers: Option<u8>,
    pub zones: Vec<ZoneInput>,
}

/// Where one layer is played; what is left out stays as it is.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ZoneInput {
    /// The layer, as `layer` names it in the other tools.
    pub layer: String,
    /// Lowest and highest key that plays it, as names or MIDI numbers.
    #[serde(default)]
    pub low: Option<NoteInput>,
    #[serde(default)]
    pub high: Option<NoteInput>,
    /// MIDI channel 1-16 that plays it, or 0 for every channel.
    #[serde(default)]
    pub channel: Option<u8>,
    /// Level in the mix, 0-1.
    #[serde(default)]
    pub level: Option<f32>,
    /// -1 (left) to 1 (right).
    #[serde(default)]
    pub pan: Option<f32>,
    /// Semitones added to the keys, -48 to 48.
    #[serde(default)]
    pub transpose: Option<i8>,
    /// A saved patch whose sound and patterns the layer takes.
    #[serde(default)]
    pub patch: Option<String>,
}

/// What of an arpeggiator to change.
#[derive(Debug, Clone, Default)]
pub struct ArpeggiatorInput {
    pub enabled: Option<bool>,
    pub mode: Option<String>,
    pub octaves: Option<u8>,
    pub repeats: Option<u8>,
    pub hold: Option<bool>,
    pub bpm: Option<f32>,
    pub clock_divide: Option<String>,
}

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
