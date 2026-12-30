//! Reads and writes the programs of a Noctum device over MIDI.
//!
//! ```text
//! noctum_device info
//! noctum_device list hesper 1
//! noctum_device get hesper edit lead.nctm
//! noctum_device send lead.nctm 2:17
//! noctum_device backup mini-backup
//! noctum_device restore mini-backup
//! ```

use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

use clap::{Parser, Subcommand, ValueEnum};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use noctum_protocol::{
    format::{Capabilities, instrument},
    link::{
        Client, Place, Port,
        file::{from_syx, to_syx},
    },
};

type Error = Box<dyn std::error::Error>;

#[derive(Parser)]
#[command(about = "Read and write the programs of a Noctum device over MIDI")]
struct Args {
    /// Part of the MIDI port's name.
    #[arg(long, default_value = "Noctum")]
    port: String,
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// What the device is and holds.
    Info,
    /// Makes an instrument the one that plays.
    Select { instrument: Instrument },
    /// The programs of a bank, from 1.
    List { instrument: Instrument, bank: u8 },
    /// Saves a program to a file: `.nctm`, or `.syx`.
    Get {
        instrument: Instrument,
        /// `edit` for the sound that plays, or `bank:program` from 1.
        #[arg(value_parser = place)]
        from: Place,
        file: PathBuf,
    },
    /// Sends a program from a file.
    Send {
        file: PathBuf,
        /// `edit`, or `bank:program` from 1.
        #[arg(value_parser = place, default_value = "edit")]
        to: Place,
    },
    /// Keeps the sound that plays as a program.
    Store {
        instrument: Instrument,
        #[arg(value_parser = place)]
        to: Place,
    },
    /// Empties a program's slot.
    Delete {
        instrument: Instrument,
        #[arg(value_parser = place)]
        at: Place,
    },
    /// Saves every stored program that is not the factory's.
    Backup { directory: PathBuf },
    /// Sends the programs of a backup to their slots.
    Restore { directory: PathBuf },
}

#[derive(Clone, Copy, ValueEnum)]
enum Instrument {
    Hesper,
    Selkie,
}

impl Instrument {
    fn id(self) -> u8 {
        let id = match self {
            Self::Hesper => instrument::HESPER,
            Self::Selkie => instrument::SELKIE,
        };
        id as u8
    }
}

fn place(text: &str) -> Result<Place, String> {
    if text == "edit" {
        return Ok(Place::EditBuffer);
    }
    let from_one = |part: &str| part.parse::<u8>().ok()?.checked_sub(1);
    text.split_once(':')
        .and_then(|(bank, slot)| {
            Some(Place::Stored {
                bank: from_one(bank)?,
                slot: from_one(slot)?,
            })
        })
        .ok_or_else(|| "expected `edit` or `bank:program`, both from 1".to_string())
}

struct Midi {
    output: MidiOutputConnection,
    messages: mpsc::Receiver<Vec<u8>>,
    _input: MidiInputConnection<Vec<u8>>,
}

impl Midi {
    fn open(name: &str) -> Result<Self, Error> {
        let mut input = MidiInput::new("noctum_device")?;
        input.ignore(Ignore::None);
        let output = MidiOutput::new("noctum_device")?;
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
        let connection = input.connect(
            &from,
            "noctum_device",
            move |_, bytes, pending: &mut Vec<u8>| {
                for &byte in bytes {
                    match byte {
                        0xF0 => *pending = vec![byte],
                        0xF8.. => {}
                        _ if pending.is_empty() => {}
                        0xF7 => {
                            pending.push(byte);
                            let _ = sender.send(std::mem::take(pending));
                        }
                        0x80.. => pending.clear(),
                        _ => pending.push(byte),
                    }
                }
            },
            Vec::new(),
        )?;
        Ok(Self {
            output: output.connect(&to, "noctum_device")?,
            messages,
            _input: connection,
        })
    }
}

impl Port for Midi {
    fn send(&mut self, message: &[u8]) {
        // What is lost here is missed by the transfer and sent again.
        if let Err(error) = self.output.send(message) {
            eprintln!("could not send over MIDI: {error}");
        }
    }

    fn receive(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        self.messages.recv_timeout(timeout).ok()
    }
}

fn main() {
    if let Err(error) = run(Args::parse()) {
        eprintln!("noctum_device: {error}");
        std::process::exit(1);
    }
}

