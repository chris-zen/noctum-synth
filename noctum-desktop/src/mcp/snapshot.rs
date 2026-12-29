use std::thread;

use serde_json::{Map, Value};
use tokio::sync::oneshot;

use noctum_analysis::compare::observation::Difference;
use noctum_desktop_core::mcp::{analysis::Rendered, render::RenderRequest};
use noctum_desktop_hesper::mcp as hesper;
use noctum_desktop_selkie::mcp as selkie;
use noctum_desktop_talos::mcp as talos;

use crate::instrument::InstrumentKind;

/// The engines need a deep stack; tokio workers do not have one.
const RENDER_STACK_BYTES: usize = 32 * 1024 * 1024;

/// A copy of a sound with the engine settings it is heard with, to render it on
/// another thread and to keep it with an attempt.
#[derive(Debug, Clone)]
// It is boxed where it is passed on.
#[allow(clippy::large_enum_variant)]
pub enum Snapshot {
    Hesper(hesper::RenderSnapshot),
    Selkie(selkie::RenderSnapshot),
    Talos(talos::RenderSnapshot),
}

impl Snapshot {
    /// Whose sound it is.
    pub fn kind(&self) -> InstrumentKind {
        match self {
            Self::Hesper(_) => InstrumentKind::Hesper,
            Self::Selkie(_) => InstrumentKind::Selkie,
            Self::Talos(_) => InstrumentKind::Talos,
        }
    }

    /// What the patch or buffer is called.
    pub fn name(&self) -> &str {
        match self {
            Self::Hesper(snapshot) => &snapshot.name,
            Self::Selkie(snapshot) => &snapshot.name,
            Self::Talos(snapshot) => &snapshot.name,
        }
    }

    /// The name as part of a file name.
    pub fn file_name(&self) -> String {
        match self {
            Self::Hesper(snapshot) => snapshot.file_name(),
            Self::Selkie(snapshot) => snapshot.file_name(),
            Self::Talos(snapshot) => snapshot.file_name(),
        }
    }

    /// Renders with another rate than that of the audio device.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        match self {
            Self::Hesper(snapshot) => snapshot.sample_rate = sample_rate,
            Self::Selkie(snapshot) => snapshot.sample_rate = sample_rate,
            Self::Talos(snapshot) => snapshot.sample_rate = sample_rate,
        }
    }

    /// Plays `request` on an engine of its own, on a thread of its own, and waits
    /// for the result.
    pub async fn render(self, request: RenderRequest) -> Result<Rendered, String> {
        let (sender, receiver) = oneshot::channel();
        thread::Builder::new()
            .name("mcp-render".into())
            .stack_size(RENDER_STACK_BYTES)
            .spawn(move || {
                let _ = sender.send(match self {
                    Self::Hesper(snapshot) => snapshot.render(&request),
                    Self::Selkie(snapshot) => snapshot.render(&request),
                    Self::Talos(snapshot) => snapshot.render(&request),
                });
            })
            .map_err(|error| format!("Could not start the render thread: {error}"))?;
        receiver
            .await
            .map_err(|_| "The render thread stopped unexpectedly".to_owned())?
    }

    /// Controls that make this sound, which was compared with a reference, differ
    /// less.
    pub fn hints(&self, difference: &Difference) -> Vec<String> {
        match self {
            Self::Hesper(snapshot) => snapshot.hints(difference),
            Self::Selkie(snapshot) => snapshot.hints(difference),
            Self::Talos(snapshot) => snapshot.hints(difference),
        }
    }

    /// The parameters that `other` has different.
    pub fn changes_to(&self, other: &Self) -> Vec<Value> {
        match (self, other) {
            (Self::Hesper(before), Self::Hesper(after)) => before.changes_to(after),
            (Self::Selkie(before), Self::Selkie(after)) => before.changes_to(after),
            (Self::Talos(before), Self::Talos(after)) => before.changes_to(after),
            // Each instrument has its own attempts, so these are never compared.
            _ => Vec::new(),
        }
    }

    /// Choices of the engine that are no parameters, for the report of an attempt.
    pub fn engine_choices(&self) -> Map<String, Value> {
        match self {
            Self::Hesper(snapshot) => snapshot.engine_choices(),
            Self::Selkie(snapshot) => snapshot.engine_choices(),
            Self::Talos(snapshot) => snapshot.engine_choices(),
        }
    }
}
