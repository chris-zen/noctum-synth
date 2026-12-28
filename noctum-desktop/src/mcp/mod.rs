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
//! Every tool works on the selected instrument, and the server goes on when another
//! one is selected. So nothing about an instrument is fixed at the start: a call looks
//! up the one it is for ([`desks`]) and keeps to it. An operation says for which it is,
//! and if that is not selected any more, it is not done. `select_instrument` waits
//! until the new one plays, for which the app keeps the way to its caller.
//!
//! Working copies ("buffers") are the instrument's. References are the server's,
//! and so are attempts, each with the snapshot that was compared. Each instrument
//! has its own.

mod desks;
mod guide;
mod matching;
mod schema;
mod server;
mod snapshot;

use eframe::egui;

use noctum_desktop_core::{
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
    instrument::{InstrumentKind, Instruments},
    mcp::{desks::Desks, matching::Matching, server::Connection},
};

/// What the tools ask of the UI thread.
pub enum AppOp {
    /// Of the instrument that the client works on, which was `of`.
    Instrument { of: InstrumentKind, op: McpOp },
    /// Replaces the live patch with one that was compared.
    ApplyAttempt(Box<Snapshot>),
    /// Selects another instrument.
    Select(InstrumentKind),
}

/// What an instrument answers.
pub type Reply = McpReply<Snapshot>;

/// What the UI thread answers.
pub enum Answer {
    Instrument(Reply),
    /// Nothing was done, for this one was selected in the meantime.
    OtherSelected(InstrumentKind),
    /// The instrument that was asked for is selected and plays.
    Selected,
}

/// An operation, and the way back to who waits for the answer. They may be gone.
pub type Request = McpRequest<AppOp, Answer>;

/// The server's end of the queue to the UI thread.
type McpBridge = manager::McpBridge<AppOp, Answer>;

/// The server with its tools, and what they keep between calls.
pub struct McpServer {
    manager: McpServerManager<AppOp, Answer>,
    /// Outlive the server, so that applying settings keeps loaded references.
    desks: Desks,
}

impl McpServer {
    pub fn new(instruments: &Instruments) -> Self {
        let folder = |kind| instruments.folder_of(kind).to_owned();
        Self::with(Desks::new(instruments.selected(), folder))
    }

    fn with(desks: Desks) -> Self {
        Self {
            manager: McpServerManager::default(),
            desks,
        }
    }

    /// Another instrument is selected. A server that runs goes on with that one.
    pub fn select(&self, kind: InstrumentKind) {
        self.desks.select(kind);
    }

    /// Starts, restarts, or stops the server to match `settings`.
    pub fn apply(&mut self, settings: &McpSettings, ctx: &egui::Context) {
        let matching = Matching::new(settings.allow_lan);
        let max_seconds = settings.render_limit_seconds();
        let desks = self.desks.clone();
        self.manager.apply(settings, ctx, |bridge| {
            let first = Connection::new(bridge, desks, max_seconds, matching);
            move || first.for_new_client()
        });
    }

    pub fn state(&self, settings: &McpSettings) -> McpState {
        self.manager.state(settings)
    }

    /// The call that came first of those that wait.
    pub fn next_request(&self) -> Option<Request> {
        self.manager.next_request()
    }
}

#[cfg(test)]
mod tests {
    use std::{iter, thread, time::Duration};

    use serde_json::{Value, json};

    use crate::{
        mcp::desks::nowhere,
        mcp_tests::{Client, free_port},
    };

    use super::*;

    #[test]
    fn a_note_ends_with_the_server_that_played_it() {
        let ctx = egui::Context::default();
        let mut server = McpServer::with(Desks::new(InstrumentKind::Hesper, nowhere));
        let settings = McpSettings {
            enabled: true,
            port: free_port(),
            ..McpSettings::default()
        };
        server.apply(&settings, &ctx);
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

        server.apply(&McpSettings::default(), &ctx);
        assert_eq!(take_notes(&server), ["off 60", "off 64"]);
        client.join().unwrap();
    }

    /// Answers what waits, which are notes.
    fn take_notes(server: &McpServer) -> Vec<String> {
        iter::from_fn(|| server.next_request())
            .map(|McpRequest { op, reply }| {
                let _ = reply.send(Ok(Answer::Instrument(McpReply::Json(Value::Null))));
                let AppOp::Instrument { op, .. } = op else {
                    panic!("not for the instrument");
                };
                match op {
                    McpOp::NoteOn { note, .. } => format!("on {note}"),
                    McpOp::NoteOff { note } => format!("off {note}"),
                    _ => panic!("not a note"),
                }
            })
            .collect()
    }
}
