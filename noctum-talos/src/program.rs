//! A kit with the patterns of the sequencer.

use noctum_core::sequencer::{KeySettings, Pattern, PatternBank, PatternRow, RowSettings};

use crate::kit::{Kit, VOICES};

/// The note of the row that plays the first voice; the others follow. It says nothing
/// about MIDI, for which each voice has a note of its own.
pub const FIRST_ROW_NOTE: u8 = 36;

/// A kit with the patterns that play it. It is for hosts with
/// plenty of memory: the engine takes the two apart.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub kit: Kit,
    pub patterns: PatternBank,
}

impl Default for Program {
    fn default() -> Self {
        Kit::default().into()
    }
}

/// With one pattern of [`drum_pattern`].
impl From<Kit> for Program {
    fn from(kit: Kit) -> Self {
        Self {
            kit,
            patterns: drum_pattern().into(),
        }
    }
}

/// A pattern with an empty row for each voice.
pub fn drum_pattern() -> Pattern {
    let mut pattern = Pattern::default();
    for voice in 0..VOICES {
        // Every build has room for eight rows.
        let _ = pattern.rows.push(PatternRow::new(drum_row(voice)));
    }
    pattern
}

/// The settings of a new row for `voice`.
pub fn drum_row(voice: usize) -> RowSettings {
    RowSettings::for_drum(FIRST_ROW_NOTE + voice as u8)
}

/// The voice that a row with `note` plays, if it plays one.
pub fn voice_of_row(note: u8) -> Option<usize> {
    let voice = usize::from(note.checked_sub(FIRST_ROW_NOTE)?);
    (voice < VOICES).then_some(voice)
}

/// Takes from patterns what they say about keys. Keys play drums here, so a pattern that
/// waits for them would never play.
pub fn free_from_keys(patterns: &mut PatternBank) {
    for pattern in 0..patterns.patterns().len() {
        if let Some(pattern) = patterns.get_mut(pattern as u8) {
            pattern.keys = KeySettings::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::RowKind;

    use super::*;

    #[test]
    fn a_new_pattern_has_a_row_for_each_voice() {
        let pattern = drum_pattern();
        for (voice, row) in pattern.rows.iter().enumerate() {
            let RowKind::Note { note, fixed } = row.settings.kind else {
                panic!("not a note row");
            };
            assert_eq!((voice_of_row(note), fixed), (Some(voice), true));
        }
        assert_eq!(pattern.rows.len(), VOICES);
        for note in [0, 35, 44, 127] {
            assert_eq!(voice_of_row(note), None);
        }
    }
}
