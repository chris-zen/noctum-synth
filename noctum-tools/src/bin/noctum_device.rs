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
};

use clap::{Parser, Subcommand, ValueEnum};
use noctum_protocol::{
    format::{Capabilities, instrument},
    link::{
        Client, Place,
        file::{from_syx, to_syx},
        host::{self, MidiPort, PORT_NAME, describe, instrument_folder},
    },
};

type Error = Box<dyn std::error::Error>;

#[derive(Parser)]
#[command(about = "Read and write the programs of a Noctum device over MIDI")]
struct Args {
    /// Part of the MIDI port's name.
    #[arg(long, default_value = PORT_NAME)]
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
    text.split_once(':')
        .and_then(|(bank, slot)| Place::from_one(bank, slot))
        .ok_or_else(|| "expected `edit` or `bank:program`, both from 1".to_string())
}

fn main() {
    if let Err(error) = run(Args::parse()) {
        eprintln!("noctum_device: {error}");
        std::process::exit(1);
    }
}

fn run(args: Args) -> Result<(), Error> {
    let mut client = Client::new(MidiPort::open(&args.port)?);
    let capabilities = client.hello().map_err(describe)?;
    match args.command {
        Action::Info => info(&capabilities),
        Action::Select { instrument } => client.select(instrument.id()).map_err(describe)?,
        Action::List { instrument, bank } => {
            let bank = bank.checked_sub(1).ok_or("banks count from 1")?;
            let slots = client.list(instrument.id(), bank).map_err(describe)?;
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
            let program = client.request(instrument.id(), from).map_err(describe)?;
            let bytes = if is_syx(&file) {
                to_syx(instrument.id(), from, &program)
            } else {
                program
            };
            fs::write(file, bytes)?;
        }
        Action::Send { file, to } => {
            let (instrument, program) = read(&file)?;
            client.put(instrument, to, &program).map_err(describe)?;
        }
        Action::Store { instrument, to } => {
            let (bank, slot) = stored(to)?;
            client
                .store(instrument.id(), bank, slot)
                .map_err(describe)?;
        }
        Action::Delete { instrument, at } => {
            let (bank, slot) = stored(at)?;
            client
                .delete(instrument.id(), bank, slot)
                .map_err(describe)?;
        }
        Action::Backup { directory } => {
            let count = host::backup(&mut client, &capabilities, &directory)?;
            println!("{count} programs saved in {}", directory.display());
        }
        Action::Restore { directory } => {
            let count = host::restore(&mut client, &directory)?;
            println!("{count} programs restored");
        }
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
            instrument_folder(one.r#id),
            one.r#banks,
            one.r#slots,
            one.r#revision
        );
    }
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
