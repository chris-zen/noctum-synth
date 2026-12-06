//! Embedded MCP server for AI-assisted sound design.
//!
//! The server runs on its own tokio thread and speaks MCP Streamable HTTP. Tool
//! calls that read or edit the live patch are queued to the UI thread
//! ([`bridge`]), where [`dispatch`] applies them through the same code paths the
//! knobs use. Offline renders run on their own thread and never touch the live
//! audio engine.

pub mod analysis;
pub mod bridge;
pub mod dispatch;
pub mod notes;
pub mod params;
pub mod render;
pub mod semantics;
pub mod sequence;
pub mod server;

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::mpsc::{self, Receiver, Sender},
};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::mcp::{
    bridge::{McpBridge, McpRequest},
    server::RunningServer,
};

/// Default TCP port for the MCP endpoint.
pub const DEFAULT_PORT: u16 = 7411;
/// Lowest port the settings accept (below this needs elevated privileges).
pub const MIN_PORT: u16 = 1024;
/// Path the MCP endpoint is served at.
pub const ENDPOINT_PATH: &str = "/mcp";
/// Default upper bound for one offline render.
pub const DEFAULT_MAX_RENDER_SECONDS: u32 = 20;
/// Absolute ceiling for the render-length setting.
pub const MAX_RENDER_SECONDS_LIMIT: u32 = 60;

/// User-facing MCP server configuration, persisted with the app settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpSettings {
    pub enabled: bool,
    pub port: u16,
    /// Listen on every interface instead of loopback only; requires a token.
    pub allow_lan: bool,
    /// Bearer token clients must send; empty disables the check (loopback only).
    pub auth_token: String,
    /// Lets `save_patch` replace an existing user patch when the call asks to.
    pub allow_overwrite_patches: bool,
    pub max_render_seconds: u32,
}

impl Default for McpSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_PORT,
            allow_lan: false,
            auth_token: String::new(),
            allow_overwrite_patches: false,
            max_render_seconds: DEFAULT_MAX_RENDER_SECONDS,
        }
    }
}

impl McpSettings {
    /// Address the server binds to.
    pub fn bind_address(&self) -> SocketAddr {
        let ip = if self.allow_lan {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        } else {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        };
        SocketAddr::new(ip, self.port)
    }

    /// URL a client on this machine connects to.
    pub fn local_url(&self) -> String {
        format!("http://127.0.0.1:{}{ENDPOINT_PATH}", self.port)
    }

    /// Reason these settings cannot start a server, if any.
    pub fn validation_error(&self) -> Option<String> {
        if self.port < MIN_PORT {
            return Some(format!("Port must be {MIN_PORT} or higher"));
        }
        if self.allow_lan && self.auth_token.trim().is_empty() {
            return Some("Network access needs an access token".into());
        }
        None
    }

    pub fn render_limit_seconds(&self) -> f32 {
        self.max_render_seconds.clamp(1, MAX_RENDER_SECONDS_LIMIT) as f32
    }
}

/// Generates a random 32-character access token from OS randomness.
pub fn generate_token() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        bytes.iter_mut().for_each(|byte| *byte = fastrand::u8(..));
    }
    bytes
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()]))
        .collect()
}

/// State of the server as shown in Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpStatus {
    Stopped,
    Running(SocketAddr),
    Error(String),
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
        match server::start(settings, bridge) {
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

    /// True when `settings` differ from what the server last applied.
    pub fn is_pending(&self, settings: &McpSettings) -> bool {
        match &self.applied {
            Some(applied) => applied != settings,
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

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use eframe::egui;

    use crate::mcp::{DEFAULT_PORT, McpServerManager, McpSettings, McpStatus, generate_token};

    #[test]
    fn defaults_keep_the_server_off_and_local() {
        let settings = McpSettings::default();
        assert!(!settings.enabled);
        assert_eq!(settings.port, DEFAULT_PORT);
        assert!(settings.bind_address().ip().is_loopback());
        assert_eq!(settings.validation_error(), None);
    }

    #[test]
    fn network_access_requires_a_token() {
        let mut settings = McpSettings {
            allow_lan: true,
            ..McpSettings::default()
        };
        assert!(settings.validation_error().is_some());
        settings.auth_token = generate_token();
        assert_eq!(settings.validation_error(), None);
        assert!(settings.bind_address().ip().is_unspecified());
    }

    #[test]
    fn privileged_ports_are_rejected() {
        let settings = McpSettings {
            port: 80,
            ..McpSettings::default()
        };
        assert!(settings.validation_error().is_some());
    }

    #[test]
    fn generated_tokens_are_long_and_distinct() {
        let first = generate_token();
        assert_eq!(first.len(), 32);
        assert_ne!(first, generate_token());
    }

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
