//! An engine at the other end of the queue, for the tests.

use noctum_core::sequencer::{NoteStep, PatternBank, PatternEdit};
use noctum_talos::{Program, Synth, effects_memory_len};

use crate::{
    engine::{EngineAudio, EngineBridge, apply_command},
    output::{Control, output},
};

pub const SAMPLE_RATE: f32 = 48_000.0;

pub type TestEngine = Synth<Vec<f32>, Box<PatternBank>>;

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
}

pub fn test_engine() -> TestEngine {
    let memory = vec![0.0; effects_memory_len(SAMPLE_RATE)];
    Synth::with_patterns(SAMPLE_RATE, memory).unwrap()
}

pub fn take_commands(audio: &mut EngineAudio, engine: &mut TestEngine) {
    while let Ok(command) = audio.commands.pop() {
        apply_command(engine, command);
    }
}

/// The default kit with a pattern that hits `voice` at one step.
pub fn with_hit(voice: usize, step: usize) -> Program {
    let mut program = Program::default();
    program
        .patterns
        .selected_mut()
        .apply(PatternEdit::SetNoteStep {
            row: voice as u8,
            step: step as u8,
            value: NoteStep {
                on: true,
                ..NoteStep::default()
            },
        });
    program
}
