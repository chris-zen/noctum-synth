//! Selkie's MIDI on the Mini. What the messages mean is
//! [`noctum_selkie::midi`]'s, with its default map of controllers to knobs, as
//! in the desktop app; Bank Select and Program Change pick a program.

use noctum_core::{ControlMessage, midi::nrpn::NrpnDecoder};
use noctum_selkie::midi::{decode, decode_nrpn, default_knob, realtime};

use crate::selkie::{Command, Programs};

const BANK_SELECT: u8 = 0;
const BANK_SELECT_FINE: u8 = 32;

/// Turns the messages of the channel listened to, and the clock, into commands.
pub struct Reader {
    programs: Programs,
    bank: u8,
    bank_fine: u8,
    nrpn: NrpnDecoder,
}

impl Reader {
    pub fn new(programs: Programs) -> Self {
        Self {
            programs,
            bank: 0,
            bank_fine: 0,
            nrpn: NrpnDecoder::default(),
        }
    }

    /// Passes what `message`, one whole MIDI message, asks for to `emit`.
    pub fn read(&mut self, message: &[u8], now_micros: u64, mut emit: impl FnMut(Command)) {
        if let Some(event) = realtime(message, now_micros) {
            emit(Command::Control(ControlMessage::MidiRealtime(event)));
            return;
        }
        match *message {
            [status, number] if status & 0xf0 == 0xc0 => self.program_change(number, emit),
            [status, BANK_SELECT, bank] if status & 0xf0 == 0xb0 => {
                self.bank = bank;
                self.bank_fine = 0;
            }
            [status, BANK_SELECT_FINE, bank] if status & 0xf0 == 0xb0 => self.bank_fine = bank,
            _ => {
                let set = |message| emit(Command::Control(message));
                if !decode_nrpn(&mut self.nrpn, message, set) {
                    decode(message, default_knob, |message| {
                        emit(Command::Control(message));
                    });
                }
            }
        }
    }

    /// An empty slot, or one that cannot be read, changes nothing.
    fn program_change(&self, program: u8, mut emit: impl FnMut(Command)) {
        // Bank 1 is controller 0 at 1 to some senders and controller 32 at 1 to
        // others.
        let bank = if self.bank != 0 {
            self.bank
        } else {
            self.bank_fine
        };
        match self.programs.load(bank, program) {
            Ok(contents) => {
                eprintln!(
                    "noctum: Program Change: Selkie bank {} program {}",
                    u16::from(bank) + 1,
                    u16::from(program) + 1
                );
                emit(Command::Program {
                    bank,
                    program,
                    contents,
                });
            }
            Err(error) => eprintln!(
                "noctum: cannot load Selkie bank {} program {}: {error}",
                u16::from(bank) + 1,
                u16::from(program) + 1
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::midi::clock::MidiRealtimeEvent;
    use noctum_selkie::FACTORY_PATCHES;

    use super::*;
    use crate::selkie::programs::tests::directory;

    #[test]
    fn bank_select_and_program_change_pick_a_program() {
        let mut reader = Reader::new(Programs::open(directory("midi")));
        let mut picked = |message: &[u8]| {
            let mut commands = Vec::new();
            reader.read(message, 0, |command| commands.push(command));
            commands.pop().map(|command| match command {
                Command::Program {
                    bank,
                    program,
                    contents,
                } => (bank, program, contents.patch),
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(picked(&[0xc3, 7]), Some((0, 7, FACTORY_PATCHES[7].patch)));
        assert_eq!(picked(&[0xc3, 127]), None, "there is none");
        assert_eq!(picked(&[0xb3, 32, 1]), None);
        assert_eq!(picked(&[0xc3, 7]), None, "the user slot is empty");
        assert_eq!(picked(&[0xb3, 0, 0]), None);
        assert_eq!(picked(&[0xc3, 7]), Some((0, 7, FACTORY_PATCHES[7].patch)));
    }

    #[test]
    fn notes_controllers_and_the_clock_are_selkies_mapping() {
        let mut reader = Reader::new(Programs::open(directory("midi")));
        let mut commands = Vec::new();
        for message in [&[0x90, 48, 127][..], &[0xb0, 70, 127], &[0xf8]] {
            reader.read(message, 9, |command| commands.push(command));
        }
        assert_eq!(
            commands[0],
            Command::Control(ControlMessage::NoteOn {
                note: 48,
                velocity: 1.0
            })
        );
        assert!(matches!(
            commands[1],
            Command::Control(ControlMessage::SetParam { .. })
        ));
        assert_eq!(
            commands[2],
            Command::Control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: 9
                }
            ))
        );
    }
}
