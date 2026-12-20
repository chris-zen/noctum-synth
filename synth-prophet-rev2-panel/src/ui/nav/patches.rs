//! The patch browser: the bank filter, the cursor, the program playing and the
//! names of those in view.

use heapless::Vec;
use synth_prophet::rev2::PatchName;

use crate::ui::{
    nav::parameters::stepped,
    views::patches::{Confirm, Mark, PatchRow, Patches, VISIBLE_ROWS, first_row},
};

const BANKS: usize = 8;
const PROGRAMS: usize = 128;

pub(crate) type Rows<'a> = [PatchRow<'a>; VISIBLE_ROWS];

pub(crate) const NO_ROWS: Rows<'static> = [PatchRow {
    bank: 1,
    program: 1,
    name: "",
    mark: None,
}; VISIBLE_ROWS];

/// The stored program that plays.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Loaded {
    /// Goes up every time another program is taken, so that taking the same one
    /// again counts too.
    pub count: u16,
    /// Bank and program, from 0; none when what plays is not a stored one.
    pub program: Option<(u8, u8)>,
    /// Whether it was changed since, on the front panel or over MIDI.
    pub edited: bool,
}

#[derive(Default)]
pub(crate) struct PatchBrowser {
    /// 0 shows every bank, else one of 1 to 8.
    bank: usize,
    /// A row of the filtered list.
    cursor: usize,
    /// The program playing, counted over all banks, once it is known.
    loaded: Option<usize>,
    /// Whether it was changed since.
    edited: bool,
    /// Names read so far, by program.
    names: Vec<(usize, PatchName), VISIBLE_ROWS>,
    /// Whether the host stores programs.
    actions: bool,
    /// Whether moving the cursor onto another program loads it.
    autoload: bool,
    /// The program a save waits to write over, from 0, until it is answered.
    confirming: Option<(u8, u8)>,
}

impl PatchBrowser {
    pub(crate) fn turn_bank(&mut self, detents: i8) {
        self.bank = stepped(self.bank, detents, BANKS + 1);
        self.cursor = 0;
    }

    /// The bank the list shows: 0 for every bank, else 1 to 8.
    pub(crate) fn bank(&self) -> u8 {
        self.bank as u8
    }

    /// Shows `bank`: 0 for every bank, else 1 to 8; anything else is every
    /// bank. Returns whether that changed the list.
    pub(crate) fn set_bank(&mut self, bank: u8) -> bool {
        let bank = if usize::from(bank) <= BANKS {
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

    pub(crate) fn set_actions(&mut self, actions: bool) {
        self.actions = actions;
    }

    pub(crate) fn actions(&self) -> bool {
        self.actions
    }

    pub(crate) fn autoloads(&self) -> bool {
        self.autoload
    }

    pub(crate) fn set_autoload(&mut self, on: bool) -> bool {
        core::mem::replace(&mut self.autoload, on) != on
    }

    /// Asks whether to save over the program under the cursor.
    pub(crate) fn ask_to_save(&mut self) {
        self.confirming = Some(self.selected());
    }

    pub(crate) fn is_confirming(&self) -> bool {
        self.confirming.is_some()
    }

    /// The program to save over, once it was confirmed.
    pub(crate) fn confirmed(&mut self) -> Option<(u8, u8)> {
        self.confirming.take()
    }

    pub(crate) fn cancel(&mut self) {
        self.confirming = None;
    }

    pub(crate) fn turn_cursor(&mut self, detents: i8) {
        self.cursor = stepped(self.cursor, detents, self.total());
    }

    /// The bank and program under the cursor, both from 0.
    pub(crate) fn selected(&self) -> (u8, u8) {
        address(self.program_at(self.cursor))
    }

    /// The program playing changed. With `follow`, the cursor goes to it.
    pub(crate) fn set_loaded(&mut self, program: Option<(u8, u8)>, follow: bool) {
        self.loaded =
            program.map(|(bank, program)| usize::from(bank) * PROGRAMS + usize::from(program));
        let Some(id) = self.loaded.filter(|_| follow) else {
            return;
        };
        match self.bank {
            0 => self.cursor = id,
            bank if bank - 1 == id / PROGRAMS => self.cursor = id % PROGRAMS,
            _ => {}
        }
    }

    pub(crate) fn set_edited(&mut self, edited: bool) {
        self.edited = edited;
    }

    /// The first program in view whose name has not been read.
    pub(crate) fn missing_name(&self) -> Option<(u8, u8)> {
        self.visible()
            .find(|&id| self.name(id).is_none())
            .map(address)
    }

    pub(crate) fn set_name(&mut self, bank: u8, program: u8, name: &PatchName) {
        let id = usize::from(bank) * PROGRAMS + usize::from(program);
        self.names.retain(|&(stored, _)| stored != id);
        if self.names.is_full() {
            // Make room among those out of view.
            let visible = self.visible();
            let gone = self
                .names
                .iter()
                .position(|(stored, _)| !visible.clone().any(|id| id == *stored));
            self.names.swap_remove(gone.unwrap_or(0));
        }
        let _ = self.names.push((id, name.clone()));
    }

    /// The name of `bank` and `program` must be read again.
    pub(crate) fn forget_name(&mut self, bank: u8, program: u8) {
        let id = usize::from(bank) * PROGRAMS + usize::from(program);
        self.names.retain(|&(stored, _)| stored != id);
    }

    pub(crate) fn view<'a>(&'a self, rows: &'a mut Rows<'a>, playing: bool) -> Patches<'a> {
        let total = self.total();
        let cursor_row = self.cursor;
        let mut shown = 0;
        for (row, id) in rows.iter_mut().zip(self.visible()) {
            let (bank, program) = address(id);
            *row = PatchRow {
                bank: bank + 1,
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
            bank: bank + 1,
            program: program + 1,
            name: self
                .name(usize::from(bank) * PROGRAMS + usize::from(program))
                .unwrap_or(""),
        });
        Patches {
            bank: (self.bank > 0).then_some(self.bank as u8),
            rows: &rows[..shown],
            cursor: cursor_row,
            total,
            actions: self.actions,
            playing,
            confirm,
        }
    }

    /// The programs of the rows on screen.
    fn visible(&self) -> impl Iterator<Item = usize> + Clone + use<> {
        let total = self.total();
        let top = first_row(self.cursor, total);
        let first = self.program_at(top);
        first..first + (total - top).min(VISIBLE_ROWS)
    }

    fn name(&self, id: usize) -> Option<&str> {
        self.names
            .iter()
            .find(|(stored, _)| *stored == id)
            .map(|(_, name)| name.as_str())
    }

    fn total(&self) -> usize {
        match self.bank {
            0 => BANKS * PROGRAMS,
            _ => PROGRAMS,
        }
    }

    /// The program on row `row` of the filtered list.
    fn program_at(&self, row: usize) -> usize {
        match self.bank {
            0 => row,
            bank => (bank - 1) * PROGRAMS + row,
        }
    }
}

/// The bank and program of a program counted over all banks.
fn address(id: usize) -> (u8, u8) {
    ((id / PROGRAMS) as u8, (id % PROGRAMS) as u8)
}
