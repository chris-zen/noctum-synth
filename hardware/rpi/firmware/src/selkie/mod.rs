//! Selkie on the Mini: its engine as the audio thread drives it ([`synth`]),
//! its MIDI ([`midi`]) and its stored programs ([`programs`]).

pub mod midi;
pub mod programs;
pub mod synth;

use noctum_core::ControlMessage;

pub use programs::Programs;
pub use synth::Synth;

/// What the screen and the MIDI thread ask of Selkie's engine.
///
/// The contents are held inline, not boxed: the audio thread drops them and must
/// free nothing.
#[derive(Debug, PartialEq)]
pub enum Command {
    Control(ControlMessage),
    /// A stored program: it plays and is the one the screen marks.
    Program {
        bank: u8,
        program: u8,
        contents: programs::Loaded,
    },
    /// Store the sound that plays in this user slot.
    Save {
        slot: u8,
    },
    /// Replace the sound with the init patch.
    Init,
    /// A sound from outside, which is not a stored program.
    Edit(programs::Loaded),
}
