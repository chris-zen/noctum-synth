//! Lets the tests of the app read, as text, what reached the engine.

use crate::engine::{EngineAudio, EngineCommand};

impl EngineAudio {
    /// Takes what was sent to the engine since the last call.
    pub fn take_commands(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.commands.pop().ok())
            .map(|command| match command {
                EngineCommand::Control(message) => format!("{message:?}"),
                EngineCommand::Patch(patch) => format!(
                    "patch {:?} {:?} damping {:.2}",
                    patch.exciter.engine, patch.resonator.engine, patch.resonator.damping
                ),
                EngineCommand::Program(patch, patterns) => format!(
                    "program {:?} {:?} damping {:.2}, {} pattern(s) with {} row(s)",
                    patch.exciter.engine,
                    patch.resonator.engine,
                    patch.resonator.damping,
                    patterns.patterns().len(),
                    patterns.selected().rows.len(),
                ),
            })
            .collect()
    }
}
