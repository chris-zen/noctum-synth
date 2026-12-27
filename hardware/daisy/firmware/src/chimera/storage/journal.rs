//! Two sectors that remember what the patches themselves cannot: which sector
//! is being rewritten, and the program that was chosen last.
//!
//! One of the two is live. Entries are added to it until it is nearly full; then
//! those that still matter go to the other one, whose header is written last and
//! makes it the live one. Of two with a header the higher epoch counts.
//!
//! | Entry byte | Holds |
//! | --- | --- |
//! | 0 | [`REWRITE`] or [`CHOSEN`] |
//! | 1, 2 | The sector; or the bank and the number |
//! | 4 to 7 | CRC-32 of bytes 0 to 3 |
//! | 8 | For a rewrite, 0 once it is complete |

use crate::{
    chimera::{
        program::Program,
        storage::{DONE, ERASED, StorageError, address, can_be_programmed, is_erased, write},
    },
    flash::{CHIMERA_SECTORS, ProgramFlash, SECTOR_SIZE, crc32},
};

/// Sectors at the start of the region that are the journal's.
pub const JOURNAL_SECTORS: usize = 2;

const MAGIC: [u8; 8] = *b"ChimeraJ";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 32;
const FIRST_EPOCH: u32 = 1;

const ENTRY_LEN: usize = 16;
const ENTRY_DONE_OFFSET: u32 = 8;
const ENTRIES: usize = (SECTOR_SIZE - HEADER_LEN) / ENTRY_LEN;
/// Entries kept for moving to the other sector. One is enough, unless power
/// fails while it is written.
const RESERVED_ENTRIES: usize = 8;
const REWRITE: u8 = 1;
const CHOSEN: u8 = 2;

const _: () = {
    // Everything that a move takes along finds room, with a sector more.
    assert!(CHIMERA_SECTORS + 1 < ENTRIES - RESERVED_ENTRIES);
    assert!(CHIMERA_SECTORS <= u8::MAX as usize);
    assert!(ENTRIES <= u8::MAX as usize);
};

pub struct Journal {
    live: Option<Live>,
    chosen: Option<Program>,
    /// The entry of each sector whose rewrite has begun and is not known to be
    /// complete.
    rewrites: [Option<u8>; CHIMERA_SECTORS],
}

#[derive(Clone, Copy)]
struct Live {
    sector: usize,
    epoch: u32,
    /// The entry to write next.
    next: usize,
}

impl Journal {
    /// Reads it. Without one it is empty, and made by the first entry.
    pub fn open<F: ProgramFlash>(flash: &mut F) -> Result<Self, StorageError<F::Error>> {
        let mut journal = Self {
            live: None,
            chosen: None,
            rewrites: [None; CHIMERA_SECTORS],
        };
        for sector in 0..JOURNAL_SECTORS {
            if let Some(epoch) = read_epoch(flash, sector)?
                && journal.live.is_none_or(|live| epoch > live.epoch)
            {
                journal.live = Some(Live {
                    sector,
                    epoch,
                    next: 0,
                });
            }
        }
        let Some(live) = &mut journal.live else {
            return Ok(journal);
        };
        for index in 0..ENTRIES {
            let mut entry = [0; ENTRY_LEN];
            flash
                .read(entry_address(live.sector, index), &mut entry)
                .map_err(StorageError::Flash)?;
            if entry != [ERASED; ENTRY_LEN] {
                live.next = index + 1;
            }
            // An entry that power cut short was not acted on yet.
            if entry[..8] != encode([entry[0], entry[1], entry[2]])[..8] {
                continue;
            }
            match entry {
                [REWRITE, sector, ..] => {
                    let is_done = entry[ENTRY_DONE_OFFSET as usize] == DONE;
                    if let Some(rewrite) = journal.rewrites.get_mut(usize::from(sector)) {
                        *rewrite = (!is_done).then_some(index as u8);
                    }
                }
                [CHOSEN, bank, number, ..] => {
                    journal.chosen = Program::from_bank(bank, number).or(journal.chosen);
                }
                _ => {}
            }
        }
        Ok(journal)
    }

    pub const fn chosen(&self) -> Option<Program> {
        self.chosen
    }

    /// Whether what is in the sector is ours whatever it looks like.
    pub fn is_being_rewritten(&self, sector: usize) -> bool {
        self.rewrites[sector].is_some()
    }

    /// Notes that a sector is about to be erased or written. The caller has
    /// made sure that it is empty or ours.
    pub fn begin_rewrite<F: ProgramFlash>(
        &mut self,
        flash: &mut F,
        sector: usize,
    ) -> Result<(), StorageError<F::Error>> {
        if self.is_being_rewritten(sector) {
            return Ok(());
        }
        self.make_room(flash)?;
        let entry = self.append(flash, [REWRITE, sector as u8, ERASED])?;
        self.rewrites[sector] = Some(entry);
        Ok(())
    }

    /// Notes that the sector holds something whole again, which shows by itself
    /// whose it is.
    pub fn end_rewrite<F: ProgramFlash>(
        &mut self,
        flash: &mut F,
        sector: usize,
    ) -> Result<(), StorageError<F::Error>> {
        if let (Some(live), Some(entry)) = (self.live, self.rewrites[sector]) {
            let entry = entry_address(live.sector, entry.into());
            write(flash, entry + ENTRY_DONE_OFFSET, &[DONE])?;
            self.rewrites[sector] = None;
        }
        Ok(())
    }

