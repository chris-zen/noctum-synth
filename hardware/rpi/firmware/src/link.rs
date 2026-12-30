//! What the Mini does for a host over the link: its programs and the sound
//! that plays, of both instruments.

use std::{io, sync::mpsc, time::Duration};

use noctum::{
    output::{AudioOutput, audio_output},
    oversampling,
    screen::mirror,
    settings::{host, midi},
};
use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget},
    sequencer::PatternBank,
};
use noctum_hesper::instrument::{PARAM_POSITIONS, Program, preset as hesper};
use noctum_hesper_panel::ui::nav::Input;
use noctum_protocol::{
    format::{Capabilities, InstrumentInfo, Settings, Status, instrument as ids},
    link::{Change, Code, Device, Place, device::Setting, diff::Param, screen::Control},
};
use noctum_selkie::{Multi, ParamId, preset as selkie_preset};

use noctum::{
    instrument::{self, InstrumentKind},
    programs::{BANKS, PROGRAMS_PER_BANK, Programs},
    selkie::{self, programs::Loaded as SelkieLoaded},
};

use crate::{AudioCommand, Loaded, UI};

/// As much of `text` as a message's field takes.
fn push(field: &mut impl std::fmt::Write, text: &str) {
    for c in text.chars() {
        if field.write_char(c).is_err() {
            break;
        }
    }
}

/// The panel's input that a host's is.
pub fn input_of(control: Control) -> Input {
    match control {
        Control::Turn(by) => Input::Turn(by),
        Control::Press => Input::Press,
        Control::Release => Input::Release,
        Control::Hold => Input::Hold,
        Control::ValueTurn(encoder, by) => Input::ValueTurn(encoder.into(), by),
        Control::ValuePress(encoder) => Input::ValuePress(encoder.into()),
        Control::ValueRelease(encoder) => Input::ValueRelease(encoder.into()),
        Control::Transport => Input::Transport,
        Control::Shift(down) => Input::Shift(down),
    }
}

/// What the panel changes, on its way to the MIDI thread: the instrument and
/// the change.
pub type Told = (u8, Change);

/// What a command from the panel changes of the edit buffer of `kind`, with
/// the layer `edit_layer` chosen. `None` for what changes nothing of it.
pub fn told(kind: InstrumentKind, command: &ControlMessage, edit_layer: u8) -> Option<Told> {
    let change = match *command {
        ControlMessage::SetParam {
            target,
            param,
            value,
        } => {
            let layer = match target {
                LayerTarget::Edit => edit_layer,
                LayerTarget::Explicit(layer) => layer.0,
            };
            let position = match kind {
                InstrumentKind::Hesper => PARAM_POSITIONS
                    .iter()
                    .position(|id| id.param_index() == param),
                InstrumentKind::Selkie => ParamId::ALL.iter().position(|&id| param == id.into()),
            };
            match position {
                Some(position) => Change::Param(Param {
                    layer,
                    position: position as u32,
                    value,
                }),
                None => Change::Program,
            }
        }
        ControlMessage::SetUnisonChord { .. }
        | ControlMessage::SetModulation { .. }
        | ControlMessage::SetModulationSource { .. }
        | ControlMessage::SetModulationDestination { .. }
        | ControlMessage::SetModulationAmount { .. }
        | ControlMessage::EditPattern { .. }
        | ControlMessage::SetGlobalParam { .. } => Change::Program,
        _ => return None,
    };
    Some((id(kind) as u8, change))
}

/// Longest wait for the audio thread to hand over the sound that plays.
const DUMP: Duration = Duration::from_millis(1500);

pub struct MiniDevice<'a> {
    pub tx: &'a mpsc::SyncSender<AudioCommand>,
    pub programs: &'a Programs,
    pub selkie: &'a selkie::Programs,
    /// The front panel's inputs, on a board that has one.
    pub panel: Option<&'a mpsc::Sender<Input>>,
}

