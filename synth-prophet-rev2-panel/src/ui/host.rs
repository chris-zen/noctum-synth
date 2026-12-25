//! What the panel needs done for it.

use synth_prophet::rev2::ControlMessage;

/// Carries out what the panel asks for. Neither call may block; `false` says
/// the request was dropped.
pub trait Host {
    /// Passes `command` to the synth.
    fn control(&mut self, command: ControlMessage) -> bool;

    /// Plays a stored program; both from 0.
    fn load_program(&mut self, bank: u8, program: u8) -> bool;

    /// Listens to this MIDI channel, from 1, or to all with 0. Only asked for
    /// once the panel was told one, see [`crate::Panel::set_midi_channel`].
    fn set_midi_channel(&mut self, _channel: u8) -> bool {
        false
    }

    /// Stores the patch that plays as a program; both from 0. Only asked for
    /// when the panel offers it, see [`crate::Panel::with_program_actions`].
    fn save_program(&mut self, _bank: u8, _program: u8) -> bool {
        false
    }

    /// Replaces the patch that plays with the init patch.
    fn init_patch(&mut self) -> bool {
        false
    }

    /// A settings page asked for something. Without the `settings` feature, and
    /// for a project that has no settings, nothing asks.
    #[cfg(feature = "settings")]
    fn setting(&mut self, _change: crate::ui::settings::SettingChange) -> bool {
        false
    }
}
