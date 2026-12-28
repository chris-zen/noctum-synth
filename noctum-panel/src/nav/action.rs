//! What the inputs ask of the synth and of the host.

use heapless::Deque;

use noctum_core::control::ControlMessage;

#[cfg(feature = "settings")]
use crate::settings::SettingChange;

/// Actions one input can ask for at once.
const ACTIONS: usize = 8;

pub enum Action {
    Control(ControlMessage),
    /// Play a stored program; both from 0.
    Load {
        bank: u8,
        program: u8,
    },
    /// Listen to this MIDI channel, from 1, or to all with 0.
    MidiChannel(u8),
    /// Store the patch that plays as a program; both from 0.
    Save {
        bank: u8,
        program: u8,
    },
    /// Replace the patch that plays with the init patch.
    Init,
    /// A settings page changed something.
    #[cfg(feature = "settings")]
    Setting(SettingChange),
}

/// What waits for the host, oldest first.
#[derive(Default)]
pub struct Actions(Deque<Action, ACTIONS>);

impl Actions {
    pub fn push(&mut self, action: Action) {
        // Inputs are handled one at a time, and each asks for little.
        let _ = self.0.push_back(action);
    }

    pub fn control(&mut self, command: impl Into<ControlMessage>) {
        self.push(Action::Control(command.into()));
    }

    pub(crate) fn next(&mut self) -> Option<Action> {
        self.0.pop_front()
    }
}
