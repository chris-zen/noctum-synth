//! The MCP tools of the Rev2, for AI-assisted sound design.
//!
//! The server runs on threads of its own ([`server`]). What reads or edits the live
//! patch, its library or a buffer is queued to the UI thread, where [`answer`]
//! checks what the client wrote, and [`dispatch`] applies it through the same code
//! paths the knobs use. Offline renders run on their own thread and never touch the
//! live audio engine.

pub mod answer;
pub mod buffers;
pub mod describe;
pub mod dispatch;
pub mod hints;
pub mod matching;
pub mod op;
pub mod params;
pub mod render;
pub mod schema;
pub mod semantics;
pub mod sequence;
pub mod server;

use std::path::{Path, PathBuf};

use eframe::egui;

use synth_desktop_core::{
    mcp::{McpSettings, manager, op::McpOp},
    settings::McpState,
};

use crate::mcp::{
    answer::Reply,
    matching::{Matching, SharedStore},
    render::RenderSnapshot,
    server::NoctumTools,
};

/// What the tools ask of the UI thread.
pub enum AppOp {
    Instrument(McpOp),
    /// Replaces the live patch with one that was compared.
    ApplyAttempt(Box<RenderSnapshot>),
}

/// The server's end of the queue to the UI thread.
pub type McpBridge = manager::McpBridge<AppOp, Reply>;

/// The server with its tools, and what they keep between calls.
pub struct McpServer {
    manager: manager::McpServerManager<AppOp, Reply>,
    /// Outlives the server, so that applying settings keeps loaded references.
    references: SharedStore,
    /// The instrument's files, where references are read and captures written.
    folder: PathBuf,
}

impl McpServer {
    pub fn new(folder: &Path) -> Self {
        Self {
            manager: Default::default(),
            references: Default::default(),
            folder: folder.to_owned(),
        }
    }

    /// Starts, restarts, or stops the server to match `settings`.
    pub fn apply(&mut self, settings: &McpSettings, ctx: &egui::Context) {
        let matching = Matching::new(
            self.references.clone(),
            Some(self.folder.join("references")),
            settings.allow_lan,
        );
        let captures = self.folder.join("captures");
        self.manager.apply(settings, ctx, |bridge| {
            NoctumTools::new(bridge, settings.render_limit_seconds(), matching, captures)
        });
    }

    pub fn state(&self, settings: &McpSettings) -> McpState {
        self.manager.state(settings)
    }

    /// Every queued tool request, in arrival order.
    pub fn take_requests(&self) -> Vec<manager::McpRequest<AppOp, Reply>> {
        self.manager.take_requests()
    }
}
