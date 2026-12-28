//! Lets the tests of the app read the queues of Hesper, as text: what reached
//! the engine, and what MIDI told the UI. And makes a sound to render.

use noctum_core::{
    MeasuredBankId,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType},
};
use noctum_hesper::{
    instrument::{
        LayerId, LayerPatch, Patch, Program, ProgramPatterns, ReverbAlgorithm, SourceEngineKind,
    },
    program::ProgramData,
};

use crate::{
    engine::{AudioCommand, MidiProgram, MidiUiUpdate, SynthEngineAudio, SynthEngineBridge},
    mcp::RenderSnapshot,
    render_threads::RenderThreads,
};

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

impl RenderSnapshot {
    /// `program` with the engine as a new user has it.
    pub fn of(program: Program) -> Self {
        Self {
            patch: program,
            name: "test".into(),
            edit_layer: LayerId::A,
            filter_type: FilterType::default(),
            filter_oversampling: FilterOversampling::Auto,
            reverb_algorithm: ReverbAlgorithm::default(),
            source_engine: SourceEngineKind::default_engine(),
            blep_method: BandlimitingMethod::ALL[0],
            measured_bank: MeasuredBankId::ALL[0].1,
            sample_rate: 48_000,
            render_threads: RenderThreads::AUTO,
        }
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
        AudioCommand::Changes(changes) => format!("changes {changes:?}"),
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
