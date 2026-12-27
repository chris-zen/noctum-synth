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

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use serde_json::{Value, json};

    use crate::mcp_tests::{Client, free_port};

    use super::*;

    #[test]
    fn a_note_ends_with_the_server_that_played_it() {
        let ctx = egui::Context::default();
        let mut server = McpServer::new(Path::new(""));
        let settings = McpSettings {
            enabled: true,
            port: free_port(),
            ..McpSettings::default()
        };
        server.apply(&settings, &ctx, Guide::Rev2);
        let client = thread::spawn(move || {
            let notes = json!({ "notes": [60, 64], "duration_ms": 10_000 });
            Client::connect(settings.port).send("play_note", notes);
        });

        let mut played = Vec::new();
        while played.len() < 2 {
            played.extend(take_notes(&server));
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(played, ["on 60", "on 64"]);
        // Long enough for the answers to arrive, so that it holds the notes.
        thread::sleep(Duration::from_millis(100));
        assert!(take_notes(&server).is_empty());

        server.apply(&McpSettings::default(), &ctx, Guide::Rev2);
        assert_eq!(take_notes(&server), ["off 60", "off 64"]);
        client.join().unwrap();
    }

    /// Answers what waits, which are notes.
    fn take_notes(server: &McpServer) -> Vec<String> {
        let requests = server.manager.take_requests().into_iter();
        requests
            .map(|McpRequest { op, reply }| {
                let _ = reply.send(Ok(McpReply::Json(Value::Null)));
                match op {
                    AppOp::Instrument(McpOp::NoteOn { note, .. }) => format!("on {note}"),
                    AppOp::Instrument(McpOp::NoteOff { note }) => format!("off {note}"),
                    _ => panic!("not a note"),
                }
            })
            .collect()
    }
}
