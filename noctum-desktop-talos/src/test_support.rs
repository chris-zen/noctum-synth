//! Lets the tests of the app read, as text, what reached the engine.

use crate::engine::{EngineAudio, EngineCommand};

impl EngineAudio {
    /// Takes what was sent to the engine since the last call.
    pub fn take_commands(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.commands.pop().ok())
            .map(|command| describe(&command))
            .collect()
    }
}

fn describe(command: &EngineCommand) -> String {
    let models = |kit: &noctum_talos::Kit| {
        let models = kit.voices.map(|voice| voice.model.label());
        models.join(" ")
    };
    match command {
        EngineCommand::Control(message) => format!("{message:?}"),
        EngineCommand::Kit(kit) => format!("kit {}", models(kit)),
        EngineCommand::Program(kit, patterns) => format!(
            "program {}, {} pattern(s) with {} row(s)",
            models(kit),
            patterns.patterns().len(),
            patterns.selected().rows.len(),
        ),
        command => format!("{command:?}"),
    }
}
