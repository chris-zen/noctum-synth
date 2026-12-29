//! The programs that can be chosen by number, factory and user, and what the
//! MIDI side, the audio task and the storage task share of them.
//!
//! ```text
//! MIDI -- Event::Program --> audio task -- patch() ---> user patches in RAM
//!                                       -- choose() --> storage task --> flash
//!      -- Event::Save -----> audio task -- save() ----> storage task --> flash
//! ```
//!
//! The user patches are all read into RAM at start, so that a program change
//! acts in its place between the notes, and never waits for the flash. A save
//! goes through the audio task's queue since only the engine knows what the
//! knobs before it have made of the sound; all the audio task does is copy it.
//! From then on the slot plays that sound, though the flash is not written yet.

use core::{
    cell::RefCell,
    sync::atomic::{AtomicUsize, Ordering},
};

use embassy_sync::{
    blocking_mutex::{Mutex, raw::CriticalSectionRawMutex},
    signal::Signal,
};

use heapless::Deque;

use noctum_panel::UiStatus;
use noctum_selkie::{FACTORY_PATCHES, NamedPatch, Patch, PatchName};

use crate::{
    flash::ProgramFlash,
    selkie::storage::{PatchStore, SLOTS, StorageError},
};

/// Saves that can wait for the flash.
const SAVE_QUEUE: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Factory(u8),
    /// A slot of the user's.
    User(u8),
}

impl Program {
    /// The program of a Bank Select and a Program Change: bank 0 is the factory,
    /// bank 1 the user's.
    pub const fn from_bank(bank: u8, number: u8) -> Option<Self> {
        match (bank, number) {
            (0, 0..=127) => Some(Self::Factory(number)),
            (1, 0..=127) => Some(Self::User(number)),
            _ => None,
        }
    }

    pub const fn bank(self) -> u8 {
        match self {
            Self::Factory(_) => 0,
            Self::User(_) => 1,
        }
    }

    pub const fn number(self) -> u8 {
        match self {
            Self::Factory(number) | Self::User(number) => number,
        }
    }
}

/// A patch on its way to a user slot.
#[derive(Clone)]
struct Save {
    slot: u8,
    named: NamedPatch,
}

pub type SaveResult<E> = Result<(), StorageError<E>>;

pub type UserPatches = [Option<NamedPatch>; SLOTS];

struct User<'a> {
    /// What the flash holds.
    stored: &'a mut UserPatches,
    /// What it is to hold, the oldest first.
    saves: Deque<Save, SAVE_QUEUE>,
}

pub struct Programs<'a> {
    user: Mutex<CriticalSectionRawMutex, RefCell<User<'a>>>,
    save_added: Signal<CriticalSectionRawMutex, ()>,
    /// Saves asked for and not finished, wherever they are.
    unfinished_saves: AtomicUsize,
    finished_saves: AtomicUsize,
    /// The one to come back to at the next start.
    pub chosen: Signal<CriticalSectionRawMutex, Program>,
}

impl<'a> Programs<'a> {
    pub const fn new(stored: &'a mut UserPatches) -> Self {
        Self {
            user: Mutex::new(RefCell::new(User {
                stored,
                saves: Deque::new(),
            })),
            save_added: Signal::new(),
            unfinished_saves: AtomicUsize::new(0),
            finished_saves: AtomicUsize::new(0),
            chosen: Signal::new(),
        }
    }

    pub fn patch(&self, program: Program) -> Option<Patch> {
        match program {
            Program::Factory(number) => Some(FACTORY_PATCHES.get(usize::from(number))?.patch),
            Program::User(slot) => self.user_patch(slot, |named| named.patch),
        }
    }

    pub fn name(&self, program: Program) -> Option<PatchName> {
        match program {
            Program::Factory(number) => {
                let name = FACTORY_PATCHES.get(usize::from(number))?.name();
                PatchName::try_from(name).ok()
            }
            Program::User(slot) => self.user_patch(slot, |named| named.name.clone()),
        }
    }

    pub fn contains(&self, program: Program) -> bool {
        match program {
            Program::Factory(number) => usize::from(number) < FACTORY_PATCHES.len(),
            Program::User(slot) => self.user_patch(slot, |_| ()).is_some(),
        }
    }

    /// Remembers `program`, which exists, for the next start.
    pub fn choose(&self, program: Program) {
        self.chosen.signal(program);
    }

    /// Whether one more save can be asked for.
    pub fn can_save(&self) -> bool {
        self.unfinished_saves() < SAVE_QUEUE
    }

    pub fn unfinished_saves(&self) -> usize {
        self.unfinished_saves.load(Ordering::Acquire)
    }

    /// Goes up with every save that has ended, stored or not, so that whoever
    /// keeps names knows to read them again.
    pub fn finished_saves(&self) -> usize {
        self.finished_saves.load(Ordering::Acquire)
    }

