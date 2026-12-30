//! What a computer needs besides [`Client`]: a MIDI port by its name, a backup
//! of a device's programs as files, and words for what goes wrong.

use std::{
    format, fs,
    path::Path,
    string::{String, ToString},
    sync::mpsc,
    time::Duration,
    vec,
    vec::Vec,
};

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::{
    format::{Capabilities, instrument},
    link::{Client, Code, Failure, Place, Port},
};

/// Part of the name of the port of every Noctum device.
pub const PORT_NAME: &str = "Noctum";

pub struct MidiPort {
    output: MidiOutputConnection,
    messages: mpsc::Receiver<Vec<u8>>,
    _input: MidiInputConnection<Vec<u8>>,
}

impl MidiPort {
    /// The first port in and out with `name` in its name.
    pub fn open(name: &str) -> Result<Self, String> {
        let failed = |error: &dyn core::fmt::Display| format!("MIDI could not be opened: {error}");
        let mut input = MidiInput::new("noctum-link").map_err(|e| failed(&e))?;
        input.ignore(Ignore::None);
        let output = MidiOutput::new("noctum-link").map_err(|e| failed(&e))?;
        let missing = || format!("no MIDI port with `{name}` in its name");
        let from = input
            .ports()
            .into_iter()
            .find(|port| input.port_name(port).is_ok_and(|n| n.contains(name)))
            .ok_or_else(missing)?;
        let to = output
            .ports()
            .into_iter()
            .find(|port| output.port_name(port).is_ok_and(|n| n.contains(name)))
            .ok_or_else(missing)?;
        let (sender, messages) = mpsc::channel();
        // A long message may come in pieces.
        let connection = input
            .connect(
                &from,
                "noctum-link",
                move |_, bytes, pending: &mut Vec<u8>| {
                    for &byte in bytes {
                        match byte {
                            0xF0 => *pending = vec![byte],
                            0xF8.. => {}
                            _ if pending.is_empty() => {}
                            0xF7 => {
                                pending.push(byte);
                                let _ = sender.send(core::mem::take(pending));
                            }
                            0x80.. => pending.clear(),
                            _ => pending.push(byte),
                        }
                    }
                },
                Vec::new(),
            )
            .map_err(|e| failed(&e))?;
        Ok(Self {
            output: output.connect(&to, "noctum-link").map_err(|e| failed(&e))?,
            messages,
            _input: connection,
        })
    }
}

impl Port for MidiPort {
    fn send(&mut self, message: &[u8]) {
        // What is lost here is missed by the transfer and sent again.
        let _ = self.output.send(message);
    }

    fn receive(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        self.messages.recv_timeout(timeout).ok()
    }
}

/// Saves every stored program that is not the factory's, and says how many.
/// One file each: `<instrument>/<bank>-<program>.nctm`, both from 1.
pub fn backup(
    client: &mut Client<impl Port>,
    capabilities: &Capabilities,
    directory: &Path,
) -> Result<usize, String> {
    let mut count = 0;
    for one in &capabilities.r#instruments {
        let id = one.r#id as u8;
        let folder = directory.join(instrument_folder(one.r#id));
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        for bank in one.r#factory_banks as u8..one.r#banks as u8 {
            let slots = client.list(id, bank).map_err(describe)?;
            for (slot, (name, empty)) in slots.into_iter().enumerate() {
                if empty {
                    continue;
                }
                let place = Place::Stored {
                    bank,
                    slot: slot as u8,
                };
                let program = client
                    .request(id, place)
                    .map_err(|failure| format!("{name}: {}", describe(failure)))?;
                let file = folder.join(format!("{}-{:03}.nctm", bank + 1, slot + 1));
                fs::write(file, program).map_err(|e| e.to_string())?;
                count += 1;
            }
        }
    }
    Ok(count)
}

/// Sends the programs of a backup to their slots, and says how many.
pub fn restore(client: &mut Client<impl Port>, directory: &Path) -> Result<usize, String> {
    let files = backup_files(directory).map_err(|e| e.to_string())?;
    if files.is_empty() {
        return Err("no backup in that folder".to_string());
    }
    for (id, place, file) in &files {
        let program = fs::read(file).map_err(|e| e.to_string())?;
        client
            .put(*id, *place, &program)
            .map_err(|failure| format!("{}: {}", file.display(), describe(failure)))?;
    }
    Ok(files.len())
}

pub fn describe(failure: Failure) -> String {
    match failure {
        Failure::Silent => "the device does not answer",
        Failure::Confused => "the device's answer makes no sense",
        Failure::Refused(Code::BadCrc) => "the program arrived damaged",
        Failure::Refused(Code::Unsupported) => "the device cannot play this",
        Failure::Refused(Code::ReadOnly) => "that program is read-only",
        Failure::Refused(Code::NoRoom) => "the device could not store it",
        Failure::Refused(Code::Busy) => "the device is busy; is that instrument the one playing?",
        Failure::Refused(Code::NotFound) => "no such program",
        Failure::Refused(Code::Ok) => "unexpected answer",
    }
    .to_string()
}

/// The programs of a backup: their instrument, slot and file.
fn backup_files(directory: &Path) -> std::io::Result<Vec<(u8, Place, std::path::PathBuf)>> {
    let mut files = Vec::new();
    for id in [instrument::HESPER, instrument::SELKIE] {
        let folder = directory.join(instrument_folder(id));
        if !folder.is_dir() {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let place = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.split_once('-'))
                .and_then(|(bank, slot)| Place::from_one(bank, slot));
            if let Some(place) = place
                && path.extension().is_some_and(|e| e == "nctm")
            {
                files.push((id as u8, place, path));
            }
        }
    }
    files.sort_by(|a, b| a.2.cmp(&b.2));
    Ok(files)
}

pub fn instrument_folder(id: u32) -> &'static str {
    match id {
        instrument::HESPER => "hesper",
        instrument::SELKIE => "selkie",
        instrument::TALOS => "talos",
        _ => "unknown",
    }
}
