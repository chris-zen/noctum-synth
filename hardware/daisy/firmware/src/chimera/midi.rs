//! USB MIDI for Chimera: what comes in goes to the audio task's queue.
//!
//! Every channel is listened to. What the messages mean is
//! [`synth_chimera::midi`]'s, as in the desktop app, with its default map of
//! controllers to knobs. Bank Select and Program Change pick a program, and a
//! SysEx message of the firmware's own stores the sound ([`slot_to_store`]).

use synth_chimera::midi::{MAX_DECODED, decode, default_knob, realtime};
use synth_core::ControlMessage;

use crate::chimera::{
    program::{Program, Programs},
    queue::{Event, EventQueue},
};

/// Room for one MIDI message, whatever it is.
const EVENT_ROOM: usize = MAX_DECODED;

const BANK_SELECT: u8 = 0;
const BANK_SELECT_FINE: u8 = 32;

/// Turns MIDI messages into events.
#[derive(Default)]
pub struct MidiReader {
    bank: u8,
    bank_fine: u8,
}

impl MidiReader {
    /// Passes what `message` asks for to `emit`: at most [`EVENT_ROOM`] events.
    pub fn read(&mut self, message: &[u8], now_micros: u64, mut emit: impl FnMut(Event)) {
        if let Some(event) = realtime(message, now_micros) {
            emit(Event::Control(ControlMessage::MidiRealtime(event)));
            return;
        }
        match *message {
            [status, number] if status & 0xf0 == 0xc0 => {
                if let Some(program) = Program::from_bank(self.selected_bank(), number) {
                    emit(Event::Program(program));
                }
            }
            [status, BANK_SELECT, bank] if status & 0xf0 == 0xb0 => {
                self.bank = bank;
                self.bank_fine = 0;
            }
            [status, BANK_SELECT_FINE, bank] if status & 0xf0 == 0xb0 => self.bank_fine = bank,
            _ => decode(message, default_knob, |message| {
                emit(Event::Control(message));
            }),
        }
    }

    /// Bank 1 is controller 0 at 1 to some senders and controller 32 at 1 to
    /// others.
    const fn selected_bank(&self) -> u8 {
        if self.bank != 0 {
            self.bank
        } else {
            self.bank_fine
        }
    }
}

/// The user slot that a SysEx message asks to store the sound in:
/// `F0 7D 43 48 01 slot F7`. `7D` is the maker's number that is free for one's
/// own use, `43 48` is "CH".
pub const fn slot_to_store(sysex: &[u8]) -> Option<u8> {
    match *sysex {
        [0xf0, 0x7d, b'C', b'H', 0x01, slot @ 0..=127, 0xf7] => Some(slot),
        _ => None,
    }
}

/// Whether a USB-MIDI event packet can be taken without loss. Only the end of a
/// SysEx message, which may ask for a save, waits until one more can be: saves
/// take long, and a release or a clock tick may be behind them.
pub fn has_room(packet: &[u8; 4], events: &EventQueue, programs: &Programs<'_>) -> bool {
    let ends_sysex = matches!(*packet, [0x05..=0x07, ..] | [0x0f, 0xf7, ..]);
    events.free() >= EVENT_ROOM && (!ends_sysex || programs.can_save())
}

#[cfg(target_arch = "arm")]
pub use usb::{ChimeraMidiHandler, spawn};

#[cfg(target_arch = "arm")]
mod usb {
    use embassy_daisy::usb::{
        UsbResources,
        midi::{MessageHandler, MidiEventPacket},
    };
    use embassy_executor::{InterruptExecutor, SendSpawner, SpawnError};
    use embassy_stm32::interrupt;
    use embassy_time::Instant;

    use synth_prophet_rev2_panel::UiStatus;

    use crate::{
        chimera::{
            midi::{MidiReader, has_room, slot_to_store},
            program::Programs,
            queue::{Event, EventQueue},
        },
        indicator,
        midi::{self, UsbIdentity},
        usb_audio::UsbAudioBuffer,
    };