    /// Asks for a save by `send`, which tells whether it is on its way. Returns
    /// that; it is not when too many are.
    pub fn ask_for_save(&self, send: impl FnOnce() -> bool) -> bool {
        if !self.can_save() {
            return false;
        }
        // Before it is sent: it may be done by the time `send` returns.
        self.unfinished_saves.fetch_add(1, Ordering::AcqRel);
        let is_sent = send();
        if !is_sent {
            self.finish_save();
        }
        is_sent
    }

    /// Makes `patch` that of `slot`, under the name of the program it was made
    /// from, or "Init" for none, and leaves it to the storage task to store it.
    /// Never waits.
    pub fn save(&self, slot: u8, patch: &Patch, origin: Option<Program>) {
        let name = match origin {
            Some(origin) => self.name(origin),
            None => PatchName::try_from("Init").ok(),
        };
        let named = NamedPatch {
            name: name.unwrap_or_default(),
            patch: *patch,
        };
        let save = Save { slot, named };
        let is_queued = self.user.lock(|user| {
            let saves = &mut user.borrow_mut().saves;
            saves.push_back(save).is_ok()
        });
        // There is room for all that were asked for.
        if is_queued {
            self.save_added.signal(());
        } else {
            self.finish_save();
        }
    }

    /// Waits until [`Self::store_next`] has something to do.
    pub async fn wait_for_save(&self) {
        while self.user.lock(|user| user.borrow().saves.is_empty()) {
            self.save_added.wait().await;
        }
    }

    /// Stores the patch that has waited longest. Returns its slot and how that
    /// went, or `None` if none waits. If it fails, as without a `store`, the
    /// slot has again what the flash holds.
    pub fn store_next<F: ProgramFlash>(
        &self,
        store: Option<&mut PatchStore<F>>,
    ) -> Option<(u8, SaveResult<F::Error>)> {
        let Save { slot, named } = self
            .user
            .lock(|user| user.borrow().saves.front().cloned())?;
        let result = match store {
            Some(store) => store.save(slot, &named),
            None => Err(StorageError::NoStore),
        };
        self.user.lock(|user| {
            let mut user = user.borrow_mut();
            user.saves.pop_front();
            if result.is_ok()
                && let Some(stored) = user.stored.get_mut(usize::from(slot))
            {
                *stored = Some(named);
            }
        });
        self.finish_save();
        Some((slot, result))
    }

    /// [`Self::store_next`] for a front panel. One that saved shows the slot as
    /// the program that plays before the flash has it, so after a failure the
    /// sound is marked as not the slot's.
    pub fn store_next_shown<F: ProgramFlash>(
        &self,
        store: Option<&mut PatchStore<F>>,
        status: &UiStatus,
    ) -> Option<(u8, SaveResult<F::Error>)> {
        let ended = self.store_next(store);
        if let Some((slot, Err(_))) = &ended {
            let slot = Program::User(*slot);
            status.stored_over(slot.bank(), slot.number());
        }
        ended
    }

    /// Reads every user patch. Returns how many there are, and how many cannot
    /// be read.
    pub fn load_all<F: ProgramFlash>(&self, store: &mut PatchStore<F>) -> (usize, usize) {
        let (mut loaded, mut failed) = (0, 0);
        for slot in 0..SLOTS as u8 {
            match store.load(slot) {
                Ok(Some(named)) => {
                    self.user.lock(|user| {
                        user.borrow_mut().stored[usize::from(slot)] = Some(named);
                    });
                    loaded += 1;
                }
                Ok(None) => {}
                Err(_) => failed += 1,
            }
        }
        (loaded, failed)
    }

    fn finish_save(&self) {
        self.unfinished_saves.fetch_sub(1, Ordering::AcqRel);
        self.finished_saves.fetch_add(1, Ordering::AcqRel);
    }

