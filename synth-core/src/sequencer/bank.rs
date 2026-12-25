//! The patterns that a layer can play, one at a time.

use core::{mem::MaybeUninit, ptr::addr_of_mut};

use crate::sequencer::{Pattern, PatternEdit};

/// Patterns a bank can have. Without the `large-patterns` feature it has room
/// for what a layer of a Prophet Rev2 program holds: a gated and a polyphonic
/// sequence.
pub const MAX_PATTERNS: usize = if cfg!(feature = "large-patterns") {
    16
} else {
    2
};

/// Large patterns are only for hosts with a heap, where a bank takes no more
/// memory than the patterns in it.
#[cfg(feature = "large-patterns")]
pub(super) type PatternList = alloc::vec::Vec<Pattern>;
#[cfg(not(feature = "large-patterns"))]
pub(super) type PatternList = heapless::Vec<Pattern, MAX_PATTERNS>;

/// At least one pattern, and which of them is selected.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternBank {
    list: PatternList,
    selected: u8,
}

impl PatternBank {
    /// Makes a bank with one empty pattern where it stays, without a copy on the
    /// stack.
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let this = slot.as_mut_ptr();
        // SAFETY: the pointers are to the fields of `slot`. The list is written
        // before a reference to it is made, has room for the pattern, and gets
        // its length once every field of the pattern is written.
        unsafe {
            addr_of_mut!((*this).selected).write(0);
            addr_of_mut!((*this).list).write(PatternList::new());
            let list = &mut *addr_of_mut!((*this).list);
            #[cfg(feature = "large-patterns")]
            list.reserve_exact(1);
            Pattern::init_at(list.as_mut_ptr());
            list.set_len(1);
            slot.assume_init_mut()
        }
    }

    /// A bank of these patterns, without those it has no room for.
    pub fn from_patterns(patterns: impl IntoIterator<Item = Pattern>, selected: u8) -> Self {
        let mut list: PatternList = patterns.into_iter().take(MAX_PATTERNS).collect();
        if list.is_empty() {
            insert(&mut list, 0, Pattern::default());
        }
        let selected = selected.min(list.len() as u8 - 1);
        Self { list, selected }
    }

    /// Leaves one empty pattern, in place.
    pub fn clear(&mut self) {
        self.list.truncate(1);
        self.list[0].clear();
        self.selected = 0;
    }

    /// Makes room for as many patterns as a bank can have, so that no edit
    /// allocates memory. For a bank that goes to an audio thread.
    pub fn reserve(&mut self) {
        #[cfg(feature = "large-patterns")]
        self.list.reserve_exact(MAX_PATTERNS - self.list.len());
    }

    /// Never empty.
    pub fn patterns(&self) -> &[Pattern] {
        &self.list
    }

    pub fn get(&self, pattern: u8) -> Option<&Pattern> {
        self.list.get(usize::from(pattern))
    }

    pub fn get_mut(&mut self, pattern: u8) -> Option<&mut Pattern> {
        self.list.get_mut(usize::from(pattern))
    }

    pub fn selected_index(&self) -> u8 {
        self.selected
    }

    pub fn selected(&self) -> &Pattern {
        &self.list[usize::from(self.selected)]
    }

    pub fn selected_mut(&mut self) -> &mut Pattern {
        &mut self.list[usize::from(self.selected)]
    }

    pub fn is_full(&self) -> bool {
        self.list.len() == MAX_PATTERNS
    }

    /// Whether any pattern has a row.
    pub fn has_rows(&self) -> bool {
        self.list.iter().any(|pattern| !pattern.rows.is_empty())
    }

    /// Whether it is as a new one, so that a file can leave it out.
    pub fn is_empty(&self) -> bool {
        self.list.len() == 1 && self.list[0].is_empty()
    }

    /// Applies an edit and returns whether there was a place for it.
    pub fn apply(&mut self, edit: BankEdit) -> bool {
        match edit {
            BankEdit::Pattern { pattern, edit } => {
                let pattern = self.get_mut(pattern);
                pattern.is_some_and(|pattern| pattern.apply(edit))
            }
            BankEdit::Insert { pattern } => {
                if usize::from(pattern) > self.list.len() || self.is_full() {
                    return false;
                }
                insert_empty(&mut self.list, pattern);
                self.selected += u8::from(pattern <= self.selected);
                true
            }
            BankEdit::Duplicate { pattern } => {
                if usize::from(pattern) >= self.list.len() || self.is_full() {
                    return false;
                }
                insert_copy(&mut self.list, pattern);
                self.selected += u8::from(pattern < self.selected);
                true
            }
            BankEdit::Remove { pattern } => {
                if usize::from(pattern) >= self.list.len() || self.list.len() == 1 {
                    return false;
                }
                remove(&mut self.list, pattern);
                let last = self.list.len() as u8 - 1;
                self.selected -= u8::from(pattern < self.selected);
                self.selected = self.selected.min(last);
                true
            }
            BankEdit::Move { pattern, to } => {
                let last = self.list.len() as u8 - 1;
                if pattern.max(to) > last {
                    return false;
                }
                let (from, place) = (usize::from(pattern), usize::from(to));
                if from < place {
                    self.list[from..=place].rotate_left(1);
                } else {
                    self.list[place..=from].rotate_right(1);
                }
                self.selected = place_after_move(self.selected, pattern, to);
                true
            }
            BankEdit::Select { pattern, .. } => {
                let exists = usize::from(pattern) < self.list.len();
                if exists {
                    self.selected = pattern;
                }
                exists
            }
        }
    }

    /// Brings every value into range, for patterns from outside.
    pub fn validate(&mut self) {
        self.list.iter_mut().for_each(Pattern::validate);
    }

    /// As [`Pattern::validate_settings`], for each pattern.
    pub fn validate_settings(&mut self) {
        self.list.iter_mut().for_each(Pattern::validate_settings);
    }

    /// Calls `f` with edits that turn this bank into `target`, in order.
    pub fn edits_to(&self, target: &Self, mut f: impl FnMut(BankEdit)) {
        // The patterns that differ lie between those that both start and end
        // with.
        let (old, new) = (self.patterns(), target.patterns());
        let shorter = old.len().min(new.len());
        let start = (0..shorter)
            .take_while(|&index| old[index] == new[index])
            .count();
        let end = (0..shorter - start)
            .take_while(|&index| old[old.len() - 1 - index] == new[new.len() - 1 - index])
            .count();
        let old = &old[start..old.len() - end];
        let new = &new[start..new.len() - end];
        // Where the edits so far leave the selection.
        let mut selected = usize::from(self.selected);
        for index in (new.len()..old.len()).rev() {
            let pattern = start + index;
            f(BankEdit::Remove {
                pattern: pattern as u8,
            });
            selected -= usize::from(pattern < selected);
            selected = selected.min(start + index + end - 1);
        }
        let empty = Pattern::default();
        for (index, pattern) in new.iter().enumerate() {
            let place = (start + index) as u8;
            let before = old.get(index);
            if before.is_none() {
                f(BankEdit::Insert { pattern: place });
                selected += usize::from(usize::from(place) <= selected);
            }
            before.unwrap_or(&empty).edits_to(pattern, |edit| {
                f(BankEdit::Pattern {
                    pattern: place,
                    edit,
                });
            });
        }
        if selected != usize::from(target.selected) {
            f(BankEdit::Select {
                pattern: target.selected,
                now: false,
            });
        }
    }
}

