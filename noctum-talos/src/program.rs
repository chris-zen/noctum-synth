//! A kit with the patterns of the sequencer.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use noctum_core::sequencer::{KeySettings, Pattern, PatternBank, PatternRow, RowKind, RowSettings};

use crate::kit::{Kit, VOICES};

/// The note of the row that plays the first voice; the others follow. It says nothing
/// about MIDI, for which each voice has a note of its own.
pub const FIRST_ROW_NOTE: u8 = 36;

/// A kit with the patterns that play it, as a file holds them. It is for hosts with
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
    RowSettings {
        kind: RowKind::Note {
            note: FIRST_ROW_NOTE + voice as u8,
            fixed: true,
        },
        ..RowSettings::default()
    }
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

/// The version of a file that this build writes, and the only one it reads.
#[cfg(feature = "serde")]
pub const PROGRAM_SCHEMA_VERSION: u8 = 1;

/// A program as a file holds it.
#[cfg(feature = "serde")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgramFile {
    schema_version: u8,
    kit: Kit,
    #[serde(default)]
    patterns: PatternBank,
}

#[cfg(feature = "serde")]
impl From<&Program> for ProgramFile {
    fn from(program: &Program) -> Self {
        Self {
            schema_version: PROGRAM_SCHEMA_VERSION,
            kit: program.kit,
            patterns: program.patterns.clone(),
        }
    }
}

#[cfg(feature = "serde")]
impl ProgramFile {
    /// The program with its values in range, or `None` for a version that this build
    /// does not know.
    pub fn into_program(self) -> Option<Program> {
        let Self {
            schema_version,
            kit,
            mut patterns,
        } = self;
        if schema_version != PROGRAM_SCHEMA_VERSION {
            return None;
        }
        patterns.validate();
        free_from_keys(&mut patterns);
        Some(Program {
            kit: kit.validated(),
            patterns,
        })
    }
}

#[cfg(test)]
mod tests {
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

    #[cfg(feature = "serde")]
    #[test]
    fn a_program_comes_back_from_its_file() {
        use noctum_core::sequencer::RunMode;

        use crate::model::Model;

        let mut program = Program::default();
        program.kit.voices[2].change_model(Model::Bar);
        program.kit.bpm = 97.5;
        program.patterns.selected_mut().rows[3].note_steps_mut()[5].on = true;
        let text = serde_json::to_string(&ProgramFile::from(&program)).unwrap();
        assert!(text.contains("\"model\":\"bar\""), "{text}");
        let read = |text: &str| {
            serde_json::from_str::<ProgramFile>(text)
                .unwrap()
                .into_program()
        };
        assert_eq!(read(&text), Some(program.clone()));

        let newer = text.replace("\"schema_version\":1", "\"schema_version\":2");
        assert_eq!(read(&newer), None);

        program.patterns.selected_mut().keys.run = RunMode::KeyStep;
        let text = serde_json::to_string(&ProgramFile::from(&program)).unwrap();
        assert_eq!(
            read(&text).unwrap().patterns.selected().keys,
            KeySettings::default()
        );
    }
}
