//! The patch browser: the banks an instrument has, the bank filter, the cursor,
//! the program playing and the names of those in view.

use heapless::{String, Vec};

use crate::{
    nav::{fit, stepped},
    views::patches::{Confirm, Mark, PatchRow, Patches, VISIBLE_ROWS, first_row},
};

/// The longest name kept. A longer one is cut.
pub const PROGRAM_NAME_LEN: usize = 24;

/// The programs an instrument stores, and the words for them.
#[derive(Debug)]
pub struct ProgramList {
    pub banks: &'static [Bank],
    /// What the bank filter reads when it shows them all.
    pub all: &'static str,
    /// Where the number and the name of a row start.
    pub number_x: i32,
    pub name_x: i32,
    pub confirm: ConfirmWords,
}

/// Banks need not be of the same length.
#[derive(Debug)]
pub struct Bank {
    /// What the bank filter reads.
    pub filter: &'static str,
    /// Before the number of a program.
    pub mark: &'static str,
    /// At most 255: on screen they count from 1, in a `u8`.
    pub programs: usize,
    /// Nothing can be saved into it.
    pub read_only: bool,
}

/// The question before a save: a line above the program and one below.
#[derive(Debug)]
pub struct ConfirmWords {
    pub title: &'static str,
    pub detail: &'static str,
}

// `inline(never)` below keeps one copy of what several places call: the screen's
// memory is small, and nothing here has a deadline.
impl ProgramList {
    /// Whether the numbers of its banks and programs fit. [`Nav::new`] does not
    /// compile for an instrument whose list does not.
    ///
    /// [`Nav::new`]: crate::nav::Nav::new
    pub(crate) const fn is_countable(&self) -> bool {
        let largest = u8::MAX as usize;
        let mut bank = 0;
        while bank < self.banks.len() {
            if self.banks[bank].programs > largest {
                return false;
            }
            bank += 1;
        }
        self.banks.len() <= largest
    }

    /// Programs before `bank`, or all of them from the last one on.
    #[inline(never)]
    fn before(&self, bank: usize) -> usize {
        let banks = self.banks.iter().take(bank);
        banks.map(|bank| bank.programs).sum()
    }

    /// The bank and number of a program counted over all banks.
    #[inline(never)]
    fn address(&self, id: usize) -> (u8, u8) {
        let mut number = id;
        for (bank, spec) in self.banks.iter().enumerate() {
            if number < spec.programs {
                return (bank as u8, number as u8);
            }
            number -= spec.programs;
        }
        (0, 0)
    }

    /// The other way round.
    #[inline(never)]
    fn position(&self, bank: u8, program: u8) -> usize {
        self.before(bank.into()) + usize::from(program)
    }

    pub(crate) fn mark(&self, bank: u8) -> &'static str {
        self.banks.get(usize::from(bank)).map_or("", |it| it.mark)
    }
}

pub type Rows<'a> = [PatchRow<'a>; VISIBLE_ROWS];

pub const NO_ROWS: Rows<'static> = [PatchRow {
    bank: "",
    program: 1,
    name: "",
    mark: None,
}; VISIBLE_ROWS];

pub struct PatchBrowser {
    list: &'static ProgramList,
    /// 0 shows every bank, else one of them, from 1.
    bank: usize,
    /// A row of the filtered list.
    cursor: usize,
    /// The program playing, counted over all banks, once it is known.
    loaded: Option<usize>,
    /// Whether it was changed since.
    edited: bool,
    /// Names read so far, by program.
    names: Vec<(usize, String<PROGRAM_NAME_LEN>), VISIBLE_ROWS>,
    /// Whether the host stores programs.
    actions: bool,
    /// Whether moving the cursor onto another program loads it.
    autoload: bool,
    /// The program a save waits to write over, from 0, until it is answered.
    confirming: Option<(u8, u8)>,
}

impl PatchBrowser {
    pub fn new(list: &'static ProgramList) -> Self {
        Self {
            list,
            bank: 0,
            cursor: 0,
            loaded: None,
            edited: false,
            names: Vec::new(),
            actions: false,
            autoload: false,
            confirming: None,
        }
    }

    pub fn turn_bank(&mut self, detents: i8) {
        self.bank = stepped(self.bank, detents, self.list.banks.len() + 1);
        self.cursor = 0;
    }

    /// The bank the list shows: 0 for every bank, else from 1.
    pub fn bank(&self) -> u8 {
        self.bank as u8
    }

    /// Shows `bank`: 0 for every bank, else from 1; one there is not is every
    /// bank. Returns whether that changed the list.
    pub fn set_bank(&mut self, bank: u8) -> bool {
        let bank = if usize::from(bank) <= self.list.banks.len() {
            usize::from(bank)
        } else {
            0
        };
        let changed = bank != self.bank;
        if changed {
            self.bank = bank;
            self.cursor = 0;
        }
        changed
    }

    pub fn set_actions(&mut self, actions: bool) {
        self.actions = actions;
    }