    fn user_patch<T>(&self, slot: u8, read: impl FnOnce(&NamedPatch) -> T) -> Option<T> {
        self.user.lock(|user| {
            let user = user.borrow();
            let waiting = user.saves.iter().rev().find(|save| save.slot == slot);
            match waiting {
                Some(save) => Some(read(&save.named)),
                None => user.stored.get(usize::from(slot))?.as_ref().map(read),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::boxed::Box;

    use crate::selkie::storage::test_flash::TestFlash;

    use super::*;

    #[test]
    fn a_stored_sound_can_be_played_and_is_there_after_a_restart() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        let programs = programs();
        assert_eq!(programs.load_all(&mut store), (0, 0));
        assert!(!programs.contains(Program::User(9)));

        let mut patch = FACTORY_PATCHES[8].patch;
        patch.resonator.damping = 0.123;
        assert!(programs.ask_for_save(|| true));
        programs.save(9, &patch, Some(Program::Factory(8)));
        assert_eq!(programs.unfinished_saves(), 1);
        assert_eq!(programs.finished_saves(), 0);
        assert_eq!(programs.store_next(Some(&mut store)), Some((9, Ok(()))));
        assert_eq!(programs.store_next(Some(&mut store)), None);
        assert_eq!(programs.unfinished_saves(), 0);
        assert_eq!(programs.finished_saves(), 1);
        assert_eq!(programs.patch(Program::User(9)), Some(patch));

        let programs = self::programs();
        let mut store = PatchStore::open(flash).unwrap();
        assert_eq!(programs.load_all(&mut store), (1, 0));
        assert_eq!(programs.patch(Program::User(9)), Some(patch));
        assert_eq!(
            programs.name(Program::User(9)).unwrap(),
            "009-BASS-Rubber Bass"
        );
    }

    #[test]
    fn a_failed_save_leaves_the_old_sound() {
        let flash = TestFlash::new();
        let mut store = PatchStore::open(flash.clone()).unwrap();
        let programs = programs();
        let save = |number: u8| {
            assert!(programs.ask_for_save(|| true));
            let patch = &FACTORY_PATCHES[usize::from(number)].patch;
            programs.save(0, patch, Some(Program::Factory(number)));
        };
        save(8);
        assert_eq!(programs.store_next(Some(&mut store)), Some((0, Ok(()))));
        flash.cut_after(0, 0);
        save(4);
        let (_, result) = programs.store_next(Some(&mut store)).unwrap();
        assert!(result.is_err());
        assert_eq!(programs.unfinished_saves(), 0);
        assert_eq!(
            programs.patch(Program::User(0)),
            Some(FACTORY_PATCHES[8].patch)
        );
    }

    #[test]
    fn a_failed_save_is_not_shown_as_saved() {
        let programs = programs();
        let status = UiStatus::new();
        let save = || {
            assert!(programs.ask_for_save(|| true));
            programs.save(5, &FACTORY_PATCHES[8].patch, None);
        };
        // As the audio task reports a save.
        status.set_program(1, 5);

        let mut store = PatchStore::open(TestFlash::new()).unwrap();
        save();
        programs.store_next_shown(Some(&mut store), &status);
        assert!(!status.program().edited);

        save();
        let shown = status.program();
        programs.store_next_shown::<TestFlash>(None, &status);
        assert_eq!(status.program().program, Some((1, 5)));
        assert!(status.program().edited);
        // Taken again, so that the name is read again.
        assert_ne!(status.program().count, shown.count);

        // And an empty slot is not one to come back to.
        assert!(programs.ask_for_save(|| true));
        programs.save(6, &FACTORY_PATCHES[8].patch, None);
        assert!(programs.contains(Program::User(6)));
        programs.store_next_shown::<TestFlash>(None, &status);
        assert!(!programs.contains(Program::User(6)));
    }

    /// Of two saves to one slot, which end in the order they were made.
    #[test]
    fn a_slot_has_its_latest_sound_before_it_is_stored() {
        let mut store = PatchStore::open(TestFlash::new()).unwrap();
        let programs = programs();
        let latest = Program::User(0);
        for number in [8, 4] {
            assert!(programs.ask_for_save(|| true));
            let patch = &FACTORY_PATCHES[usize::from(number)].patch;
            programs.save(0, patch, Some(Program::Factory(number)));
        }
        for _ in 0..3 {
            assert!(programs.contains(latest));
            assert_eq!(programs.patch(latest), Some(FACTORY_PATCHES[4].patch));
            assert_eq!(programs.name(latest).unwrap(), "005-BASS-Acid Line");
            programs.store_next(Some(&mut store));
        }
        assert_eq!(programs.unfinished_saves(), 0);
        assert_eq!(store.load(0).unwrap().unwrap().name, "005-BASS-Acid Line");
    }

    #[test]
    fn no_more_saves_are_taken_than_can_wait() {
        let programs = programs();
        for _ in 0..SAVE_QUEUE {
            assert!(programs.ask_for_save(|| true));
        }
        assert!(!programs.ask_for_save(|| panic!("not to be sent")));
        programs.finish_save();
        // One that gets lost on its way does not count.
        assert!(!programs.ask_for_save(|| false));
        assert!(programs.can_save());
    }

    #[test]
    fn banks() {
        for program in [Program::Factory(5), Program::User(127)] {
            assert_eq!(
                Program::from_bank(program.bank(), program.number()),
                Some(program)
            );
        }
        assert_eq!(Program::from_bank(2, 0), None);
        assert_eq!(Program::from_bank(0, 128), None);
    }

    fn programs() -> Programs<'static> {
        Programs::new(Box::leak(Box::new([const { None }; SLOTS])))
    }
}
