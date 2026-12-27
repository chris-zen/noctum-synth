//! User patches in the QSPI flash, in [`CHIMERA_REGION`] and nowhere else.
//!
//! | Sectors | Hold |
//! | --- | --- |
//! | 0 and 1 | The [`journal`]: which sector is about to be erased, and the last program chosen |
//! | 2 to 143 | One patch each: 128 slots, and spare ones to write the next version to |
//!
//! Four rules keep the patches and everybody else's data safe:
//!
//! - **Nothing is written at start.** An empty flash stays empty until a patch is
//!   saved or a program chosen.
//! - **A patch is never written over.** Its next version goes to another sector,
//!   and counts once its last byte says that all of it is there. Until then, and
//!   if power fails, the old one stands.
//! - **Only sectors that are known to be ours are erased**: those with a valid
//!   header of ours, and those of which the journal says that we had begun to
//!   rewrite them, since an erase that is cut short leaves neither a header nor
//!   an empty sector. A sector is taken over only if it is empty.
//! - **What is not understood stays**: a sector with anything else in it, also
//!   from a later version of this format, is passed over.

pub mod fence;
#[cfg(target_arch = "arm")]
pub mod hardware;
pub mod journal;
pub mod store;
#[cfg(target_arch = "arm")]
pub mod task;
#[cfg(test)]
pub mod test_flash;

use synth_chimera::RecordError;

use crate::flash::{CHIMERA_REGION, PAGE_SIZE, ProgramFlash, SECTOR_SIZE};

pub use store::{PatchStore, SLOTS};

const ERASED: u8 = 0xff;
/// What a byte that marks something as done is programmed to.
const DONE: u8 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError<E> {
    Flash(E),
    /// The flash cannot be reached or read at all.
    NoStore,
    /// What was written does not read back.
    VerifyFailed,
    /// The place of the journal holds somebody else's data.
    NotOurs,
    /// Every sector holds a patch or somebody else's data.
    Full,
    /// Power failed again and again at the same place of the journal.
    JournalFull,
    Record(RecordError),
}

fn address(sector: usize) -> u32 {
    CHIMERA_REGION.start + (sector * SECTOR_SIZE) as u32
}

/// Programs `data` page by page and reads it back.
fn write<F: ProgramFlash>(
    flash: &mut F,
    address: u32,
    data: &[u8],
) -> Result<(), StorageError<F::Error>> {
    let mut start = address;
    let mut rest = data;
    while !rest.is_empty() {
        let room = PAGE_SIZE - start as usize % PAGE_SIZE;
        let (page, later) = rest.split_at(room.min(rest.len()));
        flash.program(start, page).map_err(StorageError::Flash)?;
        start += page.len() as u32;
        rest = later;
    }
    let mut chunk = [0; 64];
    for (index, expected) in data.chunks(chunk.len()).enumerate() {
        let read = &mut chunk[..expected.len()];
        flash
            .read(address + (index * 64) as u32, read)
            .map_err(StorageError::Flash)?;
        if read != expected {
            return Err(StorageError::VerifyFailed);
        }
    }
    Ok(())
}

fn is_erased<F: ProgramFlash>(
    flash: &mut F,
    sector: usize,
) -> Result<bool, StorageError<F::Error>> {
    can_be_programmed(flash, sector, &[])
}

/// Whether the sector would hold `start` and then nothing if `start` were
/// programmed into it: it is erased, or all it has are bits of `start`.
fn can_be_programmed<F: ProgramFlash>(
    flash: &mut F,
    sector: usize,
    start: &[u8],
) -> Result<bool, StorageError<F::Error>> {
    let mut chunk = [0; PAGE_SIZE];
    let mut wanted = start.iter().copied().chain(core::iter::repeat(ERASED));
    for offset in (0..SECTOR_SIZE).step_by(PAGE_SIZE) {
        flash
            .read(address(sector) + offset as u32, &mut chunk)
            .map_err(StorageError::Flash)?;
        for (byte, wanted) in chunk.iter().zip(&mut wanted) {
            if byte & wanted != wanted {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
