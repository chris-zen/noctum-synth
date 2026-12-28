//! Imported program dumps from external MIDI sources.
//!
//! This is the one file that names both Prophets: it tells a Rev2 program dump
//! from a Prophet '08 one, for hosts that import either.

use crate::{
    instrument::{self, StoredProgram},
    prophet_08,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiProgramSource {
    Rev2,
    P08,
}

#[derive(Debug, Clone)]
pub enum ProgramData {
    Rev2(instrument::midi::ProgramData),
    P08(prophet_08::midi::ProgramData),
}

impl ProgramData {
    pub fn source(&self) -> MidiProgramSource {
        match self {
            Self::Rev2(_) => MidiProgramSource::Rev2,
            Self::P08(_) => MidiProgramSource::P08,
        }
    }

    pub fn bank(&self) -> u8 {
        match self {
            Self::Rev2(program) => program.bank,
            Self::P08(program) => program.bank,
        }
    }

    pub fn program(&self) -> u8 {
        match self {
            Self::Rev2(program) => program.program,
            Self::P08(program) => program.program,
        }
    }

    pub fn into_stored(self) -> StoredProgram {
        match self {
            Self::Rev2(program) => program.stored,
            Self::P08(program) => program.stored,
        }
    }
}
