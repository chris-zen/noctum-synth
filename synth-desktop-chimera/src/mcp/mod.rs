//! Embedded MCP server, so that an AI can make sounds with the user.
//!
//! The server runs on its own thread and speaks MCP Streamable HTTP. Tools that
//! read or change the live sound are queued to the UI thread, where
//! [`dispatch`] applies them as the panel would. Offline renders run on their
//! own engine.

pub mod dispatch;
pub mod render;
pub mod server;

use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

use eframe::egui;
use tokio::sync::oneshot;

use synth_desktop_core::mcp::{McpSettings, McpStatus, RunningServer};

use crate::mcp::dispatch::{McpOp, McpReply};

/// The port of Chimera's server, one above the Rev2 app's, so both can run.
pub const DEFAULT_PORT: u16 = synth_desktop_core::mcp::DEFAULT_PORT + 1;
/// The name clients know the server by.
pub const SERVER_NAME: &str = "noctum-chimera";
/// How long a tool waits for the UI thread before reporting it unresponsive.
const UI_TIMEOUT: Duration = Duration::from_secs(5);

/// The settings of a server that was never set up.
pub fn default_settings() -> McpSettings {
    McpSettings {
        port: DEFAULT_PORT,
        ..McpSettings::default()
    }
}

/// One queued operation and the channel its answer goes back on.
pub struct McpRequest {
    pub op: McpOp,
    pub reply: oneshot::Sender<Result<McpReply, String>>,
}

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
}

/// Owns the server thread and the UI-side end of the request queue.
pub struct McpServerManager {
    sender: Sender<McpRequest>,
    requests: Receiver<McpRequest>,
    running: Option<RunningServer>,
    applied: Option<McpSettings>,
    status: McpStatus,
}

impl McpServerManager {
    pub fn new() -> Self {
        let (sender, requests) = mpsc::channel();
        Self {
            sender,
            requests,
            running: None,
            applied: None,
            status: McpStatus::Stopped,
        }
    }

    /// Starts, restarts, or stops the server to match `settings`.
    pub fn apply(&mut self, settings: &McpSettings, ctx: &egui::Context) {
        self.running = None;
        self.status = McpStatus::Stopped;
        self.applied = Some(settings.clone());
        if !settings.enabled {
            return;
        }
        if let Some(error) = settings.validation_error() {
            self.status = McpStatus::Error(error);
            return;
        }
        let bridge = McpBridge::new(self.sender.clone(), ctx.clone());
        match server::start(settings, bridge) {
            Ok(running) => {
                self.status = McpStatus::Running(running.address());
                self.running = Some(running);
            }
            Err(error) => self.status = McpStatus::Error(error.to_string()),
        }
    }

    /// True when `settings` differ from what the server last applied. The
    /// overwrite permission is read on every request, so it never needs that.
    pub fn is_pending(&self, settings: &McpSettings) -> bool {
        match &self.applied {
            Some(applied) => {
                let settings = McpSettings {
                    allow_overwrite_patches: applied.allow_overwrite_patches,
                    ..settings.clone()
                };
                *applied != settings
            }
            None => settings.enabled,
        }
    }

    pub fn status(&self) -> &McpStatus {
        &self.status
    }

    /// Every queued tool request, in arrival order.
    pub fn take_requests(&self) -> Vec<McpRequest> {
        self.requests.try_iter().collect()
    }
}
