//! The MCP server's transport and settings, free of any instrument's tools.
//!
//! [`start`] binds the port and serves any [`rmcp::ServerHandler`] over MCP
//! Streamable HTTP on a small tokio runtime of its own, with an optional bearer
//! token. [`manager`] owns it on the UI thread, with the queue through which tools
//! ask that thread. The tools themselves belong to the app, and what they ask of an
//! instrument is an [`op::McpOp`].

pub mod analysis;
pub mod captures;
pub mod manager;
pub mod notes;
pub mod op;
pub mod profile;
pub mod references;
pub mod render;
pub mod report;

use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    thread::JoinHandle,
    time::Duration,
};

use axum::{
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use rmcp::{
    ServerHandler,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use tokio_util::sync::CancellationToken;

/// How long shutdown waits for open connections before dropping them.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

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
    #[serde(deserialize_with = "read_token")]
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

/// The error of serde quotes what it could not read, and is printed.
fn read_token<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    String::deserialize(deserializer).map_err(|_| D::Error::custom("the access token is no text"))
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

/// A running server; dropping it stops the server and frees the port.
pub struct RunningServer {
    address: SocketAddr,
    cancel: CancellationToken,
    thread: Option<JoinHandle<()>>,
}

impl RunningServer {
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Binds the port now (so errors reach Settings) and serves `service` on a
/// background thread.
pub fn start<S>(settings: &McpSettings, service: S) -> io::Result<RunningServer>
where
    S: ServerHandler + Clone + Send + Sync + 'static,
{
    let listener = std::net::TcpListener::bind(settings.bind_address())?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("noctum-mcp")
        .enable_all()
        .build()?;
    let cancel = CancellationToken::new();
    let token = settings.auth_token.trim().to_owned();
    let allow_lan = settings.allow_lan;
    let server_cancel = cancel.clone();
    let thread = std::thread::Builder::new()
        .name("mcp-server".into())
        .spawn(move || {
            runtime.block_on(serve(listener, service, token, allow_lan, server_cancel));
            runtime.shutdown_timeout(Duration::from_millis(200));
        })?;
    Ok(RunningServer {
        address,
        cancel,
        thread: Some(thread),
    })
}

async fn serve<S>(
    listener: std::net::TcpListener,
    service: S,
    token: String,
    allow_lan: bool,
    cancel: CancellationToken,
) where
    S: ServerHandler + Clone + Send + Sync + 'static,
{
    let listener = match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("MCP server could not use its socket: {error}");
            return;
        }
    };
    let mut config =
        StreamableHttpServerConfig::default().with_cancellation_token(cancel.child_token());
    if allow_lan {
        config = config.disable_allowed_hosts();
    }
    let service: StreamableHttpService<S, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(service.clone()), Default::default(), config);
    let mut router = axum::Router::new().route_service(ENDPOINT_PATH, service);
    if !token.is_empty() {
        router = router.layer(middleware::from_fn_with_state(
            Arc::<str>::from(token),
            require_bearer,
        ));
    }
    let shutdown = cancel.clone();
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(async move { shutdown.cancelled().await });
    tokio::select! {
        result = server => {
            if let Err(error) = result {
                eprintln!("MCP server stopped: {error}");
            }
        }
        // Streaming responses can hold connections open; do not wait forever.
        () = async {
            cancel.cancelled().await;
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        } => {}
    }
}

async fn require_bearer(State(token): State<Arc<str>>, request: Request, next: Next) -> Response {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|given| constant_time_eq(given.trim().as_bytes(), token.as_bytes()));
    if authorized {
        next.run(request).await
    } else {
        (StatusCode::UNAUTHORIZED, "missing or wrong bearer token").into_response()
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// Rounds to five significant digits so JSON stays short and readable.
pub fn round_sig(value: f32) -> f64 {
    let value = f64::from(value);
    if value == 0.0 || !value.is_finite() {
        return 0.0;
    }
    let magnitude = value.abs().log10().floor() as i32;
    let scale = 10f64.powi(4 - magnitude);
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use crate::mcp::{DEFAULT_PORT, McpSettings, constant_time_eq, generate_token, round_sig};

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
    fn a_token_that_cannot_be_read_is_not_in_the_error() {
        let read = |json: &str| serde_json::from_str::<McpSettings>(json);
        assert!(read(r#"{ "auth_token": "abc" }"#).unwrap().auth_token == "abc");
        assert!(read("{}").unwrap().auth_token.is_empty());
        let error = read(r#"{ "auth_token": 123456 }"#).unwrap_err().to_string();
        assert!(!error.contains("123456"));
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
    fn bearer_tokens_compare_in_full() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreT"));
        assert!(!constant_time_eq(b"secret", b"secret2"));
    }

    #[test]
    fn significant_digits_are_rounded() {
        assert_eq!(round_sig(0.000123456), 0.00012346);
    }
}
