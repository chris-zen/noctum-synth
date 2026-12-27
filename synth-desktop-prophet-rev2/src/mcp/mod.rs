//! Embedded MCP server for AI-assisted sound design.
//!
//! The server runs on its own tokio thread and speaks MCP Streamable HTTP. Tool
//! calls that read or edit the live patch are queued to the UI thread
//! ([`bridge`]), where [`dispatch`] applies them through the same code paths the
//! knobs use. Offline renders run on their own thread and never touch the live
//! audio engine.

pub mod bridge;
pub mod buffers;
pub mod dispatch;
pub mod hints;
pub mod matching;
pub mod params;
pub mod render;
pub mod schema;
pub mod semantics;
pub mod sequence;
pub mod server;

use std::path::{Path, PathBuf};

use eframe::egui;

use synth_desktop_core::{
    mcp::{McpSettings, manager},
    settings::McpState,
};

use crate::mcp::{
    bridge::{McpOp, McpReply},
    matching::{Matching, SharedStore},
    server::NoctumTools,
};

/// The server with its tools, and what they keep between calls.
pub struct McpServer {
    manager: manager::McpServerManager<McpOp, McpReply>,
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
    pub fn take_requests(&self) -> Vec<manager::McpRequest<McpOp, McpReply>> {
        self.manager.take_requests()
    }
}
