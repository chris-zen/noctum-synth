//! The server as the UI thread owns it, and the queue between the two.
//!
//! Whoever serves the tools gives an operation (`Op`) and its answer (`Reply`).
//! A tool runs on the server's thread, and what it cannot do there it sends as an
//! operation through its [`McpBridge`]. Once a frame the UI thread takes what has
//! arrived with [`McpServerManager::next_request`], and answers it.

use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

use eframe::egui;
use rmcp::ServerHandler;
use tokio::sync::oneshot;

use crate::{
    mcp::{McpSettings, McpStatus, RunningServer, start},
    settings::McpState,
};

/// How long a tool waits for the UI thread before reporting it unresponsive.
const UI_TIMEOUT: Duration = Duration::from_secs(5);

/// Starts and stops the server, and holds the UI thread's end of the queue.
pub struct McpServerManager<Op, Reply> {
    sender: Sender<McpRequest<Op, Reply>>,
    /// Dropped before the server is stopped, so that no call still waits then.
    requests: Receiver<McpRequest<Op, Reply>>,
    running: Option<RunningServer>,
    applied: Option<McpSettings>,
    status: McpStatus,
}

impl<Op, Reply> Default for McpServerManager<Op, Reply> {
    fn default() -> Self {
        let (sender, requests) = mpsc::channel();
        Self {
            sender,
            requests,
            running: None,
            applied: None,
            status: McpStatus::Stopped,
        }
    }
}

impl<Op, Reply> McpServerManager<Op, Reply> {
    /// Starts, restarts, or stops the server to match `settings`. `service` gives
    /// what makes a handler for each client that connects. What the server before
    /// had asked for is still done.
    pub fn apply<S, F>(
        &mut self,
        settings: &McpSettings,
        ctx: &egui::Context,
        service: impl FnOnce(McpBridge<Op, Reply>) -> F,
    ) where
        S: ServerHandler + Send + Sync + 'static,
        F: Fn() -> S + Send + Sync + 'static,
    {
        self.stop();
        self.applied = Some(settings.clone());
        if !settings.enabled {
            return;
        }
        if let Some(error) = settings.validation_error() {
            self.status = McpStatus::Error(error);
            return;
        }
        let bridge = McpBridge {
            sender: self.sender.clone(),
            ctx: ctx.clone(),
        };
        match start(settings, service(bridge)) {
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

    /// How the server is doing, for the page where `settings` are edited.
    pub fn state(&self, settings: &McpSettings) -> McpState {
        McpState {
            status: self.status.clone(),
            pending: self.is_pending(settings),
        }
    }

    /// The queued request that came first.
    pub fn next_request(&self) -> Option<McpRequest<Op, Reply>> {
        self.requests.try_recv().ok()
    }

    /// True when `settings` differ from what the server last applied. The
    /// overwrite permission is read on every request, so it never needs that.
    fn is_pending(&self, settings: &McpSettings) -> bool {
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
}

/// One queued operation and the channel its answer goes back on. Dropping it
/// tells the caller that nobody answers.
pub struct McpRequest<Op, Reply> {
    pub op: Op,
    pub reply: oneshot::Sender<Result<Reply, String>>,
}

/// The server's end of the queue.
pub struct McpBridge<Op, Reply> {
    sender: Sender<McpRequest<Op, Reply>>,
    ctx: egui::Context,
}

impl<Op, Reply> Clone for McpBridge<Op, Reply> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            ctx: self.ctx.clone(),
        }
    }
}

impl<Op, Reply> McpBridge<Op, Reply> {
    /// Queues `op` for the UI thread and waits for its reply. If the caller stops
    /// waiting, the operation is still done.
    pub async fn call(&self, op: Op) -> Result<Reply, String> {
        self.call_within(op, UI_TIMEOUT).await
    }

    /// Likewise for an operation that takes longer than a frame.
    pub async fn call_within(&self, op: Op, timeout: Duration) -> Result<Reply, String> {
        let receiver = self
            .queue(op)
            .ok_or_else(|| "The synth app is shutting down".to_owned())?;
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("The synth app dropped the request".into()),
            Err(_) => Err("The synth app UI did not respond; is the window open?".into()),
        }
    }

    /// Queues `op` where nobody can wait for a reply. It outlives the server that
    /// asks, but not the app.
    pub fn post(&self, op: Op) {
        let _ = self.queue(op);
    }

    /// `None` if the UI thread is gone.
    fn queue(&self, op: Op) -> Option<oneshot::Receiver<Result<Reply, String>>> {
        let (reply, receiver) = oneshot::channel();
        self.sender.send(McpRequest { op, reply }).ok()?;
        self.ctx.request_repaint();
        Some(receiver)
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use tokio::task::JoinHandle;

    use super::*;

    /// Serves no tools.
    struct Nothing;

    impl ServerHandler for Nothing {}

    type Manager = McpServerManager<(), ()>;

    #[test]
    fn server_starts_stops_and_reports_a_busy_port() {
        let ctx = egui::Context::default();
        let mut manager = Manager::default();
        let port = free_port();
        let settings = McpSettings {
            enabled: true,
            port,
            ..McpSettings::default()
        };

        manager.apply(&settings, &ctx, |_| || Nothing);
        let state = manager.state(&settings);
        assert!(matches!(state.status, McpStatus::Running(addr) if addr.port() == port));
        assert!(!state.pending);
        assert!(!manager.is_pending(&McpSettings {
            allow_overwrite_patches: true,
            ..settings.clone()
        }));
        assert!(manager.is_pending(&McpSettings {
            max_render_seconds: 1,
            ..settings.clone()
        }));

        let mut second = Manager::default();
        second.apply(&settings, &ctx, |_| || Nothing);
        assert!(matches!(second.status, McpStatus::Error(_)));

        manager.apply(
            &McpSettings {
                enabled: false,
                ..settings.clone()
            },
            &ctx,
            |_| || Nothing,
        );
        assert_eq!(manager.status, McpStatus::Stopped);
        TcpListener::bind(("127.0.0.1", port)).expect("port is released after stop");
    }

    #[test]
    fn a_call_ends_with_or_without_an_answer() {
        let manager = McpServerManager::<u32, u32>::default();
        let bridge = McpBridge {
            sender: manager.sender.clone(),
            ctx: egui::Context::default(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let call = |op| {
            let bridge = bridge.clone();
            runtime.spawn(async move { bridge.call(op).await })
        };
        let take = || loop {
            if let Some(request) = manager.next_request() {
                return request;
            }
            std::thread::yield_now();
        };

        let answered = call(20);
        let request = take();
        assert!(request.reply.send(Ok(request.op + 1)).is_ok());
        assert_eq!(runtime.block_on(answered).unwrap(), Ok(21));

        let waiting = call(1);
        let request = take();
        let queued = call(2);
        drop(request);
        let ends =
            |call: JoinHandle<Result<u32, String>>| runtime.block_on(call).unwrap().unwrap_err();
        assert_eq!(ends(waiting), "The synth app dropped the request");
        drop(manager);
        // Which of the two depends on whether it was in the queue by then.
        let ended = ends(queued);
        assert!(ended.starts_with("The synth app "), "{ended}");
        assert_eq!(ends(call(3)), "The synth app is shutting down");
    }

    fn free_port() -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.local_addr().unwrap().port()
    }
}
