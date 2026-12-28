//! The `test-pattern` build: a full-size sequencer pattern on both layers and a
//! program change every few seconds, to check stack and speed on the board.

use noctum_hesper::instrument::{
    ControlMessage, LayerId, LayerMode, LayerTarget, Patch, TransportCommand,
    stress::{TestSteps, fill_test_patterns},
};

use crate::{
    audio::HardwareSynth,
    program_queue::{NextProgram, ProgramQueue},
};

/// Loads a program with patterns, and starts it.
///
/// Not inline, so that the patches do not become a part of the future of `main`.
#[inline(never)]
pub fn start(engine: &mut HardwareSynth, programs: &ProgramQueue) {
    if let Some(NextProgram { patch, patterns }) = program(programs) {
        engine.apply_patch_with_patterns(patch, patterns);
    }
    for layer in [LayerId::A, LayerId::B] {
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Explicit(layer.into()),
            command: TransportCommand::Start,
        });
    }
}

/// Asks for another program as MIDI and the panel do.
#[inline(never)]
pub fn queue_program(programs: &ProgramQueue) {
    if let Some(program) = program(programs) {
        programs.send(program);
    }
}

/// Logs where the pattern is, before the program changes.
pub fn log_position(engine: &HardwareSynth) {
    let position = engine.pattern_position(LayerId::A);
    defmt::info!(
        "test pattern: step={} voices={}",
        position.and_then(|position| position.steps[0]),
        engine.active_voice_count()
    );
}

fn program(programs: &ProgramQueue) -> Option<NextProgram> {
    let patterns = programs.take_patterns()?;
    fill_test_patterns(patterns, TestSteps::Notes);
    let patch = Patch {
        mode: LayerMode::Stack,
        ..Patch::default()
    };
    Some(NextProgram { patch, patterns })
}
