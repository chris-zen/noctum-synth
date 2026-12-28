//! Lets the tests of the app read, as text, what reached the engine.

use noctum_core::{ControlMessage, control::LayerIndex};
use noctum_selkie::Zone;

use crate::engine::{EngineAudio, EngineCommand};

impl EngineAudio {
    /// Takes what was sent to the engine since the last call.
    pub fn take_commands(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.commands.pop().ok())
            .filter_map(|command| describe(&command))
            .collect()
    }
}

/// What one layer and no other needs is left out: how many there are, its zone and
/// that it is the edited one.
fn describe(command: &EngineCommand) -> Option<String> {
    let of = |layer: &usize| match layer {
        0 => String::new(),
        layer => format!("layer {} ", layer + 1),
    };
    let text = match command {
        EngineCommand::Layers(1) => return None,
        EngineCommand::Zone(0, zone) if *zone == Zone::DEFAULT => return None,
        EngineCommand::Control(ControlMessage::SetEditLayer(LayerIndex(0))) => return None,
        EngineCommand::Control(message) => format!("{message:?}"),
        EngineCommand::Patch(layer, patch) => format!(
            "{}patch {:?} {:?} damping {:.2}",
            of(layer),
            patch.exciter.engine,
            patch.resonator.engine,
            patch.resonator.damping
        ),
        EngineCommand::Program(layer, patch, patterns) => format!(
            "{}program {:?} {:?} damping {:.2}, {} pattern(s) with {} row(s)",
            of(layer),
            patch.exciter.engine,
            patch.resonator.engine,
            patch.resonator.damping,
            patterns.patterns().len(),
            patterns.selected().rows.len(),
        ),
        command => format!("{command:?}"),
    };
    Some(text)
}
