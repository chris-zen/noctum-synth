//! The patches: see [the module](crate::chimera::storage) for the rules.
//!
//! | Sector byte | Holds |
//! | --- | --- |
//! | 0 to 7 | `ChimeraP` |
//! | 8 | Version of this layout |
//! | 9 | Slot |
//! | 10, 11 | Length of the record |
//! | 12 to 15 | Sequence number: of two of the same slot the higher counts |
//! | 16 to 19 | CRC-32 of the record |
//! | 20 to 23 | CRC-32 of bytes 0 to 19 |
//! | 24 | 0 once all of it is written |
//! | 32 on | The [record](NamedPatch) |

use synth_chimera::{NamedPatch, RECORD_LEN};

use crate::{
    chimera::{
        program::Program,
        storage::{
            DONE, ERASED, StorageError, address, is_erased,
            journal::{JOURNAL_SECTORS, Journal},
            write,
        },
    },
    flash::{CHIMERA_SECTORS, ProgramFlash, crc32},
};

/// Patches that a player can store, one for each number of a Program Change.
pub const SLOTS: usize = 128;

const PATCH_SECTORS: usize = CHIMERA_SECTORS - JOURNAL_SECTORS;
const MAGIC: [u8; 8] = *b"ChimeraP";
const VERSION: u8 = 1;
const HEADER_LEN: usize = 32;
const DONE_OFFSET: usize = 24;
/// The longest record that is read, with room for parameters to come.
const RECORD_CAPACITY: usize = 1024;

const _: () = {
    // A full store can still save, with some sectors lost.
    assert!(PATCH_SECTORS >= SLOTS + 8);
    assert!(RECORD_LEN <= RECORD_CAPACITY);
};

pub struct PatchStore<F> {
    flash: F,
    journal: Journal,
    sectors: [SectorUse; CHIMERA_SECTORS],
    slots: [Option<Stored>; SLOTS],
    last_sequence: u32,
    /// Where to look for a free sector first: behind the last one written, so
    /// that all of them wear alike.
    next_sector: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectorUse {
    /// Not looked at: erased, or somebody else's.
    Unknown,
    /// The patch of a slot.
    Current,
    /// Ours, and no longer needed.
    Spare,
    /// Has something that is not ours or that this build does not understand.
    Foreign,
}

#[derive(Clone, Copy)]
struct Stored {
    sector: u8,
    sequence: u32,
}

impl<F: ProgramFlash> PatchStore<F> {
    /// Finds the patches. It writes nothing.
    pub fn open(mut flash: F) -> Result<Self, StorageError<F::Error>> {
        let journal = Journal::open(&mut flash)?;
        let mut store = Self {
            flash,
            journal,
            sectors: [SectorUse::Unknown; CHIMERA_SECTORS],
            slots: [None; SLOTS],
            last_sequence: 0,
            next_sector: JOURNAL_SECTORS,
        };
        for sector in JOURNAL_SECTORS..CHIMERA_SECTORS {
            store.sectors[sector] = store.look_at(sector)?;
        }
        Ok(store)
    }

    /// The program that was chosen last, as of [`Self::choose`].
    pub const fn chosen(&self) -> Option<Program> {
        self.journal.chosen()
    }

    pub fn choose(&mut self, program: Program) -> Result<(), StorageError<F::Error>> {
        self.journal.choose(&mut self.flash, program)
    }

    /// The patch in `slot`, or `None` if it is empty.
    pub fn load(&mut self, slot: u8) -> Result<Option<NamedPatch>, StorageError<F::Error>> {
        let Some(Stored { sector, .. }) = self.slots.get(usize::from(slot)).copied().flatten()
        else {
            return Ok(None);
        };
        let sector = usize::from(sector);
        let mut buffer = [0; RECORD_CAPACITY];
        match read_header(&mut self.flash, sector)? {
            Header::Ours(header) => {
                let record = read_record(&mut self.flash, sector, &header, &mut buffer)?;
                NamedPatch::decode(record.ok_or(StorageError::VerifyFailed)?)
                    .map(Some)
                    .map_err(StorageError::Record)
            }
            Header::Later | Header::None => Err(StorageError::VerifyFailed),
        }
    }

