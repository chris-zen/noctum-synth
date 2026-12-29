//! The MIDI inputs of the app, and which instrument hears them.
//!
//! The inputs are the same for every instrument, by [`MidiSettings`], and stay open
//! whichever one plays. The outputs are the instruments' own.
//!
//! On a switch nobody hears them for a while ([`MidiInputs::hold`]). The next one then
//! starts afresh at every port ([`MidiInputs::play`]): it gets nothing of a message in
//! several parts that began with the one before.

use std::sync::Arc;

use parking_lot::Mutex;

use noctum_desktop_core::{
    config::MidiSettings,
    midi::{InputChanges, InputContext, MidiInputPorts, PortConnectionState},
};
use noctum_desktop_hesper as hesper;
use noctum_desktop_selkie as selkie;
use noctum_desktop_talos as talos;

use crate::instrument::InstrumentKind;

pub struct MidiInputs {
    ports: MidiInputPorts,
    instruments: InstrumentInputs,
    listener: Arc<Mutex<Listener>>,
}

impl MidiInputs {
    /// Opens the inputs of `settings`, for the instrument `selected`. From here on they
    /// play, so the engines have their volume before.
    pub fn open(
        instruments: InstrumentInputs,
        settings: &MidiSettings,
        selected: InstrumentKind,
    ) -> Self {
        let mut inputs = Self {
            ports: MidiInputPorts::new(),
            instruments,
            listener: Arc::new(Mutex::new(Listener {
                kind: Some(selected),
                turn: 0,
            })),
        };
        inputs.follow(settings, selected);
        inputs
    }

    /// From here on no instrument hears anything, except for a message that is on its
    /// way already.
    pub fn hold(&self) {
        self.listener.lock().kind = None;
    }

    /// Has `selected` hear the inputs, which have followed it before ([`Self::follow`]).
    pub fn play(&self, selected: InstrumentKind) {
        let mut listener = self.listener.lock();
        listener.kind = Some(selected);
        listener.turn += 1;
    }

    /// Opens and closes inputs by `settings`, and passes their switches, the clock
    /// mode and which are the own input of a synth on to the open ones. What this
    /// leaves held is for [`crate::instrument::Instrument::midi_inputs_changed`].
    pub fn follow(&mut self, settings: &MidiSettings, selected: InstrumentKind) -> InputChanges {
        self.ports.sync(settings, selected.info().folder, |input| {
            self.instruments.handler(input, self.listener.clone())
        })
    }

    /// Once a frame: closes the inputs that are unplugged and opens those that are
    /// back. Returns the same as [`Self::follow`].
    pub fn tick(&mut self) -> InputChanges {
        self.ports
            .tick(|input| self.instruments.handler(input, self.listener.clone()))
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
    pub hesper: hesper::MidiInput,
    pub selkie: selkie::MidiInput,
    pub talos: talos::MidiInput,
}

impl InstrumentInputs {
    /// What the thread of a port calls with each message. It has a receiver for
    /// every instrument, and gives the message to that of the selected one.
    fn handler(
        &self,
        input: InputContext,
        listener: Arc<Mutex<Listener>>,
    ) -> impl FnMut(u64, &[u8]) + Send + use<> {
        let to_hesper = self.hesper.clone();
        let to_selkie = self.selkie.clone();
        let to_talos = self.talos.clone();
        let mut hesper = to_hesper.receiver();
        let mut selkie = to_selkie.receiver();
        let mut talos = to_talos.receiver();
        let mut numbers = ParameterNumbers::default();
        let mut turn = listener.lock().turn;
        move |timestamp, message| {
            // Not locked for longer: an instrument may wait for the UI thread, which
            // takes what it reports, and that thread locks this too.
            let now = *listener.lock();
            if now.turn != turn {
                turn = now.turn;
                hesper = to_hesper.receiver();
                selkie = to_selkie.receiver();
                talos = to_talos.receiver();
                numbers.forget();
            }
            let whole = numbers.follow(message, now.kind.is_some());
            match now.kind {
                Some(_) if !whole => {}
                Some(InstrumentKind::Hesper) => input.deliver(&mut hesper, timestamp, message),
                Some(InstrumentKind::Selkie) => input.deliver(&mut selkie, timestamp, message),
                Some(InstrumentKind::Talos) => input.deliver(&mut talos, timestamp, message),
                None => {}
            }
        }
    }
}

/// Who hears the inputs.
#[derive(Clone, Copy)]
struct Listener {
    /// `None` during a switch.
    kind: Option<InstrumentKind>,
    /// Another number for each time that an instrument begins to listen.
    turn: u64,
}

/// Knows for which parameter an input sends values. A device names the parameter by
/// NRPN or RPN and then sends values alone, for as long as the same knob turns. An
/// instrument that has not heard the name would take them for another parameter, or
/// for controllers.
#[derive(Default)]
struct ParameterNumbers {
    /// The channels, a bit for each, on which a parameter was ever named.
    named: u16,
    /// Those on which the present instrument heard it.
    heard: u16,
}

impl ParameterNumbers {
    /// Another instrument listens.
    fn forget(&mut self) {
        self.heard = 0;
    }