impl Default for PatternBank {
    fn default() -> Self {
        Self::from_patterns([], 0)
    }
}

impl From<Pattern> for PatternBank {
    fn from(pattern: Pattern) -> Self {
        Self::from_patterns([pattern], 0)
    }
}

/// A small change to a bank or to one of its patterns, which count from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankEdit {
    Pattern {
        pattern: u8,
        edit: PatternEdit,
    },
    /// Puts an empty pattern before pattern `pattern`, or after the last one.
    /// The selection stays with its pattern.
    Insert {
        pattern: u8,
    },
    /// Puts a copy after the pattern.
    Duplicate {
        pattern: u8,
    },
    /// The next one is selected instead, or the one before the last. The only
    /// pattern stays.
    Remove {
        pattern: u8,
    },
    /// Takes the pattern to place `to`. The selection stays with its pattern.
    Move {
        pattern: u8,
        to: u8,
    },
    /// Chooses the pattern to play: at the end of the loop, or `now`.
    Select {
        pattern: u8,
        now: bool,
    },
}

/// Where the pattern at `place` is after the one at `from` moved to `to`.
pub(super) fn place_after_move(place: u8, from: u8, to: u8) -> u8 {
    if place == from {
        to
    } else if from < place && place <= to {
        place - 1
    } else if to <= place && place < from {
        place + 1
    } else {
        place
    }
}

// A pattern is large. These keep it off the stack of whoever takes an edit.

#[inline(never)]
fn insert_empty(list: &mut PatternList, pattern: u8) {
    insert(list, pattern, Pattern::default());
}

#[inline(never)]
fn insert_copy(list: &mut PatternList, pattern: u8) {
    let copy = list[usize::from(pattern)].clone();
    insert(list, pattern + 1, copy);
}

#[inline(never)]
fn remove(list: &mut PatternList, pattern: u8) {
    list.remove(usize::from(pattern));
}

#[cfg(feature = "large-patterns")]
fn insert(list: &mut PatternList, place: u8, pattern: Pattern) {
    list.insert(usize::from(place), pattern);
}