    pub fn actions(&self) -> bool {
        self.actions
    }

    pub fn autoloads(&self) -> bool {
        self.autoload
    }

    pub fn set_autoload(&mut self, on: bool) -> bool {
        core::mem::replace(&mut self.autoload, on) != on
    }

    /// Asks whether to save over the program under the cursor. `false` if its
    /// bank takes no saves.
    pub fn ask_to_save(&mut self) -> bool {
        let saves = self.can_save();
        if saves {
            self.confirming = Some(self.selected());
        }
        saves
    }

    #[inline(never)]
    fn can_save(&self) -> bool {
        let (bank, _) = self.selected();
        let bank = self.list.banks.get(usize::from(bank));
        self.actions && bank.is_some_and(|bank| !bank.read_only)
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// The program to save over, once it was confirmed.
    pub fn confirmed(&mut self) -> Option<(u8, u8)> {
        self.confirming.take()
    }

    pub fn cancel(&mut self) {
        self.confirming = None;
    }

    pub fn turn_cursor(&mut self, detents: i8) {
        self.cursor = stepped(self.cursor, detents, self.total());
    }

    /// The bank and program under the cursor, both from 0.
    #[inline(never)]
    pub fn selected(&self) -> (u8, u8) {
        self.list.address(self.first() + self.cursor)
    }

    /// The program playing changed. With `follow`, the cursor goes to it.
    pub fn set_loaded(&mut self, program: Option<(u8, u8)>, follow: bool) {
        self.loaded = program.map(|(bank, program)| self.list.position(bank, program));
        let Some((bank, program)) = program.filter(|_| follow) else {
            return;
        };
        match self.bank {
            0 => self.cursor = self.list.position(bank, program),
            shown if shown - 1 == usize::from(bank) => self.cursor = program.into(),
            _ => {}
        }
    }

    pub fn set_edited(&mut self, edited: bool) {
        self.edited = edited;
    }

    /// The first program in view whose name has not been read.
    pub fn missing_name(&self) -> Option<(u8, u8)> {
        self.visible()
            .find(|&id| self.name(id).is_none())
            .map(|id| self.list.address(id))
    }

    pub fn set_name(&mut self, bank: u8, program: u8, name: &str) {
        self.forget_name(bank, program);
        if self.names.is_full() {
            // Make room among those out of view.
            let visible = self.visible();
            let gone = self
                .names
                .iter()
                .position(|(stored, _)| !visible.clone().any(|id| id == *stored));
            self.names.swap_remove(gone.unwrap_or(0));
        }
        let id = self.list.position(bank, program);
        let _ = self.names.push((id, fit(name)));
    }

    /// The name of `bank` and `program` must be read again.
    #[inline(never)]
    pub fn forget_name(&mut self, bank: u8, program: u8) {
        let id = self.list.position(bank, program);
        self.names.retain(|&(stored, _)| stored != id);
    }

    /// The list. `playing` says whether the sequencer runs, for an instrument
    /// that has one.
    pub fn view<'a>(&'a self, rows: &'a mut Rows<'a>, playing: Option<bool>) -> Patches<'a> {
        let mut shown = 0;
        for (row, id) in rows.iter_mut().zip(self.visible()) {
            let (bank, program) = self.list.address(id);
            *row = PatchRow {
                bank: self.list.mark(bank),
                program: program + 1,
                name: self.name(id).unwrap_or(""),
                mark: (self.loaded == Some(id)).then_some(if self.edited {
                    Mark::Edited
                } else {
                    Mark::Loaded
                }),
            };
            shown += 1;
        }
        let confirm = self.confirming.map(|(bank, program)| Confirm {
            bank: self.list.mark(bank),
            program: program + 1,
            name: self.name(self.list.position(bank, program)).unwrap_or(""),
        });
        Patches {
            list: self.list,
            bank: self.bank.checked_sub(1),
            rows: &rows[..shown],
            cursor: self.cursor,
            total: self.total(),
            save: self.can_save(),
            actions: self.actions,
            playing,
            confirm,
        }
    }

    /// The programs of the rows on screen.
    #[inline(never)]
    fn visible(&self) -> impl Iterator<Item = usize> + Clone + use<> {
        let total = self.total();
        let top = first_row(self.cursor, total);
        let first = self.first() + top;
        first..first + (total - top).min(VISIBLE_ROWS)
    }

    fn name(&self, id: usize) -> Option<&str> {
        self.names
            .iter()
            .find(|(stored, _)| *stored == id)
            .map(|(_, name)| name.as_str())
    }

    /// Rows of the filtered list.
    #[inline(never)]
    fn total(&self) -> usize {
        match self.bank.checked_sub(1) {
            None => self.list.before(usize::MAX),
            Some(bank) => self.list.banks.get(bank).map_or(0, |bank| bank.programs),
        }
    }

    /// The program on the first row of the filtered list.
    fn first(&self) -> usize {
        self.list.before(self.bank.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        nav::patches::{Bank, ConfirmWords, NO_ROWS, PatchBrowser, ProgramList},
        views::patches::{Mark, VISIBLE_ROWS},
    };

    /// Twelve programs that are fixed and three that are not.
    static LIST: ProgramList = list(&[
        Bank {
            filter: "Fixed",
            mark: "F",
            programs: 12,
            read_only: true,
        },
        bank(3),
    ]);

    #[test]
    fn a_row_finds_its_program_across_banks_of_unequal_length() {
        let mut browser = PatchBrowser::new(&LIST);
        browser.turn_cursor(11);
        assert_eq!(browser.selected(), (0, 11));
        browser.turn_cursor(1);
        assert_eq!(browser.selected(), (1, 0));
        // The last program holds.
        browser.turn_cursor(100);
        assert_eq!(browser.selected(), (1, 2));

        browser.turn_bank(2);
        assert_eq!((browser.bank(), browser.selected()), (2, (1, 0)));
        browser.turn_cursor(100);
        assert_eq!(browser.selected(), (1, 2));
        assert!(browser.set_bank(9), "no such bank: all of them");
        assert_eq!((browser.bank(), browser.selected()), (0, (0, 0)));
    }

    #[test]
    fn the_rows_name_the_bank_the_program_and_what_plays() {
        let mut browser = PatchBrowser::new(&LIST);
        browser.set_loaded(Some((1, 1)), true);
        assert_eq!(browser.selected(), (1, 1));
        name_all(&mut browser);

        let mut rows = NO_ROWS;
        let view = browser.view(&mut rows, None);
        assert_eq!((view.total, view.cursor, view.bank), (15, 13, None));
        let last = view.rows.last().unwrap();
        assert_eq!((last.bank, last.program, last.name), ("O", 3, "bank 1"));
        let first = view.rows.first().unwrap();
        assert_eq!((first.bank, first.program, first.name), ("F", 6, "bank 0"));
        let playing = view.rows.iter().position(|row| row.mark.is_some());
        assert_eq!(playing, Some(VISIBLE_ROWS - 2));
        assert_eq!(view.rows[VISIBLE_ROWS - 2].mark, Some(Mark::Loaded));

        // A bank shorter than the screen.
        browser.set_bank(2);
        name_all(&mut browser);
        let mut rows = NO_ROWS;
        assert_eq!(browser.view(&mut rows, None).rows.len(), 3);
    }

    #[test]
    fn nothing_is_saved_into_a_bank_that_is_read_only() {
        let mut browser = PatchBrowser::new(&LIST);
        browser.turn_cursor(12);
        assert!(!browser.ask_to_save(), "the host stores no programs");

        browser.set_actions(true);
        browser.turn_cursor(-1);
        assert!(!browser.ask_to_save());
        assert!(!browser.is_confirming());
        let mut rows = NO_ROWS;
        assert!(!browser.view(&mut rows, None).save);

        browser.turn_cursor(1);
        assert!(browser.ask_to_save());
        let mut rows = NO_ROWS;
        let view = browser.view(&mut rows, None);
        assert!(view.save);
        let confirm = view.confirm.unwrap();
        assert_eq!((confirm.bank, confirm.program), ("O", 1));
        assert_eq!(browser.confirmed(), Some((1, 0)));
    }

    #[test]
    fn a_name_that_is_too_long_is_cut() {
        let mut browser = PatchBrowser::new(&LIST);
        browser.set_name(0, 0, "A name that is too long to be kept whole");
        let mut rows = NO_ROWS;
        let view = browser.view(&mut rows, None);
        assert_eq!(view.rows[0].name, "A name that is too long ");
    }

    #[test]
    fn the_largest_bank_counts_to_its_last_program() {
        static LARGEST: ProgramList = list(&[bank(255)]);
        assert!(LARGEST.is_countable());
        assert!(!list(&[const { bank(256) }]).is_countable());

        let mut browser = PatchBrowser::new(&LARGEST);
        browser.set_actions(true);
        browser.set_loaded(Some((0, 254)), true);
        assert!(browser.ask_to_save());
        let mut rows = NO_ROWS;
        let view = browser.view(&mut rows, None);
        assert_eq!(view.rows.last().unwrap().program, 255);
        assert_eq!(view.confirm.unwrap().program, 255);
    }

    const fn list(banks: &'static [Bank]) -> ProgramList {
        ProgramList {
            banks,
            all: "All",
            number_x: 20,
            name_x: 50,
            confirm: ConfirmWords {
                title: "Overwrite?",
                detail: "with this one",
            },
        }
    }

    const fn bank(programs: usize) -> Bank {
        Bank {
            filter: "Own",
            mark: "O",
            programs,
            read_only: false,
        }
    }

    fn name_all(browser: &mut PatchBrowser) {
        while let Some((bank, program)) = browser.missing_name() {
            browser.set_name(bank, program, if bank == 0 { "bank 0" } else { "bank 1" });
        }
    }
}
