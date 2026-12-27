//! Lets the tests of the app read the queues of the Rev2, as text: what reached
//! the engine, and what MIDI told the UI.

use synth_prophet::{
    program::ProgramData,
    rev2::{LayerPatch, Patch, ProgramPatterns},
};

use crate::engine::{AudioCommand, MidiProgram, MidiUiUpdate, SynthEngineAudio, SynthEngineBridge};

impl SynthEngineAudio {
    /// Takes what was sent to the engine since the last call.
    pub fn take_commands(&mut self) -> Vec<String> {
        let mut commands = Vec::new();
        self.control
            .drain(|command| commands.push(describe_command(command)));
        commands
    }
}

impl SynthEngineBridge {
    /// Takes what waits for the UI thread since its last frame: changes and
    /// programs for the library.
    pub fn take_midi_updates(&self) -> Vec<String> {
        let mut updates = Vec::new();
        self.view
            .drain_midi_ui_updates(|update| updates.push(describe_update(update)));
        self.view
            .drain_midi_program_imports(|program| updates.push(describe_import(&program)));
        updates
    }

    /// Whether changes wait for [`Self::take_midi_updates`] or the next frame.
    pub fn has_midi_updates(&self) -> bool {
        self.view.has_midi_ui_updates()
    }
}

fn describe_command(command: AudioCommand) -> String {
    match command {
        AudioCommand::Control(message) => format!("{message:?}"),
        AudioCommand::OnChannel(channel, message) => {
            format!("channel {}: {message:?}", channel.index() + 1)
        }
        AudioCommand::Program(patch, patterns) => {
            format!("program {}", describe_program(&patch, &patterns))
        }
        AudioCommand::LayerProgram(layer, patch, _) => {
            format!("layer {layer:?}: {}", describe_layer(&patch))
        }
    }
}

fn describe_update(update: MidiUiUpdate) -> String {
    match update {
        MidiUiUpdate::Program(program) => {
            format!(
                "Program {}",
                describe_program(&program.patch, &program.patterns)
            )
        }
        MidiUiUpdate::ProgramChange(loaded) => {
            let MidiProgram {
                target,
                path,
                program,
            } = *loaded;
            let program = describe_program(&program.patch, &program.patterns);
            format!("ProgramChange {target:?} {path}: {program}")
        }
        update => format!("{update:?}"),
    }
}

fn describe_import(program: &ProgramData) -> String {
    let (source, bank, number) = (program.source(), program.bank(), program.program());
    format!("import {source:?} bank {bank} program {number}")
}

fn describe_program(patch: &Patch, patterns: &ProgramPatterns) -> String {
    let rows = [&patterns.layer_a, &patterns.layer_b].map(|bank| bank.selected().rows.len());
    let (a, b) = (
        describe_layer(&patch.layer_a),
        describe_layer(&patch.layer_b),
    );
    format!("{:?} A {a}, B {b}, rows {rows:?}", patch.mode)
}

fn describe_layer(patch: &LayerPatch) -> String {
    let (cutoff, resonance) = (patch.filter.cutoff, patch.filter.resonance);
    format!(
        "{:?} cutoff {cutoff:.1} resonance {resonance:.3} bpm {}",
        patch.name.as_str(),
        patch.bpm
    )
}
