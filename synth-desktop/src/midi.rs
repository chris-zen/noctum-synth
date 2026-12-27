//! The MIDI inputs of the app, and which instrument hears them.
//!
//! The inputs are the same for every instrument, by [`MidiSettings`], and stay open
//! whichever one plays. The outputs are the instruments' own.

use synth_desktop_core::{
    config::MidiSettings,
    midi::{InputChanges, InputContext, MidiInputPorts, PortConnectionState},
};
use synth_desktop_prophet_rev2 as rev2;

pub struct MidiInputs {
    ports: MidiInputPorts,
    instruments: InstrumentInputs,
}

impl MidiInputs {
    /// Opens the inputs of `settings`, for the instrument with the folder `selected`.
    /// From here on they play, so the engines have their volume before.
    pub fn open(instruments: InstrumentInputs, settings: &MidiSettings, selected: &str) -> Self {
        let mut inputs = Self {
            ports: MidiInputPorts::new(),
            instruments,
        };
        inputs.follow(settings, selected);
        inputs
    }

    /// Opens and closes inputs by `settings`, and passes their switches, the clock
    /// mode and which are the own input of a synth on to the open ones. What this
    /// leaves held is for [`crate::instrument::Instrument::midi_inputs_changed`].
    pub fn follow(&mut self, settings: &MidiSettings, selected: &str) -> InputChanges {
        self.ports
            .sync(settings, selected, |input| self.instruments.handler(input))
    }

    /// Once a frame: closes the inputs that are unplugged and opens those that are
    /// back. Returns the same as [`Self::follow`].
    pub fn tick(&mut self) -> InputChanges {
        self.ports.tick(|input| self.instruments.handler(input))
    }

    /// The inputs of `settings` that are open.
    pub fn connected(&mut self, settings: &MidiSettings) -> Vec<String> {
        self.ports.refresh_available_ports();
        let chosen = settings.inputs.iter().map(|entry| &entry.port);
        chosen
            .filter(|port| self.ports.connection_state(port) == PortConnectionState::Connected)
            .cloned()
            .collect()
    }
}

/// The way into each instrument.
pub struct InstrumentInputs {
    pub rev2: rev2::MidiInput,
}

impl InstrumentInputs {
    /// What the thread of a port calls with each message. It has a receiver for
    /// every instrument, and gives the message to that of the selected one.
    fn handler(&self, input: InputContext) -> impl FnMut(u64, &[u8]) + Send + use<> {
        let mut rev2 = self.rev2.receiver();
        move |timestamp, message| input.deliver(&mut rev2, timestamp, message)
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, thread::sleep, time::Duration};

    use synth_desktop_core::{
        config::{DesktopSettings, MidiSettings, SettingsFile},
        host::HostState,
        midi::{CutOff, InputChanges, Player, offline::OfflinePorts},
    };
    use synth_desktop_prophet_rev2::{self as rev2, Rev2, SynthEngineBridge};

    use crate::midi::{InstrumentInputs, MidiInputs};

    const SELECTED: &str = Rev2::INFO.folder;

    #[test]
    fn an_input_is_connected_while_its_device_is_there() {
        let devices = OfflinePorts::install();
        devices.plug("Keys");
        let mut settings = MidiSettings::default();
        for port in ["Keys", "Not There"] {
            settings.add_input(port.to_owned());
        }
        let mut inputs = MidiInputs::open(instruments(), &settings, SELECTED);
        assert_eq!(inputs.connected(&settings), ["Keys"]);

        devices.unplug("Keys");
        assert!(inputs.connected(&settings).is_empty());
        devices.plug("Not There");
        sleep(Duration::from_millis(550));
        let gone = CutOff {
            player: Player::input(0),
            notes: true,
            clock: true,
        };
        let expected = InputChanges {
            closed: true,
            cut_off: vec![gone],
            other_channel: false,
        };
        assert_eq!(inputs.tick(), expected);
        assert_eq!(inputs.connected(&settings), ["Not There"]);
        sleep(Duration::from_millis(550));
        assert_eq!(inputs.tick(), InputChanges::default());
    }

    #[test]
    fn an_input_removed_while_its_device_is_away_stays_closed() {
        let devices = OfflinePorts::install();
        devices.plug("Keys");
        let mut settings = MidiSettings::default();
        settings.add_input("Keys".to_owned());
        let mut inputs = MidiInputs::open(instruments(), &settings, SELECTED);
        devices.unplug("Keys");
        sleep(Duration::from_millis(550));
        inputs.tick();
        settings.inputs.clear();
        inputs.follow(&settings, SELECTED);

        devices.plug("Keys");
        sleep(Duration::from_millis(550));
        inputs.tick();
        assert!(!devices.play("Keys", 0, &[0x90, 60, 100]));
    }

    #[test]
    fn only_another_channel_of_an_open_input_ends_the_notes() {
        let devices = OfflinePorts::install();
        devices.plug("Keys");
        let mut settings = MidiSettings::default();
        settings.add_input("Keys".to_owned());
        let mut inputs = MidiInputs::open(instruments(), &settings, SELECTED);
        settings.inputs[0].forward = true;
        assert!(!inputs.follow(&settings, SELECTED).other_channel);
        settings.inputs[0].channel = Some(3);
        assert!(inputs.follow(&settings, SELECTED).other_channel);
        assert!(!inputs.follow(&settings, SELECTED).other_channel);
    }

    fn instruments() -> InstrumentInputs {
        let dir = tempfile::tempdir().unwrap();
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        let config = rev2::load_config(dir.path()).unwrap();
        let rev2 = Rev2::new(SynthEngineBridge::new(), config, &HostState::new(desktop));
        InstrumentInputs {
            rev2: rev2.midi_input(),
        }
    }
}