    /// Apart from the Rev2 firmware's, since a computer remembers the name of a
    /// product. For development only, as that one.
    struct ChimeraIdentity;

    impl UsbIdentity for ChimeraIdentity {
        const PRODUCT_ID: u16 = 0xcaff;
        const PRODUCT: &'static str = "Chimera (development)";
    }

    static EXECUTOR: InterruptExecutor = InterruptExecutor::new();

    /// Starts the USB device, which has MIDI and audio.
    pub fn spawn(
        resources: UsbResources,
        events: &'static EventQueue,
        programs: &'static Programs<'static>,
        indicator: indicator::Sender<'static>,
        audio: &'static UsbAudioBuffer,
        status: &'static UiStatus,
    ) -> Result<SendSpawner, SpawnError> {
        let spawner = EXECUTOR.start(interrupt::I2C3_ER);
        spawner.spawn(run_task(
            resources, events, programs, indicator, audio, status,
        )?);
        Ok(spawner)
    }

    #[embassy_executor::task]
    async fn run_task(
        resources: UsbResources,
        events: &'static EventQueue,
        programs: &'static Programs<'static>,
        indicator: indicator::Sender<'static>,
        audio: &'static UsbAudioBuffer,
        status: &'static UiStatus,
    ) -> ! {
        let handler = ChimeraMidiHandler::new(events, programs, indicator);
        let room = |packet: &MidiEventPacket| has_room(packet.as_bytes(), events, programs);
        midi::run::<ChimeraIdentity, _>(resources, handler, room, audio, status).await
    }

    pub struct ChimeraMidiHandler {
        events: &'static EventQueue,
        programs: &'static Programs<'static>,
        indicator: indicator::Sender<'static>,
        reader: MidiReader,
    }

    impl ChimeraMidiHandler {
        pub fn new(
            events: &'static EventQueue,
            programs: &'static Programs<'static>,
            indicator: indicator::Sender<'static>,
        ) -> Self {
            Self {
                events,
                programs,
                indicator,
                reader: MidiReader::default(),
            }
        }
    }

    impl MessageHandler for ChimeraMidiHandler {
        fn handle_message(&mut self, _cable: u8, message: &[u8]) {
            self.indicator.notify_midi();
            let now = Instant::now().as_micros();
            self.reader.read(message, now, |event| {
                self.events.send(event);
            });
        }

        fn handle_sysex(&mut self, _cable: u8, message: &[u8]) {
            self.indicator.notify_midi();
            if let Some(slot) = slot_to_store(message)
                && !self
                    .programs
                    .ask_for_save(|| self.events.send(Event::Save(slot)))
            {
                defmt::warn!("no room to save user patch {}", slot);
            }
        }

        fn disconnected(&mut self) {
            self.events.send(Event::LetGo);
        }
    }

    // I2C3 is not used by the Daisy BSP; its error vector runs this executor,
    // below the audio task. The Rev2 firmware's are I2C4's.
    #[allow(non_snake_case)]
    #[unsafe(no_mangle)]
    unsafe extern "C" fn I2C3_ER() {
        unsafe { EXECUTOR.on_interrupt() }
    }
}

#[cfg(test)]
mod tests {
    use std::{boxed::Box, vec::Vec};

    use synth_chimera::midi::RESET;
    use synth_core::midi::clock::MidiRealtimeEvent;

    use crate::chimera::storage::SLOTS;

    use super::*;

