//! Request queue from the MCP server thread to the UI thread.
//!
//! The UI thread owns the authoritative [`Program`], so every read or edit of the
//! live synth travels as an [`McpRequest`] and is answered through a oneshot
//! channel once `App::logic` has handled it.

use std::{sync::mpsc::Sender, time::Duration};

use eframe::egui;
use serde_json::Value;
use tokio::sync::oneshot;

use synth_core::{
    MeasuredBankId,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType},
};
use synth_prophet::rev2::{
    LayerId, LayerMode, ModDestination, ModRoute, ModSource, ParamId, Program, ReverbAlgorithm,
    SourceEngineKind,
};

use crate::{mcp::sequence::SequenceEdit, render_threads::RenderThreads};

/// How long a tool waits for the UI thread before reporting it unresponsive.
const UI_TIMEOUT: Duration = Duration::from_secs(5);

/// Sends [`McpOp`]s to the UI thread and waits for the reply.
#[derive(Clone)]
pub struct McpBridge {
    sender: Sender<McpRequest>,
    ctx: egui::Context,
}

impl McpBridge {
    pub fn new(sender: Sender<McpRequest>, ctx: egui::Context) -> Self {
        Self { sender, ctx }
    }

    /// Queues `op` for the UI thread and waits for its reply.
    pub async fn call(&self, op: McpOp) -> Result<McpReply, String> {
        let (reply, receiver) = oneshot::channel();
        self.sender
            .send(McpRequest { op, reply })
            .map_err(|_| "The synth app is shutting down".to_owned())?;
        self.ctx.request_repaint();
        match tokio::time::timeout(UI_TIMEOUT, receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("The synth app dropped the request".into()),
            Err(_) => Err("The synth app UI did not respond; is the window open?".into()),
        }
    }

    /// Like [`Self::call`] for operations that answer with JSON.
    pub async fn call_json(&self, op: McpOp) -> Result<Value, String> {
        match self.call(op).await? {
            McpReply::Json(value) => Ok(value),
            McpReply::Snapshot(_) => Err("Unexpected snapshot reply".into()),
        }
    }

    /// Fetches the live patch and engine settings for an offline render.
    pub async fn snapshot(&self, source: PatchSource) -> Result<RenderSnapshot, String> {
        match self.call(McpOp::Snapshot { source }).await? {
            McpReply::Snapshot(snapshot) => Ok(*snapshot),
            McpReply::Json(_) => Err("Unexpected JSON reply".into()),
        }
    }
}

/// One queued operation and the channel its answer goes back on.
pub struct McpRequest {
    pub op: McpOp,
    pub reply: oneshot::Sender<Result<McpReply, String>>,
}

/// Layer addressed by a tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayerChoice {
    /// The layer selected for editing in the app.
    #[default]
    Edit,
    A,
    B,
}

impl LayerChoice {
    pub fn resolve(self, edit_layer: LayerId) -> LayerId {
        match self {
            Self::Edit => edit_layer,
            Self::A => LayerId::A,
            Self::B => LayerId::B,
        }
    }
}

/// Where a render or load takes its patch from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchSource {
    Current,
    Named(String),
}

/// Operations that touch app state and therefore run on the UI thread.
#[derive(Debug, Clone)]
pub enum McpOp {
    GetPatch {
        layer: Option<LayerChoice>,
        groups: Option<Vec<&'static str>>,
    },
    SetParams {
        layer: LayerChoice,
        values: Vec<(ParamId, f32)>,
    },
    SetLayerSetup(LayerSetup),
    InitPatch {
        layer: Option<LayerChoice>,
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
    /// Replaces the live program with one compared earlier.
    ApplyPatch {
        patch: Box<Program>,
        edit_layer: LayerId,
        filter_type: FilterType,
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
    SetModulation {
        layer: LayerChoice,
        route: ModRoute,
        source: ModSource,
        destination: ModDestination,
        amount: f32,
    },
    GetSequence {
        layer: LayerChoice,
    },
    EditSequence {
        layer: LayerChoice,
        edit: SequenceEdit,
    },
    Transport {
        layer: Option<LayerChoice>,
        command: TransportCommand,
    },
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    AllNotesOff,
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

/// What a buffer starts from.
#[derive(Debug, Clone)]
pub enum BufferFrom {
    Current,
    Init,
    Named(String),
}

impl McpOp {
    /// The tool this operation answers, as clients name it.
    pub fn tool(&self) -> &'static str {
        match self {
            Self::GetPatch { .. } => "get_patch",
            Self::SetParams { .. } => "set_params",
            Self::SetLayerSetup(_) => "set_layer_setup",
            Self::InitPatch { .. } => "init_patch",
            Self::ListPatches { .. } => "list_patches",
            Self::LoadPatch { .. } => "load_patch",
            Self::ApplyPatch { .. } => "apply_attempt",
            Self::NewPatch { .. } => "new_patch",
            Self::SavePatch { .. } => "save_patch",
            Self::CreateFolder { .. } => "create_folder",
            Self::MovePatch { .. } => "move_patch",
            Self::DeletePatch { .. } => "delete_patch",
            Self::SetModulation { .. } => "set_modulation",
            Self::GetSequence { .. } => "get_sequence",
            Self::EditSequence { .. } => "set_sequence",
            Self::Transport { .. } => "sequencer_transport",
            Self::NoteOn { .. } | Self::NoteOff { .. } => "play_note",
            Self::AllNotesOff => "all_notes_off",
            Self::Snapshot { .. } => "render_preview",
            Self::NewBuffer { .. } => "new_buffer",
            Self::ApplyBuffer { .. } => "apply_buffer",
            Self::InBuffer { op, .. } => op.tool(),
        }
    }
}

impl McpOp {
    /// What the history should call the change, when the client says.
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::ApplyBuffer { label, .. } => label.as_deref().filter(|label| !label.is_empty()),
            _ => None,
        }
    }
}

/// Layer topology and engine-wide choices.
#[derive(Debug, Clone, Default)]
pub struct LayerSetup {
    pub mode: Option<LayerMode>,
    pub split_point: Option<u8>,
    pub edit_layer: Option<LayerId>,
    pub filter_type: Option<FilterType>,
    pub master_volume: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportCommand {
    Start,
    Stop,
}

/// Answer to an [`McpOp`].
pub enum McpReply {
    Json(Value),
    Snapshot(Box<RenderSnapshot>),
}

/// Everything an offline render needs to sound like the live app.
#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub patch: Program,
    pub name: String,
    pub edit_layer: LayerId,
    pub filter_type: FilterType,
    pub filter_oversampling: FilterOversampling,
    pub reverb_algorithm: ReverbAlgorithm,
    pub source_engine: SourceEngineKind,
    pub blep_method: BandlimitingMethod,
    pub measured_bank: MeasuredBankId,
    pub sample_rate: u32,
    pub render_threads: RenderThreads,
}
