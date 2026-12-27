use std::thread;

use serde_json::{Map, Value};
use tokio::sync::oneshot;

use synth_analysis::compare::observation::Difference;
use synth_desktop_chimera::mcp as chimera;
use synth_desktop_core::mcp::{analysis::Rendered, render::RenderRequest};
use synth_desktop_prophet_rev2::mcp as rev2;

use crate::instrument::InstrumentKind;

/// The engines need a deep stack; tokio workers do not have one.
const RENDER_STACK_BYTES: usize = 32 * 1024 * 1024;

/// A copy of a sound with the engine settings it is heard with, to render it on
/// another thread and to keep it with an attempt.
#[derive(Debug, Clone)]
// It is boxed where it is passed on.
#[allow(clippy::large_enum_variant)]
pub enum Snapshot {
    Rev2(rev2::RenderSnapshot),
    Chimera(chimera::RenderSnapshot),
}

impl Snapshot {
    /// Whose sound it is.
    pub fn kind(&self) -> InstrumentKind {
        match self {
            Self::Rev2(_) => InstrumentKind::Rev2,
            Self::Chimera(_) => InstrumentKind::Chimera,
        }
    }

    /// What the patch or buffer is called.
    pub fn name(&self) -> &str {
        match self {
            Self::Rev2(snapshot) => &snapshot.name,
            Self::Chimera(snapshot) => &snapshot.name,
        }
    }

    /// The name as part of a file name.
    pub fn file_name(&self) -> String {
        match self {
            Self::Rev2(snapshot) => snapshot.file_name(),
            Self::Chimera(snapshot) => snapshot.file_name(),
        }
    }

    /// Renders with another rate than that of the audio device.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        match self {
            Self::Rev2(snapshot) => snapshot.sample_rate = sample_rate,
            Self::Chimera(snapshot) => snapshot.sample_rate = sample_rate,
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
                    Self::Rev2(snapshot) => snapshot.render(&request),
                    Self::Chimera(snapshot) => snapshot.render(&request),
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
            Self::Rev2(snapshot) => snapshot.hints(difference),
            Self::Chimera(snapshot) => snapshot.hints(difference),
        }
    }

    /// The parameters that `other` has different.
    pub fn changes_to(&self, other: &Self) -> Vec<Value> {
        match (self, other) {
            (Self::Rev2(before), Self::Rev2(after)) => before.changes_to(after),
            (Self::Chimera(before), Self::Chimera(after)) => before.changes_to(after),
            // Each instrument has its own attempts, so these are never compared.
            (Self::Rev2(_), Self::Chimera(_)) | (Self::Chimera(_), Self::Rev2(_)) => Vec::new(),
        }
    }

    /// Choices of the engine that are no parameters, for the report of an attempt.
    pub fn engine_choices(&self) -> Map<String, Value> {
        match self {
            Self::Rev2(snapshot) => snapshot.engine_choices(),
            Self::Chimera(snapshot) => snapshot.engine_choices(),
        }
    }
}
