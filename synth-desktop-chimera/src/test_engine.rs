//! An engine at the other end of the queue, for the tests.

use synth_chimera::{Program, SynthEngine, delay_memory_len};
use synth_core::sequencer::{NoteStep, PatternBank, PatternEdit, RowSettings};

use crate::{
    engine::{EngineAudio, EngineBridge, EngineCommand},
    output::{Control, output},
};

pub const SAMPLE_RATE: f32 = 48_000.0;

pub type TestEngine = SynthEngine<Vec<f32>, Box<PatternBank>>;

pub struct Played {
    pub bridge: EngineBridge,
    pub audio: EngineAudio,
    pub engine: TestEngine,
}

impl Played {
    pub fn new() -> Self {
        let bridge = EngineBridge::new();
        Self {
            audio: bridge.rebind(),
            bridge,
            engine: test_engine(),
        }
    }

    pub fn control(&self) -> Control {
        Control {
            engine: self.bridge.control.clone(),
            output: output(),
        }
    }

    /// Has the engine do what was sent to it.
    pub fn take(&mut self) {
        take_commands(&mut self.audio, &mut self.engine);
    }

    /// As [`Self::take`], and then plays long enough for any note to die away.
    pub fn play(&mut self) {
        self.take();
        let mut output = vec![0.0; 48_000 * 4];
        self.engine.process_interleaved(&mut output, 1);
    }
}

pub fn test_engine() -> TestEngine {
    let memory = vec![0.0; delay_memory_len(SAMPLE_RATE)];
    SynthEngine::with_patterns(SAMPLE_RATE, memory).unwrap()
}

pub fn take_commands(audio: &mut EngineAudio, engine: &mut TestEngine) {
    while let Ok(command) = audio.commands.pop() {
        match command {
            EngineCommand::Control(message) => engine.handle_control(message),
            EngineCommand::Patch(patch) => engine.apply_patch(&patch),
            EngineCommand::Program(patch, patterns) => {
                engine.apply_patch(&patch);
                engine.set_patterns(Some(patterns));
            }
        }
    }
}

/// The default sound with a pattern that plays `note` at one step.
pub fn with_note(note: u8, step: usize) -> Program {
    let mut program = Program::default();
    let pattern = program.patterns.selected_mut();
    let settings = RowSettings::for_note(note);
    pattern.apply(PatternEdit::InsertRow { row: 0, settings });
    pattern.apply(PatternEdit::SetNoteStep {
        row: 0,
        step: step as u8,
        value: NoteStep {
            on: true,
            ..NoteStep::default()
        },
    });
    program
}