    /// Stores `patch` in `slot`. If this fails, what was there still is. A
    /// sector that failed is not tried again before all others.
    pub fn save(&mut self, slot: u8, patch: &NamedPatch) -> Result<(), StorageError<F::Error>> {
        debug_assert!(usize::from(slot) < SLOTS);
        let sector = self.find_free_sector()?;
        self.next_sector = sector + 1;
        self.journal.begin_rewrite(&mut self.flash, sector)?;
        if self.sectors[sector] != SectorUse::Unknown {
            self.flash
                .erase_sector(address(sector))
                .map_err(StorageError::Flash)?;
        }
        self.sectors[sector] = SectorUse::Spare;

        let record = patch.encode();
        let header = StoredHeader {
            slot,
            record_len: RECORD_LEN,
            sequence: self.last_sequence + 1,
            record_crc: crc32(&record),
            is_done: false,
        };
        let mut bytes = [ERASED; HEADER_LEN + RECORD_LEN];
        bytes[..HEADER_LEN].copy_from_slice(&header.encode());
        bytes[HEADER_LEN..].copy_from_slice(&record);
        write(&mut self.flash, address(sector), &bytes)?;
        write(
            &mut self.flash,
            address(sector) + DONE_OFFSET as u32,
            &[DONE],
        )?;
        self.take_in(sector, &header);

        // The patch is stored. If this fails, the sector only counts as ours
        // for longer than it has to.
        let _ = self.journal.end_rewrite(&mut self.flash, sector);
        Ok(())
    }

    /// What a sector is used for, as found at start.
    fn look_at(&mut self, sector: usize) -> Result<SectorUse, StorageError<F::Error>> {
        let header = match read_header(&mut self.flash, sector)? {
            Header::Ours(header) => header,
            Header::Later => return Ok(SectorUse::Foreign),
            Header::None if self.journal.is_being_rewritten(sector) => {
                return Ok(SectorUse::Spare);
            }
            Header::None => return Ok(SectorUse::Unknown),
        };
        let mut buffer = [0; RECORD_CAPACITY];
        let is_whole =
            header.is_done && read_record(&mut self.flash, sector, &header, &mut buffer)?.is_some();
        if is_whole {
            self.take_in(sector, &header);
        }
        Ok(match self.slots[usize::from(header.slot)] {
            Some(stored) if usize::from(stored.sector) == sector => SectorUse::Current,
            _ => SectorUse::Spare,
        })
    }

    /// Makes a whole patch that of its slot, unless there is a newer one.
    fn take_in(&mut self, sector: usize, header: &StoredHeader) {
        if header.sequence > self.last_sequence {
            self.last_sequence = header.sequence;
            self.next_sector = sector + 1;
        }
        let slot = &mut self.slots[usize::from(header.slot)];
        if slot.is_some_and(|stored| stored.sequence > header.sequence) {
            return;
        }
        let older = slot.replace(Stored {
            sector: sector as u8,
            sequence: header.sequence,
        });
        if let Some(older) = older {
            self.sectors[usize::from(older.sector)] = SectorUse::Spare;
        }
        self.sectors[sector] = SectorUse::Current;
    }

