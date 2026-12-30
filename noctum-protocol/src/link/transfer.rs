//! An object in blocks, from one end to the other.
//!
//! ```text
//! Begin ─►  ◄─ Ack(0)
//! Block × WINDOW ─►  ◄─ Ack(next)      a gap: ◄─ Nak(next)
//! End ─►  ◄─ Outcome
//! ```

use alloc::vec::Vec;

use crate::format::crc::Crc32;

/// Blocks sent before an answer is waited for. Together they fit in the 4 KB
/// that a Linux raw MIDI port holds until it is read.
pub const WINDOW: usize = 4;
/// Bytes of the largest object taken.
pub const MAX_OBJECT: usize = 1 << 20;
/// Bytes of a block's number, before its data.
pub const INDEX_BYTES: usize = 2;

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.value()
}

/// Blocks of `block` bytes in an object of `length`.
pub fn blocks(length: usize, block: usize) -> usize {
    length.div_ceil(block.max(1))
}

/// The body of block `index` of `object`.
pub fn block_body(object: &[u8], block: usize, index: usize) -> Vec<u8> {
    let start = (index * block).min(object.len());
    let data = &object[start..(start + block).min(object.len())];
    let mut body = Vec::with_capacity(INDEX_BYTES + data.len());
    body.extend_from_slice(&(index as u16).to_le_bytes());
    body.extend_from_slice(data);
    body
}

/// What the receiver of a block answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Nothing,
    Ack(u32),
    Nak(u32),
}

/// An object on its way in.
#[derive(Debug)]
pub struct Receiver {
    object: Vec<u8>,
    length: usize,
    crc: u32,
    block: usize,
    next: usize,
    /// Whether the gap before `next` has been reported.
    asked: bool,
}

impl Receiver {
    /// `None` for an object that cannot be taken.
    pub fn new(length: usize, crc: u32, block: usize) -> Option<Self> {
        let fits =
            length <= MAX_OBJECT && block > 0 && blocks(length, block) <= usize::from(u16::MAX);
        fits.then(|| Self {
            object: Vec::new(),
            length,
            crc,
            block,
            next: 0,
            asked: false,
        })
    }

    pub fn block(&mut self, body: &[u8]) -> Answer {
        let Some((index, data)) = body.split_first_chunk::<INDEX_BYTES>() else {
            return Answer::Nothing;
        };
        let index = usize::from(u16::from_le_bytes(*index));
        if index > self.next {
            return self.ask_again();
        }
        let expected = (self.length - self.object.len()).min(self.block);
        if index < self.next || data.len() != expected || expected == 0 {
            // Sent again: the sender may have missed the answer.
            return if (index + 1).is_multiple_of(WINDOW) {
                Answer::Ack(self.next as u32)
            } else {
                Answer::Nothing
            };
        }
        self.object.extend_from_slice(data);
        self.next += 1;
        self.asked = false;
        if self.next.is_multiple_of(WINDOW) {
            Answer::Ack(self.next as u32)
        } else {
            Answer::Nothing
        }
    }

    fn ask_again(&mut self) -> Answer {
        if self.asked {
            return Answer::Nothing;
        }
        self.asked = true;
        Answer::Nak(self.next as u32)
    }

    /// The object once all of it is here, `Err(true)` if its CRC does not
    /// match and `Err(false)` if blocks are missing.
    pub fn finish(&self) -> Result<&[u8], bool> {
        if self.object.len() != self.length {
            Err(false)
        } else if crc32(&self.object) != self.crc {
            Err(true)
        } else {
            Ok(&self.object)
        }
    }

    /// The first block not yet here.
    pub fn next(&self) -> u32 {
        self.next as u32
    }
}
