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

use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;

use synth_desktop_core::mcp::{McpSettings, McpStatus, RunningServer};

use crate::{
    config::app_dir,
    mcp::{
        bridge::{McpBridge, McpRequest},
        matching::{Matching, SharedStore},
    },
};

/// Owns the server thread and the UI-side end of the request queue.
pub struct McpServerManager {
    sender: Sender<McpRequest>,
    requests: Receiver<McpRequest>,
    running: Option<RunningServer>,
    applied: Option<McpSettings>,
    status: McpStatus,
    /// Outlives the server, so that applying settings keeps loaded references.
    references: SharedStore,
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
            references: Default::default(),
        }
    }

    /// Starts, restarts, or stops the server to match `settings`.
    pub fn apply(&mut self, settings: &McpSettings, ctx: &egui::Context) {
        self.stop();
        self.applied = Some(settings.clone());
        if !settings.enabled {
            return;
        }
        if let Some(error) = settings.validation_error() {
            self.status = McpStatus::Error(error);
            return;
        }
        let bridge = McpBridge::new(self.sender.clone(), ctx.clone());
        let matching = Matching::new(
            self.references.clone(),
            app_dir().map(|dir| dir.join("references")),
            settings.allow_lan,
        );
        match server::start(settings, bridge, matching) {
            Ok(running) => {
                self.status = McpStatus::Running(running.address());
                self.running = Some(running);
            }
            Err(err) => self.status = McpStatus::Error(err.to_string()),
        }
    }

    pub fn stop(&mut self) {
        self.running = None;
        self.status = McpStatus::Stopped;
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

    /// Reads as serving `settings` at `address`, without opening a port.
    #[cfg(test)]
    pub(crate) fn pretend_running(
        &mut self,
        settings: &McpSettings,
        address: std::net::SocketAddr,
    ) {
        self.applied = Some(settings.clone());
        self.status = McpStatus::Running(address);
    }

    /// Every queued tool request, in arrival order.
    pub fn take_requests(&self) -> Vec<McpRequest> {
        self.requests.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use eframe::egui;

    use synth_desktop_core::mcp::{McpSettings, McpStatus};

    use crate::mcp::McpServerManager;

    #[test]
    fn server_starts_stops_and_reports_a_busy_port() {
        let ctx = egui::Context::default();
        let mut manager = McpServerManager::new();
        let port = free_port();
        let settings = McpSettings {
            enabled: true,
            port,
            ..McpSettings::default()
        };

        manager.apply(&settings, &ctx);
        assert!(matches!(manager.status(), McpStatus::Running(addr) if addr.port() == port));
        assert!(!manager.is_pending(&settings));
        assert!(!manager.is_pending(&McpSettings {
            allow_overwrite_patches: true,
            ..settings.clone()
        }));
        assert!(manager.is_pending(&McpSettings {
            max_render_seconds: 1,
            ..settings.clone()
        }));

        let mut second = McpServerManager::new();
        second.apply(&settings, &ctx);
        assert!(matches!(second.status(), McpStatus::Error(_)));

        manager.apply(
            &McpSettings {
                enabled: false,
                ..settings.clone()
            },
            &ctx,
        );
        assert_eq!(manager.status(), &McpStatus::Stopped);
        TcpListener::bind(("127.0.0.1", port)).expect("port is released after stop");
    }

    fn free_port() -> u16 {
        TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }
}
