//! Imported program dumps from external MIDI sources.

use crate::{
    prophet_08,
    prophet_rev2::{self, Patch},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiProgramSource {
    Rev2,
    P08,
}

#[derive(Debug, Clone)]
pub enum ProgramData {
    Rev2(prophet_rev2::midi::ProgramData),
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

    pub fn patch(&self) -> &Patch {
        match self {
            Self::Rev2(program) => &program.patch,
            Self::P08(program) => &program.patch,
        }
    }
}