/// The caller made sure that there is room.
#[cfg(not(feature = "large-patterns"))]
fn insert(list: &mut PatternList, place: u8, pattern: Pattern) {
    let _ = list.insert(usize::from(place), pattern);
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::sequencer::RowSettings;

    use super::*;

    #[test]
    fn a_bank_made_in_place_has_one_empty_pattern() {
        let mut slot = MaybeUninit::uninit();
        let bank = PatternBank::init_in_place(&mut slot);
        assert_eq!(*bank, PatternBank::default());
        assert!(bank.is_empty());
        assert!(!bank.has_rows());
        // SAFETY: it was made above and is not used again.
        unsafe { slot.assume_init_drop() };
    }

    #[test]
    fn the_selection_stays_with_its_pattern() {
        let mut bank = bank(&[50, 51], 1);
        assert!(bank.apply(BankEdit::Remove { pattern: 0 }));
        assert_eq!((notes(&bank), bank.selected_index()), ([51].into(), 0));
        assert!(!bank.apply(BankEdit::Remove { pattern: 0 }), "the only one");
        assert!(bank.apply(BankEdit::Insert { pattern: 0 }));
        assert_eq!((notes(&bank), bank.selected_index()), ([0, 51].into(), 1));
        assert!(bank.apply(BankEdit::Remove { pattern: 1 }));
        assert_eq!((notes(&bank), bank.selected_index()), ([0].into(), 0));
    }

    #[test]
    fn a_moved_pattern_keeps_the_selection_where_it_was() {
        let count = MAX_PATTERNS.min(4) as u8;
        let list: Vec<u8> = (0..count).map(|index| 50 + index).collect();
        for (pattern, to, selected) in (0..count)
            .flat_map(|from| (0..count).map(move |to| (from, to)))
            .flat_map(|(from, to)| (0..count).map(move |selected| (from, to, selected)))
        {
            let mut bank = bank(&list, selected);
            assert!(bank.apply(BankEdit::Move { pattern, to }));
            let mut expected = list.clone();
            let moved = expected.remove(pattern.into());
            expected.insert(to.into(), moved);
            assert_eq!(notes(&bank), expected);
            let played = notes(&bank)[usize::from(bank.selected_index())];
            assert_eq!(played, list[usize::from(selected)]);
            assert!(!bank.apply(BankEdit::Move { pattern, to: count }));
        }
    }

    #[test]
    fn a_copy_goes_after_its_pattern_and_a_full_bank_takes_none() {
        let mut bank = bank(&[50], 0);
        for _ in 1..MAX_PATTERNS {
            assert!(bank.apply(BankEdit::Duplicate { pattern: 0 }));
        }
        assert_eq!(notes(&bank), [50; MAX_PATTERNS]);
        assert_eq!(bank.selected_index(), 0);
        assert!(!bank.apply(BankEdit::Duplicate { pattern: 0 }));
        assert!(!bank.apply(BankEdit::Insert { pattern: 0 }));
        let missing = MAX_PATTERNS as u8;
        assert!(!bank.apply(BankEdit::Select {
            pattern: missing,
            now: true,
        }));
    }

    #[test]
    fn edits_lead_from_any_bank_to_any_other() {
        let mut banks = Vec::new();
        for list in [&[50][..], &[51], &[50, 51], &[51, 50], &[0, 50]] {
            for selected in 0..list.len() {
                banks.push(bank(list, selected as u8));
            }
        }
        if MAX_PATTERNS > 4 {
            for list in [&[50, 51, 52, 53][..], &[50, 53], &[52, 51, 50], &[1, 50, 2]] {
                for selected in 0..list.len() {
                    banks.push(bank(list, selected as u8));
                }
            }
        }
        for from in &banks {
            for to in &banks {
                let mut result = from.clone();
                from.edits_to(to, |edit| assert!(result.apply(edit), "{edit:?}"));
                assert!(result == *to, "{:?} to {:?}", notes(from), notes(to));
            }
        }
    }

    /// Patterns with a row for each note, or an empty one for note 0.
    fn bank(notes: &[u8], selected: u8) -> PatternBank {
        let patterns = notes.iter().map(|&note| {
            let mut pattern = Pattern::default();
            if note > 0 {
                pattern.apply(PatternEdit::InsertRow {
                    row: 0,
                    settings: RowSettings::for_note(note),
                });
            }
            pattern
        });
        PatternBank::from_patterns(patterns, selected)
    }

    fn notes(bank: &PatternBank) -> Vec<u8> {
        use crate::sequencer::RowKind;
        let first = |pattern: &Pattern| match pattern.rows.first()?.settings.kind {
            RowKind::Note { note, .. } => Some(note),
            RowKind::Gate | RowKind::Param(_) => None,
        };
        let patterns = bank.patterns().iter();
        patterns.map(|it| first(it).unwrap_or(0)).collect()
    }
}
