//! A device's front panel from afar: what its knobs and keys do, and the
//! picture on its screen.
//!
//! The picture is sent in bands of rows as they change, each run-length
//! encoded as `(count - 1, high, low)` of RGB565 pixels and cut into chunks.

use alloc::vec::Vec;

/// The screen's size in pixels.
pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 240;
/// Bytes of a picture, two a pixel, high byte first.
pub const PICTURE_BYTES: usize = WIDTH * HEIGHT * 2;
/// Encoded bytes of a band in one message.
pub const CHUNK: usize = 384;

/// Something done to the front panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// The control encoder, by detents.
    Turn(i8),
    Press,
    Release,
    /// Held down for the long-press time.
    Hold,
    /// A value encoder by its number, and detents.
    ValueTurn(u8, i8),
    ValuePress(u8),
    ValueRelease(u8),
    Transport,
    Shift(bool),
}

impl Control {
    /// As the message's numbers: what, which encoder, and by how much.
    pub(crate) fn numbers(self) -> (u32, u32, i32) {
        match self {
            Self::Turn(by) => (1, 0, by.into()),
            Self::Press => (2, 0, 0),
            Self::Release => (3, 0, 0),
            Self::Hold => (4, 0, 0),
            Self::ValueTurn(encoder, by) => (5, encoder.into(), by.into()),
            Self::ValuePress(encoder) => (6, encoder.into(), 0),
            Self::ValueRelease(encoder) => (7, encoder.into(), 0),
            Self::Transport => (8, 0, 0),
            Self::Shift(down) => (9, 0, down.into()),
        }
    }

    pub(crate) fn from_numbers(what: u32, encoder: u32, by: i32) -> Option<Self> {
        let encoder = u8::try_from(encoder).ok().filter(|&encoder| encoder < 4)?;
        let turn = by.clamp(i8::MIN.into(), i8::MAX.into()) as i8;
        Some(match what {
            1 => Self::Turn(turn),
            2 => Self::Press,
            3 => Self::Release,
            4 => Self::Hold,
            5 => Self::ValueTurn(encoder, turn),
            6 => Self::ValuePress(encoder),
            7 => Self::ValueRelease(encoder),
            8 => Self::Transport,
            9 => Self::Shift(by != 0),
            _ => return None,
        })
    }
}

/// A piece of a band of the picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Counts the chunks sent, so that a lost one shows.
    pub number: u32,
    /// The band's first row.
    pub top: u16,
    /// Where `data` goes in the band's encoding.
    pub offset: u32,
    pub data: Vec<u8>,
    /// Whether the band is complete with it.
    pub last: bool,
}

/// The runs of a band's pixels.
pub fn encode(pixels: &[u8]) -> Vec<u8> {
    let mut runs = Vec::new();
    let mut pixels = pixels.as_chunks::<2>().0.iter().peekable();
    while let Some(pixel) = pixels.next() {
        let mut more = 0;
        while more < u8::MAX && pixels.next_if_eq(&pixel).is_some() {
            more += 1;
        }
        runs.extend_from_slice(&[more, pixel[0], pixel[1]]);
    }
    runs
}

/// Writes the pixels of `runs` over `picture` from row `top`. Runs that leave
/// the picture are dropped.
fn decode(runs: &[u8], top: usize, picture: &mut [u8]) {
    let mut at = top * WIDTH * 2;
    for run in runs.as_chunks::<3>().0 {
        for _ in 0..=run[0] {
            let Some(pixel) = picture.get_mut(at..at + 2) else {
                return;
            };
            pixel.copy_from_slice(&run[1..]);
            at += 2;
        }
    }
}

/// Puts the chunks a host receives back into a picture.
pub struct Picture {
    pixels: Vec<u8>,
    runs: Vec<u8>,
    /// The number the next chunk has if none was lost.
    next: Option<u32>,
}

impl Default for Picture {
    fn default() -> Self {
        Self {
            pixels: alloc::vec![0; PICTURE_BYTES],
            runs: Vec::new(),
            next: None,
        }
    }
}

/// What a chunk did to a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Took {
    /// Part of a band.
    Part,
    /// A band changed.
    Band,
    /// Chunks were lost: the whole picture has to be asked for.
    Lost,
}

impl Picture {
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn take(&mut self, chunk: &Chunk) -> Took {
        let lost = self.next.is_some_and(|next| next != chunk.number);
        self.next = Some(chunk.number.wrapping_add(1));
        if chunk.offset == 0 {
            self.runs.clear();
        }
        let whole = chunk.offset as usize == self.runs.len();
        if whole {
            self.runs.extend_from_slice(&chunk.data);
            if chunk.last {
                decode(&self.runs, chunk.top.into(), &mut self.pixels);
            }
        }
        if lost || !whole {
            Took::Lost
        } else if chunk.last {
            Took::Band
        } else {
            Took::Part
        }
    }
}