fn run(args: Args) -> Result<(), Error> {
    let mut client = Client::new(Midi::open(&args.port)?);
    let capabilities = client.hello().map_err(failed)?;
    match args.command {
        Action::Info => info(&capabilities),
        Action::Select { instrument } => client.select(instrument.id()).map_err(failed)?,
        Action::List { instrument, bank } => {
            let bank = bank.checked_sub(1).ok_or("banks count from 1")?;
            let slots = client.list(instrument.id(), bank).map_err(failed)?;
            for (slot, (name, empty)) in slots.iter().enumerate() {
                if !empty {
                    println!("{:3}  {name}", slot + 1);
                }
            }
        }
        Action::Get {
            instrument,
            from,
            file,
        } => {
            let program = client.request(instrument.id(), from).map_err(failed)?;
            let bytes = if is_syx(&file) {
                to_syx(instrument.id(), from, &program)
            } else {
                program
            };
            fs::write(file, bytes)?;
        }
        Action::Send { file, to } => {
            let (instrument, program) = read(&file)?;
            client.put(instrument, to, &program).map_err(failed)?;
        }
        Action::Store { instrument, to } => {
            let (bank, slot) = stored(to)?;
            client.store(instrument.id(), bank, slot).map_err(failed)?;
        }
        Action::Delete { instrument, at } => {
            let (bank, slot) = stored(at)?;
            client.delete(instrument.id(), bank, slot).map_err(failed)?;
        }
        Action::Backup { directory } => backup(&mut client, &capabilities, &directory)?,
        Action::Restore { directory } => restore(&mut client, &directory)?,
    }
    Ok(())
}

fn info(capabilities: &Capabilities) {
    println!(
        "{}, protocol {}",
        capabilities.r#name.as_str(),
        capabilities.r#protocol
    );
    for one in &capabilities.r#instruments {
        let playing = if one.r#id == capabilities.r#selected {
            ", playing"
        } else {
            ""
        };
        println!(
            "  {}: {} banks of {}, revision {}{playing}",
            name_of(one.r#id),
            one.r#banks,
            one.r#slots,
            one.r#revision
        );
    }
}

fn backup(
    client: &mut Client<Midi>,
    capabilities: &Capabilities,
    directory: &Path,
) -> Result<(), Error> {
    let mut count = 0;
    for one in &capabilities.r#instruments {
        let id = one.r#id as u8;
        let folder = directory.join(name_of(one.r#id));
        fs::create_dir_all(&folder)?;
        for bank in one.r#factory_banks as u8..one.r#banks as u8 {
            let slots = client.list(id, bank).map_err(failed)?;
            for (slot, (name, empty)) in slots.into_iter().enumerate() {
                if empty {
                    continue;
                }
                let place = Place::Stored {
                    bank,
                    slot: slot as u8,
                };
                let file = folder.join(format!("{}-{:03}.nctm", bank + 1, slot + 1));
                match client.request(id, place) {
                    Ok(program) => {
                        fs::write(file, program)?;
                        count += 1;
                    }
                    Err(failure) => {
                        return Err(format!("{}: {}", name, failed(failure)).into());
                    }
                }
            }
        }
    }
    println!("{count} programs saved in {}", directory.display());
    Ok(())
}

fn restore(client: &mut Client<Midi>, directory: &Path) -> Result<(), Error> {
    let mut count = 0;
    for one in [Instrument::Hesper, Instrument::Selkie] {
        let folder = directory.join(name_of(one.id().into()));
        if !folder.is_dir() {
            continue;
        }
        let mut files = fs::read_dir(folder)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<Result<Vec<_>, _>>()?;
        files.sort();
        for file in files {
            let Some(to) = file
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| place(&stem.replace('-', ":")).ok())
            else {
                continue;
            };
            client
                .put(one.id(), to, &fs::read(&file)?)
                .map_err(|failure| format!("{}: {}", file.display(), failed(failure)))?;
            count += 1;
        }
    }
    println!("{count} programs restored");
    Ok(())
}

/// The instrument and the program of a `.nctm` or `.syx` file.
fn read(file: &Path) -> Result<(u8, Vec<u8>), Error> {
    let bytes = fs::read(file)?;
    if is_syx(file) {
        let (instrument, _, program) = from_syx(&bytes).ok_or("not a whole Noctum program")?;
        return Ok((instrument, program));
    }
    let instrument = noctum_protocol::format::instrument_of(&bytes)
        .map_err(|error| format!("not a Noctum program: {error:?}"))?;
    Ok((instrument as u8, bytes))
}

fn stored(place: Place) -> Result<(u8, u8), Error> {
    match place {
        Place::Stored { bank, slot } => Ok((bank, slot)),
        Place::EditBuffer => Err("expected `bank:program`".into()),
    }
}

fn is_syx(file: &Path) -> bool {
    file.extension().is_some_and(|e| e == "syx")
}

fn name_of(id: u32) -> &'static str {
    match id {
        instrument::HESPER => "hesper",
        instrument::SELKIE => "selkie",
        instrument::TALOS => "talos",
        _ => "unknown",
    }
}

fn failed(failure: noctum_protocol::link::Failure) -> Error {
    use noctum_protocol::link::{Code, Failure};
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
    .into()
}
