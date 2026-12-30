//! The records of a program.
//!
//! ```text
//! "NCTM" · format u8 · object u8
//! records: tag u8 (kind << 3 | 2) · length varint · message
//! the last record: End, with the CRC-32 of all that came before it
//! ```
//!
//! The records of a program are its [`Header`], then for each layer a
//! [`Layer`], its patterns, and after each [`Pattern`](PatternMessage) its
//! [`Row`]s. A reader skips a kind it does not know and says so.

pub(crate) mod crc;
#[allow(warnings, clippy::all)]
#[rustfmt::skip]
mod generated;
mod read;
mod write;

pub use generated::noctum_::{
    Address, AssetRef, Bank, Begin, Capabilities, Changed, Common, Edit, End, Entry, Header, Hello,
    Hesper, Input, InstrumentInfo, Layer, Layer_::Sound, Mod, Mpe, Outcome,
    Pattern as PatternMessage, Progress, Row, Screen, Selkie, Set, Settings, Status, Talos,
    TalosSound, TalosVoice, Watch,
};
pub use read::{Decoder, Omissions, Target, instrument as instrument_of, read};
pub use write::Writer;

/// The first bytes of a program.
pub const MAGIC: [u8; 4] = *b"NCTM";
/// The version of the records. It changes when an older reader would play a
/// program wrong.
pub const FORMAT: u8 = 1;
/// The object that is a program.
pub const PROGRAM: u8 = 1;
/// Bytes of the longest record that a reader takes.
pub const RECORD_BYTES: usize = 2048;

/// Instrument ids.
pub mod instrument {
    pub const HESPER: u32 = 1;
    pub const SELKIE: u32 = 2;
    pub const TALOS: u32 = 3;
}

mod kind {
    pub const HEADER: u8 = 1;
    pub const LAYER: u8 = 2;
    pub const PATTERN: u8 = 3;
    pub const ROW: u8 = 4;
    pub const END: u8 = 15;
}

/// Why a program could not be written or read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Not a program of this format.
    NotAProgram,
    /// A newer format, or a value this build does not have.
    Unsupported,
    /// Made for another instrument.
    Instrument,
    /// Damaged: a record that does not decode, or out of its place.
    Damaged,
    /// The CRC does not match.
    Crc,
    /// It ends before its last record.
    Truncated,
    /// No room to write it, or a record too long for a reader.
    Full,
}

/// Where a written program goes.
pub trait Sink {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Error>;
}

impl<const N: usize> Sink for heapless::Vec<u8, N> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.extend_from_slice(bytes).map_err(|_| Error::Full)
    }
}

#[cfg(feature = "alloc")]
impl Sink for alloc::vec::Vec<u8> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.extend_from_slice(bytes);
        Ok(())
    }
}