    fn find_free_sector(&mut self) -> Result<usize, StorageError<F::Error>> {
        for offset in 0..PATCH_SECTORS {
            let first = self.next_sector - JOURNAL_SECTORS;
            let sector = JOURNAL_SECTORS + (first + offset) % PATCH_SECTORS;
            match self.sectors[sector] {
                SectorUse::Current | SectorUse::Foreign => {}
                SectorUse::Spare => return Ok(sector),
                SectorUse::Unknown => {
                    if is_erased(&mut self.flash, sector)? {
                        return Ok(sector);
                    }
                    self.sectors[sector] = SectorUse::Foreign;
                }
            }
        }
        Err(StorageError::Full)
    }
}

enum Header {
    Ours(StoredHeader),
    /// Of a version to come.
    Later,
    None,
}

struct StoredHeader {
    slot: u8,
    record_len: usize,
    sequence: u32,
    record_crc: u32,
    is_done: bool,
}

impl StoredHeader {
    /// Without the mark that it is done.
    fn encode(&self) -> [u8; HEADER_LEN] {
        let mut bytes = [ERASED; HEADER_LEN];
        bytes[..8].copy_from_slice(&MAGIC);
        bytes[8] = VERSION;
        bytes[9] = self.slot;
        bytes[10..12].copy_from_slice(&(self.record_len as u16).to_le_bytes());
        bytes[12..16].copy_from_slice(&self.sequence.to_le_bytes());
        bytes[16..20].copy_from_slice(&self.record_crc.to_le_bytes());
        let crc = crc32(&bytes[..20]);
        bytes[20..24].copy_from_slice(&crc.to_le_bytes());
        bytes
    }
}

fn read_header<F: ProgramFlash>(
    flash: &mut F,
    sector: usize,
) -> Result<Header, StorageError<F::Error>> {
    let mut bytes = [0; HEADER_LEN];
    flash
        .read(address(sector), &mut bytes)
        .map_err(StorageError::Flash)?;
    let word = |offset: usize| {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    };
    if bytes[..8] != MAGIC || word(20) != crc32(&bytes[..20]) {
        return Ok(Header::None);
    }
    let header = StoredHeader {
        slot: bytes[9],
        record_len: u16::from_le_bytes([bytes[10], bytes[11]]).into(),
        sequence: word(12),
        record_crc: word(16),
        is_done: bytes[DONE_OFFSET] == DONE,
    };
    let is_known = bytes[8] == VERSION
        && usize::from(header.slot) < SLOTS
        && header.record_len <= RECORD_CAPACITY;
    Ok(if is_known {
        Header::Ours(header)
    } else {
        Header::Later
    })
}

/// The record of the sector, or `None` if it is damaged.
fn read_record<'a, F: ProgramFlash>(
    flash: &mut F,
    sector: usize,
    header: &StoredHeader,
    buffer: &'a mut [u8; RECORD_CAPACITY],
) -> Result<Option<&'a [u8]>, StorageError<F::Error>> {
    let record = &mut buffer[..header.record_len];
    flash
        .read(address(sector) + HEADER_LEN as u32, record)
        .map_err(StorageError::Flash)?;
    Ok((crc32(record) == header.record_crc).then_some(record))
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, vec::Vec};

    use synth_chimera::{FACTORY_PATCHES, Patch, PatchName};

    use crate::{
        chimera::storage::test_flash::{PowerIsOff, Random, TestFlash},
        flash::SECTOR_SIZE,
    };

    use super::*;

    /// Ways in which a cut leaves an operation.
    const CUTS: u32 = 30;

    #[test]
    fn opening_writes_nothing() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        assert_eq!(store.chosen(), None);
        for slot in 0..SLOTS as u8 {
            assert_eq!(store.load(slot), Ok(None));
        }
        assert_eq!(flash.changes(), 0);
    }

    #[test]
    fn every_factory_patch_comes_back() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for (slot, factory) in (0..).zip(&FACTORY_PATCHES) {
            store
                .save(slot, &named(factory.name(), factory.patch))
                .unwrap();
        }
        let mut store = reopen(&flash);
        for (slot, factory) in (0..).zip(&FACTORY_PATCHES) {
            let expected = named(factory.name(), factory.patch);
            assert_eq!(store.load(slot), Ok(Some(expected)));
        }
    }

    #[test]
    fn every_slot_can_be_full_and_be_written_again() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for round in 0..3 {
            for slot in 0..SLOTS as u8 {
                store
                    .save(slot, &numbered(round * 200 + u32::from(slot)))
                    .unwrap();
            }
            let mut store = reopen(&flash);
            for slot in 0..SLOTS as u8 {
                let expected = numbered(round * 200 + u32::from(slot));
                assert_eq!(store.load(slot), Ok(Some(expected)));
            }
        }
    }

    /// The first save of all, which also makes the journal.
    #[test]
    fn power_may_fail_anywhere_in_the_first_save() {
        cut_everywhere(&TestFlash::new(), |store| store.save(5, &numbered(1)));
    }

    #[test]
    fn power_may_fail_anywhere_in_a_save_to_an_empty_sector() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for slot in 0..8 {
            store.save(slot, &numbered(slot.into())).unwrap();
        }
        cut_everywhere(&flash, |store| store.save(5, &numbered(100)));
    }

    #[test]
    fn power_may_fail_anywhere_in_a_save_that_erases() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for count in 0..PATCH_SECTORS as u32 + 3 {
            store.save((count % 8) as u8, &numbered(count)).unwrap();
        }
        let before = flash.changes();
        cut_everywhere(&flash, |store| store.save(5, &numbered(1_000)));
        assert_eq!(flash.changes(), before);
    }

    /// Moves of the journal in both directions, with both kinds of entries.
    #[test]
    fn power_may_fail_anywhere_while_the_journal_moves() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for slot in 0..8 {
            store.save(slot, &numbered(slot.into())).unwrap();
        }
        let mut moves = 0;
        for count in 0..600 {
            let before = flash.copy();
            let program = Program::User((count % 100) as u8);
            store.choose(program).unwrap();
            // An ordinary entry is one operation.
            if flash.changes() - before.changes() > 1 {
                moves += 1;
                cut_everywhere(&before, |store| store.choose(program));
                cut_everywhere(&before, |store| store.save(5, &numbered(100)));
            }
        }
        assert_eq!(moves, 2);
    }

    /// Thousands of saves and choices, with a cut in every tenth or so and
    /// somebody else's data among the sectors.
    #[test]
    fn patches_survive_any_history() {
        for seed in 1..=8 {
            let mut random = Random(seed);
            let flash = TestFlash::new();
            for sector in [7, 8, 20, 143] {
                flash.put_foreign(sector, &[0x5a; 100]);
            }
            let mut store = PatchStore::open(flash.clone()).unwrap();
            let mut expected = BTreeMap::new();
            let mut chosen = None;
            for count in 0..2_000 {
                if random.below(8) == 0 {
                    flash.cut_after(random.below(12), random.number());
                }
                let slot = random.below(SLOTS) as u8;
                if random.below(3) == 0 {
                    let result = store.choose(Program::User(slot));
                    if result == Ok(()) {
                        chosen = Some(Program::User(slot));
                    } else {
                        flash.power_on();
                        store = reopen(&flash);
                        assert!([chosen, Some(Program::User(slot))].contains(&store.chosen()));
                        chosen = store.chosen();
                    }
                } else {
                    let new = numbered(count);
                    let result = store.save(slot, &new);
                    let is_off = flash.power_on();
                    if is_off {
                        store = reopen(&flash);
                        let found = store.load(slot).unwrap();
                        assert!(found == Some(new) || found.as_ref() == expected.get(&slot));
                        if let Some(found) = found {
                            expected.insert(slot, found);
                        }
                    } else {
                        assert_eq!(result, Ok(()));
                        expected.insert(slot, new);
                    }
                }
                if count % 100 == 0 {
                    flash.power_on();
                    store = reopen(&flash);
                    for slot in 0..SLOTS as u8 {
                        assert_eq!(store.load(slot).unwrap().as_ref(), expected.get(&slot));
                    }
                    assert_eq!(store.chosen(), chosen);
                }
            }
        }
    }

    #[test]
    fn somebody_elses_journal_sector_makes_it_read_only() {
        for (sector, data) in [(0, &[0x12, 0x34][..]), (1, &[0]), (0, b"ChimeraJ\x02")] {
            let flash = TestFlash::new();
            flash.put_foreign(sector, data);
            let mut store = PatchStore::open(flash.clone()).unwrap();
            assert_eq!(store.save(0, &numbered(1)), Err(StorageError::NotOurs));
            assert_eq!(store.choose(Program::User(0)), Err(StorageError::NotOurs));
            assert_eq!(flash.changes(), 0);
        }
    }

    /// One byte anywhere is enough for a sector not to be empty.
    #[test]
    fn sectors_with_other_data_are_passed_over() {
        let flash = TestFlash::new();
        for sector in JOURNAL_SECTORS..CHIMERA_SECTORS {
            if sector % 2 == 0 {
                let mut data = [0xff; SECTOR_SIZE];
                data[sector * 28] = 0xfe;
                flash.put_foreign(sector, &data);
            }
        }
        let mut store = PatchStore::open(flash.clone()).unwrap();
        // One sector stays free for the next version of any of them.
        let slots = (PATCH_SECTORS / 2) as u8;
        for slot in 0..slots {
            store.save(slot, &numbered(slot.into())).unwrap();
        }
        assert_eq!(store.save(0, &numbered(1_000)), Err(StorageError::Full));
        let mut store = reopen(&flash);
        for slot in 0..slots {
            assert_eq!(store.load(slot), Ok(Some(numbered(slot.into()))));
        }
    }

    /// Somebody else may write over the region while this firmware is not there.
    #[test]
    fn data_that_took_the_place_of_ours_is_left_alone() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for slot in 0..3 {
            store.save(slot, &numbered(slot.into())).unwrap();
        }
        // The other sector of the journal, and a patch.
        for sector in [1, 3] {
            flash.put_foreign(sector, &[0; SECTOR_SIZE]);
        }
        let mut store = reopen(&flash);
        assert_eq!(store.load(0), Ok(Some(numbered(0))));
        assert_eq!(store.load(1), Ok(None));
        let mut saves = 0;
        while saves < 1_000 && store.save(0, &numbered(saves)) == Ok(()) {
            saves += 1;
        }
        // Until the journal is full, more than once around.
        assert_eq!(store.save(0, &numbered(saves)), Err(StorageError::NotOurs));
        assert!(saves > PATCH_SECTORS as u32);
        assert_eq!(reopen(&flash).load(0), Ok(Some(numbered(saves - 1))));
    }

    #[test]
    fn a_patch_without_its_last_byte_does_not_count() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        store.save(0, &numbered(1)).unwrap();
        // The note in the journal and two pages; then the last byte.
        flash.cut_after(3, 0);
        assert!(store.save(0, &numbered(2)).is_err());
        assert!(flash.power_on());
        assert_ne!(flash.sector(3), flash.sector(4));
        assert_eq!(reopen(&flash).load(0), Ok(Some(numbered(1))));
    }

    #[test]
    fn a_cut_costs_no_sector_even_after_the_journal_moved() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for count in 0..PATCH_SECTORS as u32 {
            store.save((count % 8) as u8, &numbered(count)).unwrap();
        }
        // The note, then the erase, which leaves zeros.
        flash.cut_after(1, 1);
        let sector = JOURNAL_SECTORS;
        assert!(store.save(0, &numbered(1_000)).is_err());
        assert!(flash.power_on());
        assert_eq!(flash.sector(sector), [0; SECTOR_SIZE]);
        let mut store = reopen(&flash);
        for count in 0..300 {
            store.choose(Program::User((count % 100) as u8)).unwrap();
        }
        assert_eq!(reopen(&flash).sectors[sector], SectorUse::Spare);
    }

    /// The start of a sector may look like ours and not be.
    #[test]
    fn a_header_with_a_wrong_checksum_is_not_ours() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for count in 0..2 {
            store.save(0, &numbered(count)).unwrap();
        }
        // That of the older version, which would count as spare: with all that is
        // behind it, and with other data there.
        let ours = flash.sector(2);
        for (sector, len) in [(20, SECTOR_SIZE), (21, DONE_OFFSET)] {
            let mut bytes = [0x5a; SECTOR_SIZE];
            bytes[..len].copy_from_slice(&ours[..len]);
            bytes[20] ^= 1;
            flash.put_foreign(sector, &bytes);
        }
        let mut store = reopen(&flash);
        for count in 0..2 * CHIMERA_SECTORS as u32 {
            store.save(1, &numbered(count)).unwrap();
        }
        assert_eq!(reopen(&flash).load(0), Ok(Some(numbered(1))));
    }

    #[test]
    fn what_a_later_version_wrote_is_left_alone() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        store.save(0, &numbered(1)).unwrap();
        // The same sector with another version, or a slot there is not.
        for (sector, offset, value) in [(3, 8, 2), (4, 9, 200)] {
            let mut bytes = flash.sector(2);
            bytes[offset] = value;
            // Older than the other, or it would only count as current.
            bytes[12] = 0;
            let crc = crc32(&bytes[..20]);
            bytes[20..24].copy_from_slice(&crc.to_le_bytes());
            flash.put_foreign(sector, &bytes);
        }
        let mut store = reopen(&flash);
        for count in 0..2 * CHIMERA_SECTORS as u32 {
            store.save(1, &numbered(count)).unwrap();
        }
        assert_eq!(reopen(&flash).load(0), Ok(Some(numbered(1))));
    }

    #[test]
    fn a_damaged_patch_gives_way_to_the_version_before_it() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        store.save(0, &numbered(1)).unwrap();
        store.save(0, &numbered(2)).unwrap();
        let sector = usize::from(store.slots[0].unwrap().sector);
        flash.flip_bit(sector, HEADER_LEN + 40);
        let mut store = reopen(&flash);
        assert_eq!(store.load(0), Ok(Some(numbered(1))));
        store.save(0, &numbered(3)).unwrap();
        assert_eq!(reopen(&flash).load(0), Ok(Some(numbered(3))));
    }

    #[test]
    fn a_worn_out_sector_fails_one_save_and_not_the_next() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        store.save(0, &numbered(1)).unwrap();
        flash.wear_out(store.next_sector);
        assert_eq!(store.save(0, &numbered(2)), Err(StorageError::VerifyFailed));
        assert_eq!(store.load(0), Ok(Some(numbered(1))));
        store.save(0, &numbered(3)).unwrap();
        assert_eq!(reopen(&flash).load(0), Ok(Some(numbered(3))));
    }

    #[test]
    fn saving_one_slot_wears_all_sectors_alike() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        for slot in 0..100 {
            store.save(slot, &numbered(slot.into())).unwrap();
        }
        // 42 sectors are left to turn over.
        for count in 0..4_200 {
            store.save(0, &numbered(count)).unwrap();
        }
        assert!(flash.most_erases() <= 101, "{}", flash.most_erases());
    }

    #[test]
    fn choosing_the_same_again_writes_nothing() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        store.choose(Program::Factory(3)).unwrap();
        let changes = flash.changes();
        store.choose(Program::Factory(3)).unwrap();
        assert_eq!(flash.changes(), changes);
        assert_eq!(reopen(&flash).chosen(), Some(Program::Factory(3)));
    }

    /// Cuts power in every operation of `act`, in every way. After each: the
    /// store opens without a write, has every patch and choice as before or as
    /// `act` makes it, and takes the same again.
    fn cut_everywhere(
        flash: &TestFlash,
        act: impl Fn(&mut PatchStore<TestFlash>) -> Result<(), StorageError<PowerIsOff>>,
    ) {
        let before = contents(&flash.copy());
        let done = flash.copy();
        act(&mut PatchStore::open(done.clone()).unwrap()).unwrap();
        let after = contents(&done);
        assert_ne!(before, after);

        for operation in 0..done.changes() - flash.changes() {
            for how in 0..CUTS {
                let flash = flash.copy();
                let mut store = PatchStore::open(flash.clone()).unwrap();
                flash.cut_after(operation, how);
                // What fails last may be a step that the save can do without.
                let _ = act(&mut store);
                assert!(flash.power_on());
                let found = contents(&flash);
                assert!(
                    found == before || found == after,
                    "cut {how} in operation {operation}"
                );
                act(&mut reopen(&flash)).unwrap();
                assert_eq!(contents(&flash), after);
            }
        }
    }

    fn contents(flash: &TestFlash) -> (Vec<Option<NamedPatch>>, Option<Program>) {
        let mut store = reopen(flash);
        let patches = (0..SLOTS as u8).map(|slot| store.load(slot).unwrap());
        (patches.collect(), store.chosen())
    }

    fn reopen(flash: &TestFlash) -> PatchStore<TestFlash> {
        let changes = flash.changes();
        let store = PatchStore::open(flash.clone()).unwrap();
        assert_eq!(flash.changes(), changes, "opening wrote");
        store
    }

    fn numbered(number: u32) -> NamedPatch {
        let mut patch = Patch::DEFAULT;
        patch.clock.bpm = 30.0 + number as f32 / 16.0;
        patch.resonator.damping = (number % 7) as f32 / 7.0;
        named(&std::format!("Patch {number}"), patch)
    }

    fn named(name: &str, patch: Patch) -> NamedPatch {
        NamedPatch {
            name: PatchName::try_from(name).unwrap(),
            patch,
        }
    }
}
