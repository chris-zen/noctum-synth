//! The operations of the MCP tools in the types of Hesper.
//!
//! [`crate::mcp::answer`] makes them of what a client wrote, and
//! [`crate::mcp::dispatch`] runs them.

use noctum_core::dsp::FilterType;
use noctum_desktop_core::mcp::op::{BufferFrom, PatchSource, TransportCommand};
use noctum_hesper::instrument::{
    LayerId, LayerMode, ModDestination, ModRoute, ModSource, ParamId, Program,
};

use crate::mcp::sequence::SequenceEdit;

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

/// What the live program, its library or a buffer can be asked for, with names
/// already checked.
#[derive(Debug, Clone)]
pub enum HesperOp {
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
        op: Box<HesperOp>,
    },
}

impl HesperOp {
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

    /// What the history should call the change, when the client says.
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::ApplyBuffer { label, .. } => label.as_deref().filter(|label| !label.is_empty()),
            _ => None,
        }
    }
}

/// Layer topology and engine-wide choices to change.
#[derive(Debug, Clone, Default)]
pub struct LayerSetup {
    pub mode: Option<LayerMode>,
    pub split_point: Option<u8>,
    pub edit_layer: Option<LayerId>,
    pub filter_type: Option<FilterType>,
    pub master_volume: Option<f32>,
}