impl MiniDevice<'_> {
    fn send(&self, command: AudioCommand) -> Result<(), Code> {
        self.tx.send(command).map_err(|_| Code::Busy)
    }

    /// The edit buffer is that of the instrument that plays.
    fn playing(instrument: InstrumentKind) -> Result<(), Code> {
        if instrument::selected() == instrument {
            Ok(())
        } else {
            Err(Code::Busy)
        }
    }

    fn hesper(&self, place: Place) -> Result<Program, Code> {
        match place {
            Place::EditBuffer => {
                Self::playing(InstrumentKind::Hesper)?;
                let (reply, dumped) = mpsc::sync_channel(1);
                self.send(AudioCommand::Dump(reply))?;
                dumped.recv_timeout(DUMP).map_err(|_| Code::Busy)
            }
            Place::Stored { bank, slot } => {
                if bank >= BANKS || slot >= PROGRAMS_PER_BANK || self.programs.is_empty(bank, slot)
                {
                    return Err(Code::NotFound);
                }
                self.programs.load(bank, slot).map_err(code)
            }
        }
    }

    fn selkie(&self, place: Place) -> Result<(SelkieLoaded, PatternBank), Code> {
        match place {
            Place::EditBuffer => {
                Self::playing(InstrumentKind::Selkie)?;
                let (reply, dumped) = mpsc::sync_channel(1);
                self.send(AudioCommand::SelkieDump(reply))?;
                dumped.recv_timeout(DUMP).map_err(|_| Code::Busy)
            }
            Place::Stored { bank, slot } => self.selkie.read(bank, slot).map_err(code),
        }
    }

    fn write_hesper(&self, place: Place, bytes: &[u8]) -> Result<(), Code> {
        let mut program = Program::default();
        let omissions = hesper::read(bytes, &mut program.patch, &mut program.patterns)
            .map_err(|_| Code::Unsupported)?;
        if omissions.any() {
            return Err(Code::Unsupported);
        }
        match place {
            Place::EditBuffer => {
                Self::playing(InstrumentKind::Hesper)?;
                self.send(AudioCommand::Patch(Loaded::from(program)))
            }
            Place::Stored { bank, slot } => {
                if bank >= BANKS || slot >= PROGRAMS_PER_BANK {
                    return Err(Code::NotFound);
                }
                let written = self.programs.save_wait(bank, slot, program);
                written.then_some(()).ok_or(Code::NoRoom)
            }
        }
    }

    fn write_selkie(&self, place: Place, bytes: &[u8]) -> Result<(), Code> {
        let (setup, name, omissions) = selkie_preset::read(bytes).map_err(|_| Code::Unsupported)?;
        // The Mini plays one timbre.
        if omissions.any() || setup != Multi::from(setup.layer(0).program.clone()) {
            return Err(Code::Unsupported);
        }
        let program = setup.layer(0).program.clone();
        let contents = SelkieLoaded {
            name: name.as_str().try_into().unwrap_or_default(),
            patch: program.patch,
        };
        match place {
            Place::EditBuffer => {
                Self::playing(InstrumentKind::Selkie)?;
                self.selkie.play(program.patterns);
                self.send(AudioCommand::Selkie(selkie::Command::Edit(contents)))
            }
            Place::Stored { bank, slot } => {
                user_slot(bank, slot)?;
                let written = self.selkie.save_wait(slot, contents, program.patterns);
                written.then_some(()).ok_or(Code::NoRoom)
            }
        }
    }
}

