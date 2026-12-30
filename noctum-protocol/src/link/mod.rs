//! Talking to a device over MIDI SysEx.
//!
//! ```text
//! F0 7D 4E 43  ver  dev  inst  class  type  seq  body…  check  F7
//! ```
//!
//! The body is packed 8 bytes into 7 bits each; `check` is the XOR from `ver`
//! to the end of the body. A program travels in blocks and takes effect only
//! once all of it has arrived and its CRC matches.
//!
//! [`Server`] is a device's end and [`Client`] a host's. Neither does any I/O
//! of its own.

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

mod client;
pub mod device;
pub mod diff;
pub mod file;
#[cfg(feature = "host")]
pub mod host;
pub mod screen;
mod server;
pub mod transfer;

use alloc::vec::Vec;

use micropb::{MessageDecode, MessageEncode, PbEncoder};

pub use client::{Client, Failure, Port, Report};
pub use server::{Change, Device, Place, Server};

pub const PROTOCOL: u8 = 1;
/// Device number that every device answers.
pub const ANY_DEVICE: u8 = 127;
/// Body bytes that every receiver takes; a longer limit is announced.
pub const DEFAULT_BODY: usize = 128;
/// The longest body that this code takes.
pub const MAX_BODY: usize = 512;
const HEAD: [u8; 4] = [0xF0, 0x7D, 0x4E, 0x43];
/// Bytes of a message's protobuf encoding, at most.
const MESSAGE_BYTES: usize = MAX_BODY;

/// What a frame is, as class and type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Outcome,
    Hello,
    Capabilities,
    Request,
    Begin,
    Block,
    End,
    Ack,
    Nak,
    List,
    Entry,
    Store,
    Delete,
    /// Makes the frame's instrument the one that plays.
    Select,
    /// Asks to be told of changes for a while.
    Subscribe,
    Edit,
    Changed,
    Input,
    Watch,
    Screen,
    AskSettings,
    Settings,
    Set,
    AskStatus,
    Status,
    /// One that this build does not know.
    Unknown(u8, u8),
}

impl Kind {
    const ALL: [(Self, u8, u8); 25] = [
        (Self::Outcome, 0, 1),
        (Self::Hello, 1, 1),
        (Self::Capabilities, 1, 2),
        (Self::Request, 2, 1),
        (Self::Begin, 2, 2),
        (Self::Block, 2, 3),
        (Self::End, 2, 4),
        (Self::Ack, 2, 5),
        (Self::Nak, 2, 6),
        (Self::List, 2, 7),
        (Self::Entry, 2, 8),
        (Self::Store, 2, 9),
        (Self::Delete, 2, 10),
        (Self::Select, 4, 1),
        (Self::Subscribe, 3, 1),
        (Self::Edit, 3, 2),
        (Self::Changed, 3, 3),
        (Self::Input, 5, 1),
        (Self::Watch, 5, 2),
        (Self::Screen, 5, 3),
        (Self::AskSettings, 4, 2),
        (Self::Settings, 4, 3),
        (Self::Set, 4, 4),
        (Self::AskStatus, 4, 5),
        (Self::Status, 4, 6),
    ];

    fn codes(self) -> (u8, u8) {
        if let Self::Unknown(class, kind) = self {
            return (class, kind);
        }
        Self::ALL
            .iter()
            .find(|(known, ..)| *known == self)
            .map_or((0, 0), |&(_, class, kind)| (class, kind))
    }

    fn from_codes(class: u8, kind: u8) -> Self {
        Self::ALL
            .iter()
            .find(|&&(_, c, k)| (c, k) == (class, kind))
            .map_or(Self::Unknown(class, kind), |&(known, ..)| known)
    }
}

/// The outcome of something asked of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Ok,
    BadCrc,
    /// Not something that this device can do or play.
    Unsupported,
    ReadOnly,
    NoRoom,
    Busy,
    NotFound,
}

impl Code {
    const ALL: [Self; 7] = [
        Self::Ok,
        Self::BadCrc,
        Self::Unsupported,
        Self::ReadOnly,
        Self::NoRoom,
        Self::Busy,
        Self::NotFound,
    ];

    pub fn number(self) -> u32 {
        self as u32
    }

    /// A number from a later build counts as unsupported.
    pub fn from_number(number: u32) -> Self {
        Self::ALL
            .get(number as usize)
            .copied()
            .unwrap_or(Self::Unsupported)
    }
}

/// One SysEx message of the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub device: u8,
    /// An instrument's id, or 0 for the device itself.
    pub instrument: u8,
    pub kind: Kind,
    /// A reply repeats the request's.
    pub seq: u8,
    pub body: Vec<u8>,
}

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let (class, kind) = self.kind.codes();
        let mut bytes = Vec::with_capacity(HEAD.len() + 8 + self.body.len() * 8 / 7);
        bytes.extend_from_slice(&HEAD);
        bytes.extend([
            PROTOCOL,
            self.device,
            self.instrument,
            class,
            kind,
            self.seq,
        ]);
        pack(&self.body, &mut bytes);
        let check = bytes[HEAD.len()..].iter().fold(0, |check, &b| check ^ b);
        bytes.push(check);
        bytes.push(0xF7);
        bytes
    }

    /// The frame in `bytes`, a whole SysEx message, or `None` for one that is
    /// not of the link or is damaged.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let inner = bytes.strip_prefix(&HEAD)?.strip_suffix(&[0xF7])?;
        let (&check, inner) = inner.split_last()?;
        if inner.iter().fold(0, |check, &b| check ^ b) != check || inner.iter().any(|&b| b > 0x7F) {
            return None;
        }
        let [version, device, instrument, class, kind, seq, packed @ ..] = inner else {
            return None;
        };
        if *version != PROTOCOL {
            return None;
        }
        let body = unpack(packed);
        (body.len() <= MAX_BODY).then(|| Self {
            device: *device,
            instrument: *instrument,
            kind: Kind::from_codes(*class, *kind),
            seq: *seq,
            body,
        })
    }
}

/// Seven bytes to eight: their top bits first, then the rest of each.
fn pack(bytes: &[u8], out: &mut Vec<u8>) {
    for group in bytes.chunks(7) {
        let tops = group
            .iter()
            .enumerate()
            .fold(0, |tops, (i, &b)| tops | (b >> 7) << i);
        out.push(tops);
        out.extend(group.iter().map(|&b| b & 0x7F));
    }
}

fn unpack(packed: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(packed.len() * 7 / 8);
    for group in packed.chunks(8) {
        let tops = group[0];
        bytes.extend(
            group[1..]
                .iter()
                .enumerate()
                .map(|(i, &b)| b | (tops >> i & 1) << 7),
        );
    }
    bytes
}

/// A message as a frame's body.
fn body_of(message: &impl MessageEncode) -> Vec<u8> {
    let mut body = heapless::Vec::<u8, MESSAGE_BYTES>::new();
    // Every message of the link fits: its texts and lists are bounded.
    let _ = message.encode(&mut PbEncoder::new(&mut body));
    body.to_vec()
}

fn message_of<M: MessageDecode + Default>(body: &[u8]) -> Option<M> {
    let mut message = M::default();
    message.decode_from_bytes(body).ok()?;
    Some(message)
}
