//! What the panel needs done for it.

use synth_prophet::rev2::ControlMessage;

/// Carries out what the panel asks for. Neither call may block; `false` says
/// the request was dropped.
pub trait Host {
    /// Passes `command` to the synth.
    fn control(&mut self, command: ControlMessage) -> bool;

    /// Plays a stored program; both from 0.
    fn load_program(&mut self, bank: u8, program: u8) -> bool;
}
