//! The banks of Hesper and the words of its patches view.

use noctum_panel::nav::patches::{Bank, ConfirmWords, ProgramList};

pub(crate) static PROGRAMS: ProgramList = ProgramList {
    banks: &[
        bank("Bank 1", "01"),
        bank("Bank 2", "02"),
        bank("Bank 3", "03"),
        bank("Bank 4", "04"),
        bank("Bank 5", "05"),
        bank("Bank 6", "06"),
        bank("Bank 7", "07"),
        bank("Bank 8", "08"),
    ],
    all: "Bank All",
    number_x: 28,
    name_x: 56,
    confirm: ConfirmWords {
        title: "Overwrite this program?",
        detail: "with the patch that plays",
    },
};

const fn bank(filter: &'static str, mark: &'static str) -> Bank {
    Bank {
        filter,
        mark,
        programs: 128,
        read_only: false,
    }
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::PatchName;
    use noctum_panel::nav::patches::PROGRAM_NAME_LEN;

    #[test]
    fn a_program_name_is_kept_whole() {
        assert!(PatchName::new().capacity() <= PROGRAM_NAME_LEN);
    }
}
