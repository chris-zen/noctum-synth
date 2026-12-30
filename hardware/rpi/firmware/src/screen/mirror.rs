//! The picture the screen shows, kept for a host that watches from afar.

use std::sync::{Mutex, MutexGuard, PoisonError};

use noctum_protocol::link::screen::{CHUNK, Chunk, PICTURE_BYTES, WIDTH, encode};

/// Written by the screen thread, read by the MIDI thread.
pub static PICTURE: Picture = Picture::new();

pub struct Picture(Mutex<Bands>);

struct Bands {
    /// Each band's pixels, by its first row; all zero until drawn.
    bytes: Vec<u8>,
    rows: usize,
    /// The bands that changed since they were last sent, a bit each.
    changed: u32,
}

impl Picture {
    pub const fn new() -> Self {
        Self(Mutex::new(Bands {
            bytes: Vec::new(),
            rows: 0,
            changed: 0,
        }))
    }

    /// Takes a band as it was sent to the screen: `pixels` from row `top`.
    pub fn put(&self, top: usize, pixels: &[u8]) {
        let mut bands = self.lock();
        bands.rows = pixels.len() / (WIDTH * 2);
        bands.bytes.resize(PICTURE_BYTES, 0);
        let from = top * WIDTH * 2;
        bands.bytes[from..from + pixels.len()].copy_from_slice(pixels);
        bands.changed |= 1 << (top / bands.rows);
    }

    /// Has every band sent again.
    pub fn all_changed(&self) {
        let mut bands = self.lock();
        if bands.rows > 0 {
            bands.changed = (1 << (bands.bytes.len() / (bands.rows * WIDTH * 2))) - 1;
        }
    }

    /// The next changed band, from `from` on so that none waits for ever: its
    /// index, first row and encoding.
    pub fn take(&self, from: usize) -> Option<(usize, u16, Vec<u8>)> {
        let mut bands = self.lock();
        if bands.changed == 0 {
            return None;
        }
        let count = bands.bytes.len() / (bands.rows * WIDTH * 2);
        let index = (0..count)
            .map(|step| (from + step) % count)
            .find(|index| bands.changed & (1 << index) != 0)?;
        bands.changed &= !(1 << index);
        let size = bands.rows * WIDTH * 2;
        let runs = encode(&bands.bytes[index * size..(index + 1) * size]);
        Some((index, (index * bands.rows) as u16, runs))
    }

    fn lock(&self) -> MutexGuard<'_, Bands> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Cuts the changed bands into the pieces that are sent, one at a time.
#[derive(Default)]
pub struct Sender {
    /// The band being sent: its first row, encoding and how much has gone.
    band: Option<(u16, Vec<u8>, usize)>,
    next_band: usize,
    number: u32,
}

impl Sender {
    pub fn next(&mut self, picture: &Picture) -> Option<Chunk> {
        if self.band.is_none() {
            let (index, top, runs) = picture.take(self.next_band)?;
            self.next_band = index + 1;
            self.band = Some((top, runs, 0));
        }
        let (top, runs, sent) = self.band.as_mut()?;
        let end = runs.len().min(*sent + CHUNK);
        let chunk = Chunk {
            number: self.number,
            top: *top,
            offset: *sent as u32,
            data: runs[*sent..end].to_vec(),
            last: end == runs.len(),
        };
        *sent = end;
        self.number = self.number.wrapping_add(1);
        if chunk.last {
            self.band = None;
        }
        Some(chunk)
    }
}

#[cfg(test)]
mod tests {
    use noctum_protocol::link::screen::{self, PICTURE_BYTES, Took, WIDTH};

    use crate::screen::mirror::{Picture, Sender};

    #[test]
    fn what_the_screen_is_sent_comes_out_the_same() {
        let picture = Picture::new();
        let rows = 20;
        for band in 0..12 {
            let pixels: Vec<u8> = (0..WIDTH * rows * 2)
                .map(|at| (at / 5 + band) as u8)
                .collect();
            picture.put(band * rows, &pixels);
        }
        let mut sender = Sender::default();
        let mut received = screen::Picture::default();
        let mut bands = 0;
        while let Some(chunk) = sender.next(&picture) {
            let took = received.take(&chunk);
            assert_ne!(took, Took::Lost);
            bands += usize::from(took == Took::Band);
        }
        assert_eq!(bands, 12);
        picture.all_changed();
        assert!(sender.next(&picture).is_some());
        let lock = picture.lock();
        assert_eq!(lock.bytes.len(), PICTURE_BYTES);
        assert_eq!(&received.pixels()[..], &lock.bytes[..]);
    }
}
