//! The app's MCP server, for AI-assisted sound design.
//!
//! The server runs on threads of its own ([`server`], [`matching`]). It knows the
//! tools: their names, arguments and descriptions. What only the UI thread can do
//! it queues as an [`AppOp`], and [`McpServer::answer`] has the instrument do it,
//! once a frame. The instrument checks parameter names and values, and answers with
//! JSON.
//!
//! What needs nothing of the live sound does not wait for the UI thread: an
//! instrument describes itself through [`Guide`], and a render gets a copy of the
//! sound, a [`Snapshot`], and an engine of its own.
//!
//! Working copies ("buffers") are the instrument's. References are the server's,
//! and so are attempts, each with the snapshot that was compared.

mod guide;
mod matching;
mod schema;
mod server;
mod snapshot;

use std::path::{Path, PathBuf};

use eframe::egui;

use synth_desktop_core::{
    host::HostState,
    mcp::{
        McpSettings,
        manager::{self, McpRequest, McpServerManager},
        op::{McpOp, McpReply},
    },
    settings::McpState,
};

pub use guide::Guide;
pub use snapshot::Snapshot;

use crate::{
    instrument::Instrument,
    mcp::{
        matching::{Matching, SharedStore},
        server::NoctumTools,
    },
};

/// What the tools ask of the UI thread.
pub enum AppOp {
    /// Of the instrument.
    Instrument(McpOp),
    /// Replaces the live patch with one that was compared.
    ApplyAttempt(Box<Snapshot>),
}

pub type Reply = McpReply<Snapshot>;

/// The server's end of the queue to the UI thread.
type McpBridge = manager::McpBridge<AppOp, Reply>;

/// The server with its tools, and what they keep between calls.
pub struct McpServer {
    manager: McpServerManager<AppOp, Reply>,
    /// Outlives the server, so that applying settings keeps loaded references.
    references: SharedStore,
    /// Where references are read and captures written.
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

    /// Starts, restarts, or stops the server to match `settings`. `guide` is that
    /// of the instrument.
    pub fn apply(&mut self, settings: &McpSettings, ctx: &egui::Context, guide: Guide) {
        let matching = Matching::new(
            self.references.clone(),
            Some(self.folder.join("references")),
            settings.allow_lan,
        );
        let captures = self.folder.join("captures");
        self.manager.apply(settings, ctx, |bridge| {
            let max_seconds = settings.render_limit_seconds();
            NoctumTools::new(bridge, guide, max_seconds, matching, captures)
        });
    }

    pub fn state(&self, settings: &McpSettings) -> McpState {
        self.manager.state(settings)
    }

    /// Answers every call that waits, in the order they came.
    pub fn answer(&self, instrument: &mut Instrument, host: &mut HostState) {
        for McpRequest { op, reply } in self.manager.take_requests() {
            // Whoever asked may be gone.
            let _ = reply.send(match op {
                AppOp::Instrument(op) => instrument.mcp(host, op),
                AppOp::ApplyAttempt(attempt) => instrument.apply_attempt(host, *attempt),
            });
        }
    }
}