impl Device for MiniDevice<'_> {
    fn capabilities(&mut self) -> Capabilities {
        let mut capabilities = Capabilities::default();
        push(&mut capabilities.r#name, &host::name());
        capabilities.r#selected = id(instrument::selected());
        capabilities.r#screen = self.panel.is_some();
        let mut hesper_info = InstrumentInfo::default();
        hesper_info.r#id = ids::HESPER;
        hesper_info.r#revision = hesper::REVISION;
        hesper_info.r#layers = 2;
        hesper_info.r#banks = BANKS.into();
        hesper_info.r#slots = PROGRAMS_PER_BANK.into();
        let mut selkie_info = InstrumentInfo::default();
        selkie_info.r#id = ids::SELKIE;
        selkie_info.r#revision = selkie_preset::REVISION;
        selkie_info.r#layers = 1;
        selkie_info.r#banks = 2;
        selkie_info.r#slots = selkie::programs::USER_SLOTS.into();
        selkie_info.r#factory_banks = 1;
        for info in [hesper_info, selkie_info] {
            let _ = capabilities.r#instruments.push(info);
        }
        capabilities
    }

    fn read(&mut self, instrument: u8, place: Place) -> Result<Vec<u8>, Code> {
        let mut bytes = Vec::new();
        match kind(instrument)? {
            InstrumentKind::Hesper => {
                let program = self.hesper(place)?;
                hesper::write(&program.patch, &program.patterns, &mut bytes)
            }
            InstrumentKind::Selkie => {
                let (contents, patterns) = self.selkie(place)?;
                let program = noctum_selkie::Program {
                    patch: contents.patch,
                    patterns,
                };
                selkie_preset::write(&Multi::from(program), &contents.name, &mut bytes)
            }
        }
        .map_err(|_| Code::NoRoom)?;
        Ok(bytes)
    }

    fn write(&mut self, instrument: u8, place: Place, program: &[u8]) -> Result<(), Code> {
        match kind(instrument)? {
            InstrumentKind::Hesper => self.write_hesper(place, program),
            InstrumentKind::Selkie => self.write_selkie(place, program),
        }
    }

    fn list(&mut self, instrument: u8, bank: u8) -> Result<Vec<(String, bool)>, Code> {
        match kind(instrument)? {
            InstrumentKind::Hesper if bank < BANKS => Ok((0..PROGRAMS_PER_BANK)
                .map(|slot| {
                    let name = self.programs.name(bank, slot);
                    (name.as_str().to_owned(), self.programs.is_empty(bank, slot))
                })
                .collect()),
            InstrumentKind::Selkie if bank <= selkie::programs::USER_BANK => Ok((0
                ..selkie::programs::USER_SLOTS)
                .map(|slot| {
                    let name = self.selkie.name(bank, slot);
                    let empty = match self.selkie.read(bank, slot) {
                        Err(error) => error.kind() == io::ErrorKind::NotFound,
                        Ok(_) => false,
                    };
                    (name.as_str().to_owned(), empty)
                })
                .collect()),
            _ => Err(Code::NotFound),
        }
    }

    fn store(&mut self, instrument: u8, bank: u8, slot: u8) -> Result<(), Code> {
        let kind = kind(instrument)?;
        Self::playing(kind)?;
        match kind {
            InstrumentKind::Hesper => {
                if bank >= BANKS || slot >= PROGRAMS_PER_BANK {
                    return Err(Code::NotFound);
                }
                self.send(AudioCommand::Save {
                    bank,
                    program: slot,
                })
            }
            InstrumentKind::Selkie => {
                user_slot(bank, slot)?;
                self.send(AudioCommand::Selkie(selkie::Command::Save { slot }))
            }
        }
    }

    fn settings(&mut self) -> Result<Settings, Code> {
        let mut settings = Settings::default();
        settings.r#device = host::device().into();
        push(&mut settings.r#name, &host::name());
        settings.r#channel = midi::selected_channel().map_or(0, |channel| u32::from(channel) + 1);
        settings.r#multi_mode = midi::multi_mode().is_some();
        settings.r#output = u32::from(audio_output() == AudioOutput::Usb);
        settings.r#oversampling = oversampling::index(oversampling::selected()) as u32;
        Ok(settings)
    }

    fn set(&mut self, setting: Setting) -> Result<(), Code> {
        // The screen thread has the settings.
        self.panel.ok_or(Code::Unsupported)?;
        host::ask(setting);
        Ok(())
    }

    fn status(&mut self) -> Result<Status, Code> {
        let mut status = Status::default();
        push(&mut status.r#firmware, env!("CARGO_PKG_VERSION"));
        status.r#load = UI.block_load().into();
        status.r#voices = UI.voices().into();
        status.r#overruns = host::overruns();
        let program = UI.program();
        if let Some((bank, program)) = program.program {
            status.r#bank = u32::from(bank) + 1;
            status.r#program = u32::from(program) + 1;
        }
        push(&mut status.r#error, &host::last_error());
        Ok(status)
    }

    fn input(&mut self, control: Control) -> Result<(), Code> {
        let panel = self.panel.as_ref().ok_or(Code::Unsupported)?;
        panel.send(input_of(control)).map_err(|_| Code::Unsupported)
    }

    fn watch(&mut self, all: bool) -> Result<(), Code> {
        if self.panel.is_none() {
            return Err(Code::Unsupported);
        }
        if all {
            mirror::PICTURE.all_changed();
        }
        Ok(())
    }

    fn edit(&mut self, instrument: u8, param: Param) -> Result<(), Code> {
        let kind = kind(instrument)?;
        Self::playing(kind)?;
        let index = match kind {
            InstrumentKind::Hesper => PARAM_POSITIONS
                .get(param.position as usize)
                .map(|id| id.param_index()),
            InstrumentKind::Selkie => ParamId::ALL
                .get(param.position as usize)
                .map(|&id| id.into()),
        }
        .ok_or(Code::NotFound)?;
        let layers = match kind {
            InstrumentKind::Hesper => 2,
            InstrumentKind::Selkie => 1,
        };
        if param.layer >= layers {
            return Err(Code::NotFound);
        }
        let control = ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerIndex(param.layer)),
            param: index,
            value: param.value,
        };
        // A full queue loses a value rather than holding up the MIDI input.
        let command = match kind {
            InstrumentKind::Hesper => AudioCommand::Control(control),
            InstrumentKind::Selkie => AudioCommand::Selkie(selkie::Command::Control(control)),
        };
        self.tx.try_send(command).map_err(|_| Code::Busy)
    }

    fn select(&mut self, instrument: u8) -> Result<(), Code> {
        instrument::select(kind(instrument)?);
        Ok(())
    }

    fn delete(&mut self, instrument: u8, bank: u8, slot: u8) -> Result<(), Code> {
        match kind(instrument)? {
            InstrumentKind::Hesper => self.programs.delete(bank, slot).map_err(code),
            InstrumentKind::Selkie => {
                user_slot(bank, slot)?;
                self.selkie.delete(slot).map_err(code)
            }
        }
    }
}

pub fn id(kind: InstrumentKind) -> u32 {
    match kind {
        InstrumentKind::Hesper => ids::HESPER,
        InstrumentKind::Selkie => ids::SELKIE,
    }
}

fn kind(instrument: u8) -> Result<InstrumentKind, Code> {
    InstrumentKind::ALL
        .into_iter()
        .find(|&kind| id(kind) == u32::from(instrument))
        .ok_or(Code::Unsupported)
}

/// The factory's programs are read-only.
fn user_slot(bank: u8, slot: u8) -> Result<(), Code> {
    match bank {
        selkie::programs::FACTORY_BANK => Err(Code::ReadOnly),
        selkie::programs::USER_BANK if slot < selkie::programs::USER_SLOTS => Ok(()),
        _ => Err(Code::NotFound),
    }
}

fn code(error: io::Error) -> Code {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::InvalidInput => Code::NotFound,
        io::ErrorKind::InvalidData => Code::Unsupported,
        _ => Code::NoRoom,
    }
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::Program;
    use noctum_protocol::link::Place;

    use super::*;

    #[test]
    fn the_panel_s_knobs_are_told_by_their_place() {
        let param = PARAM_POSITIONS[3];
        let turn = ControlMessage::SetParam {
            target: LayerTarget::Edit,
            param: param.param_index(),
            value: 0.5,
        };
        let told_param = Param {
            layer: 1,
            position: 3,
            value: 0.5,
        };
        assert_eq!(
            told(InstrumentKind::Hesper, &turn, 1),
            Some((1, Change::Param(told_param)))
        );
        let note = ControlMessage::NoteOff { note: 60 };
        assert_eq!(told(InstrumentKind::Hesper, &note, 0), None);
        let amount = ControlMessage::SetModulationAmount {
            target: LayerTarget::Edit,
            slot: 0,
            amount: 0.5,
        };
        assert_eq!(
            told(InstrumentKind::Selkie, &amount, 0),
            Some((2, Change::Program))
        );
    }

    #[test]
    fn stored_programs_of_both_instruments_go_and_come_back() {
        let dir = std::env::temp_dir().join(format!("noctum-link-{}", std::process::id()));
        let (tx, _audio) = mpsc::sync_channel(1);
        let programs = Programs::open(dir.join("hesper"));
        let selkie = selkie::Programs::open(dir.join("selkie"));
        let mut device = MiniDevice {
            tx: &tx,
            programs: &programs,
            selkie: &selkie,
            panel: None,
        };
        let stored = |bank, slot| Place::Stored { bank, slot };

        let mut program = Program::default();
        program.patch.layer_a.name = "Over the link".parse().unwrap_or_default();
        let mut bytes = Vec::new();
        hesper::write(&program.patch, &program.patterns, &mut bytes).unwrap();
        assert_eq!(device.read(1, stored(2, 3)), Err(Code::NotFound));
        assert_eq!(device.write(1, stored(2, 3), &bytes), Ok(()));
        assert_eq!(device.read(1, stored(2, 3)), Ok(bytes.clone()));
        assert_eq!(
            device.list(1, 2).unwrap()[3],
            ("Over the link".into(), false)
        );
        assert_eq!(device.delete(1, 2, 3), Ok(()));
        assert_eq!(device.read(1, stored(2, 3)), Err(Code::NotFound));
        assert_eq!(
            device.write(1, stored(2, 3), &bytes[1..]),
            Err(Code::Unsupported)
        );

        let factory = device.read(2, stored(0, 0)).unwrap();
        assert_eq!(device.write(2, stored(0, 0), &factory), Err(Code::ReadOnly));
        assert_eq!(device.write(2, stored(1, 5), &factory), Ok(()));
        assert_eq!(device.read(2, stored(1, 5)), Ok(factory));
        assert_eq!(device.delete(2, 1, 5), Ok(()));
        assert!(device.list(2, 1).unwrap()[5].1);
        // Another instrument's program.
        let selkies = device.read(2, stored(0, 0)).unwrap();
        assert_eq!(
            device.write(1, stored(0, 0), &selkies),
            Err(Code::Unsupported)
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