    /// Returns whether the instrument can know what `message` belongs to. `heard` is
    /// whether it gets this one.
    fn follow(&mut self, message: &[u8], heard: bool) -> bool {
        let &[status, controller, _] = message else {
            return true;
        };
        if status & 0xf0 != 0xb0 {
            return true;
        }
        let channel = 1 << (status & 0x0f);
        match controller {
            // The name comes in two halves, of which this is the upper.
            99 | 101 => {
                self.named |= channel;
                if heard {
                    self.heard |= channel;
                }
                true
            }
            // The value, in two halves too, or a step up or down.
            6 | 38 | 96 | 97 => self.named & channel == 0 || self.heard & channel != 0,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, thread::sleep, time::Duration};

    use noctum_desktop_core::{
        config::{DesktopSettings, MidiSettings, SettingsFile},
        host::HostState,
        midi::{CutOff, InputChanges, Player, offline::OfflinePorts},
    };
    use noctum_desktop_hesper::{self as hesper, Hesper, SynthBridge};
    use noctum_desktop_selkie::{self as selkie, Selkie};
    use noctum_desktop_talos::{self as talos, Talos};

    use crate::{
        instrument::InstrumentKind,
        midi::{InstrumentInputs, MidiInputs, ParameterNumbers},
    };

    const SELECTED: InstrumentKind = InstrumentKind::Hesper;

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

    #[test]
    fn values_whose_parameter_another_instrument_heard_do_not_count() {
        let mut numbers = ParameterNumbers::default();
        // A controller like any other, of a device without NRPN.
        assert!(numbers.follow(&[0xb0, 6, 1], true));
        for (message, whole) in [
            ([0xb0, 99, 0], true),
            ([0xb0, 98, 20], true),
            ([0xb0, 6, 1], true),
            ([0xb0, 38, 5], true),
        ] {
            assert_eq!(numbers.follow(&message, true), whole, "{message:?}");
        }
        numbers.forget();
        for (message, heard, whole) in [
            ([0xb0, 6, 1], true, false),
            ([0xb0, 96, 0], true, false),
            // Half a name, and one that came while nobody listened.
            ([0xb0, 98, 20], true, true),
            ([0xb0, 38, 5], true, false),
            ([0xb0, 99, 1], false, true),
            ([0xb0, 6, 1], true, false),
            // Notes, other controllers and other channels go on.
            ([0x90, 6, 100], true, true),
            ([0xb0, 74, 1], true, true),
            ([0xb1, 6, 1], true, true),
            ([0xb0, 101, 0], true, true),
            ([0xb0, 6, 1], true, true),
        ] {
            assert_eq!(numbers.follow(&message, heard), whole, "{message:?}");
        }
    }

    fn instruments() -> InstrumentInputs {
        let dir = tempfile::tempdir().unwrap();
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        let host = HostState::new(desktop);
        let config = hesper::load_config(dir.path()).unwrap();
        let hesper = Hesper::new(SynthBridge::new(), config, &host);
        let config = selkie::load_config(dir.path()).unwrap();
        let selkie = Selkie::new(selkie::EngineBridge::new(), config, &host);
        let config = talos::load_config(dir.path()).unwrap();
        let talos = Talos::new(talos::EngineBridge::new(), config, &host);
        InstrumentInputs {
            hesper: hesper.midi_input(),
            selkie: selkie.midi_input(),
            talos: talos.midi_input(),
        }
    }
}