    pub fn choose<F: ProgramFlash>(
        &mut self,
        flash: &mut F,
        program: Program,
    ) -> Result<(), StorageError<F::Error>> {
        if self.chosen == Some(program) {
            return Ok(());
        }
        self.make_room(flash)?;
        self.append(flash, chosen_entry(program))?;
        self.chosen = Some(program);
        Ok(())
    }

    /// Makes sure that there is a journal with room for one more entry.
    fn make_room<F: ProgramFlash>(&mut self, flash: &mut F) -> Result<(), StorageError<F::Error>> {
        match self.live {
            None => self.create(flash),
            Some(live) if live.next >= ENTRIES - RESERVED_ENTRIES => self.move_on(flash, live),
            Some(_) => Ok(()),
        }
    }

    /// Writes the very first header, if both sectors are empty. One that power
    /// cut short is completed: it has only bits of what goes there.
    fn create<F: ProgramFlash>(&mut self, flash: &mut F) -> Result<(), StorageError<F::Error>> {
        let header = encode_header(FIRST_EPOCH);
        if !can_be_programmed(flash, 0, &header)? || !is_erased(flash, 1)? {
            return Err(StorageError::NotOurs);
        }
        write(flash, address(0), &header)?;
        self.live = Some(Live {
            sector: 0,
            epoch: FIRST_EPOCH,
            next: 0,
        });
        Ok(())
    }

    /// Makes the other sector the live one, with what still matters.
    fn move_on<F: ProgramFlash>(
        &mut self,
        flash: &mut F,
        live: Live,
    ) -> Result<(), StorageError<F::Error>> {
        let sector = JOURNAL_SECTORS - 1 - live.sector;
        // A sector that reads as erased is not if that erase was cut short.
        let is_erased = !self.is_being_rewritten(sector) && is_erased(flash, sector)?;
        if !self.is_being_rewritten(sector) {
            if !is_erased && read_epoch(flash, sector)?.is_none() {
                return Err(StorageError::NotOurs);
            }
            let entry = self.append(flash, [REWRITE, sector as u8, ERASED])?;
            self.rewrites[sector] = Some(entry);
        }
        if !is_erased {
            flash
                .erase_sector(address(sector))
                .map_err(StorageError::Flash)?;
        }

        let mut rewrites = [None; CHIMERA_SECTORS];
        let mut next = 0;
        for (index, rewrite) in rewrites.iter_mut().enumerate().skip(JOURNAL_SECTORS) {
            if self.is_being_rewritten(index) {
                let entry = encode([REWRITE, index as u8, ERASED]);
                write(flash, entry_address(sector, next), &entry)?;
                *rewrite = Some(next as u8);
                next += 1;
            }
        }
        if let Some(program) = self.chosen {
            let entry = encode(chosen_entry(program));
            write(flash, entry_address(sector, next), &entry)?;
            next += 1;
        }
        let epoch = live.epoch + 1;
        write(flash, address(sector), &encode_header(epoch))?;
        self.live = Some(Live {
            sector,
            epoch,
            next,
        });
        self.rewrites = rewrites;
        Ok(())
    }

    /// Returns where the entry is.
    fn append<F: ProgramFlash>(
        &mut self,
        flash: &mut F,
        entry: [u8; 3],
    ) -> Result<u8, StorageError<F::Error>> {
        let live = self
            .live
            .as_mut()
            .filter(|live| live.next < ENTRIES)
            .ok_or(StorageError::JournalFull)?;
        let index = live.next;
        // Its place is spent even if this fails.
        live.next += 1;
        write(flash, entry_address(live.sector, index), &encode(entry))?;
        Ok(index as u8)
    }
}

const fn chosen_entry(program: Program) -> [u8; 3] {
    [CHOSEN, program.bank(), program.number()]
}

fn entry_address(sector: usize, index: usize) -> u32 {
    address(sector) + (HEADER_LEN + index * ENTRY_LEN) as u32
}

fn encode([kind, first, second]: [u8; 3]) -> [u8; ENTRY_LEN] {
    let mut entry = [ERASED; ENTRY_LEN];
    entry[..3].copy_from_slice(&[kind, first, second]);
    let crc = crc32(&entry[..4]);
    entry[4..8].copy_from_slice(&crc.to_le_bytes());
    entry
}

fn encode_header(epoch: u32) -> [u8; HEADER_LEN] {
    let mut header = [ERASED; HEADER_LEN];
    header[..8].copy_from_slice(&MAGIC);
    header[8] = VERSION;
    header[12..16].copy_from_slice(&epoch.to_le_bytes());
    let crc = crc32(&header[..16]);
    header[16..20].copy_from_slice(&crc.to_le_bytes());
    header
}

/// The epoch of the journal in `sector`, if there is one.
fn read_epoch<F: ProgramFlash>(
    flash: &mut F,
    sector: usize,
) -> Result<Option<u32>, StorageError<F::Error>> {
    let mut header = [0; HEADER_LEN];
    flash
        .read(address(sector), &mut header)
        .map_err(StorageError::Flash)?;
    let epoch = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    Ok((header == encode_header(epoch)).then_some(epoch))
}
