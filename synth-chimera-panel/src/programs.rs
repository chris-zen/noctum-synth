//! The stored patches: the factory's, which are read-only, and the user's slots.

use synth_chimera::FACTORY_PATCHES;
use synth_panel::nav::patches::{Bank, ConfirmWords, ProgramList};

/// Slots of the user's.
const USER_SLOTS: usize = 128;

/// Bank 0 is the factory and bank 1 the user's, as Bank Select counts them.
pub(crate) const PROGRAMS: ProgramList = ProgramList {
    banks: &[
        Bank {
            filter: "Factory",
            mark: "F",
            programs: FACTORY_PATCHES.len(),
            read_only: true,
        },
        Bank {
            filter: "User",
            mark: "U",
            programs: USER_SLOTS,
            read_only: false,
        },
    ],
    all: "All",
    number_x: 24,
    name_x: 56,
    confirm: ConfirmWords {
        title: "Overwrite this patch?",
        detail: "with the sound that plays",
    },
};