    #[test]
    fn program_changes_and_the_clock_are_the_firmwares_own() {
        assert_eq!(events(&[0xc5, 9]), [Event::Program(Program::Factory(9))]);
        assert_eq!(
            events(&[0xf8]),
            [Event::Control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: 42
                }
            ))]
        );
    }

    #[test]
    fn the_rest_is_as_in_the_desktop_app() {
        assert_eq!(
            events(&[0x83, 60, 0]),
            [Event::Control(ControlMessage::NoteOff { note: 60 })]
        );
        assert_eq!(events(&[0xb0, 121, 0]), RESET.map(Event::Control));
    }

    #[test]
    fn bank_select_picks_the_bank_of_the_program_changes_after_it() {
        let mut reader = MidiReader::default();
        let mut program_after = |selects: &[[u8; 3]]| {
            let mut events = Vec::new();
            for select in selects {
                reader.read(select, 0, |event| events.push(event));
            }
            assert_eq!(events, []);
            reader.read(&[0xc0, 5], 0, |event| events.push(event));
            events.pop()
        };
        let factory = Some(Event::Program(Program::Factory(5)));
        let user = Some(Event::Program(Program::User(5)));
        assert_eq!(program_after(&[]), factory);
        assert_eq!(program_after(&[[0xb0, 0, 1]]), user);
        assert_eq!(program_after(&[]), user);
        assert_eq!(program_after(&[[0xb0, 0, 0], [0xb0, 32, 0]]), factory);
        assert_eq!(program_after(&[[0xb0, 0, 0], [0xb0, 32, 1]]), user);
        assert_eq!(program_after(&[[0xb0, 0, 0]]), factory);
        assert_eq!(program_after(&[[0xb0, 0, 1], [0xb0, 32, 0]]), user);
        // There is none.
        assert_eq!(program_after(&[[0xb0, 0, 2]]), None);
    }

    #[test]
    fn only_the_whole_sysex_message_stores() {
        let message = [0xf0, 0x7d, 0x43, 0x48, 0x01, 9, 0xf7];
        assert_eq!(slot_to_store(&message), Some(9));
        for index in 0..message.len() {
            let mut other = message;
            other[index] ^= 0x80;
            assert_eq!(slot_to_store(&other), None);
        }
        assert_eq!(slot_to_store(&message[..6]), None);
        assert_eq!(slot_to_store(&[]), None);
    }

    #[test]
    fn a_release_that_finds_no_room_still_ends_the_note() {
        let queue = EventQueue::new();
        let programs = Programs::new(Box::leak(Box::new([const { None }; SLOTS])));
        let mut reader = MidiReader::default();
        let mut send = |message: &[u8]| {
            reader.read(message, 0, |event| {
                queue.send(event);
            });
        };
        while has_room(&[0x09, 0x90, 60, 100], &queue, &programs) {
            send(&[0x90, 60, 100]);
        }
        send(&[0xb0, 121, 0]);
        send(&[0x80, 60, 0]);
        let events: Vec<Event> = core::iter::from_fn(|| queue.try_receive()).collect();
        assert_eq!(events.last(), Some(&Event::LetGo));
    }

    #[test]
    fn only_another_save_waits_for_the_saves() {
        let queue = EventQueue::new();
        let programs = Programs::new(Box::leak(Box::new([const { None }; SLOTS])));
        let ends_of_sysex = [
            [0x05, 0xf7, 0, 0],
            [0x06, 3, 0xf7, 0],
            [0x07, 1, 3, 0xf7],
            [0x0f, 0xf7, 0, 0],
        ];
        let others = [
            [0x08, 0x80, 60, 0],
            [0x0b, 0xb0, 64, 0],
            [0x0c, 0xc0, 3, 0],
            [0x0f, 0xf8, 0, 0],
            [0x04, 0xf0, 0x7d, 0x43],
        ];
        let has_room = |packet| has_room(packet, &queue, &programs);
        assert!(ends_of_sysex.iter().chain(&others).all(has_room));
        while programs.can_save() {
            programs.ask_for_save(|| true);
        }
        assert!(!ends_of_sysex.iter().any(has_room));
        assert!(others.iter().all(has_room));
        while queue.free() > 0 {
            queue.send(Event::LetGo);
        }
        assert!(!others.iter().any(has_room));
    }

    fn events(message: &[u8]) -> Vec<Event> {
        let mut events = Vec::new();
        MidiReader::default().read(message, 42, |event| events.push(event));
        assert!(events.len() <= EVENT_ROOM);
        events
    }
}
