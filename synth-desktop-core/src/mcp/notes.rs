//! Note arguments of MCP tools.
//!
//! Names use [`NoteNaming::Keyboard`] (`C3` = middle C = MIDI 60), like the rest
//! of the app. Replies always carry the MIDI number beside any name.

use serde_json::Value;

use crate::note_name::NoteNaming;

/// Parses a MIDI note number or a name such as `E2`, `F#3`, `Bb4`, or `C-2`.
pub fn parse_note(raw: &Value) -> Result<u8, String> {
    match raw {
        Value::Number(number) => number
            .as_u64()
            .filter(|note| *note <= 127)
            .map(|note| note as u8)
            .ok_or_else(|| format!("Note number must be 0-127, got {number}")),
        Value::String(text) => parse_note_name(text),
        _ => Err(format!("Expected a note name or MIDI number, got {raw}")),
    }
}

/// Parses a note name (`C3` = 60) or a decimal MIDI number given as text.
pub fn parse_note_name(text: &str) -> Result<u8, String> {
    if let Ok(number) = text.trim().parse::<u8>() {
        return (number <= 127)
            .then_some(number)
            .ok_or_else(|| format!("Note number must be 0-127, got {number}"));
    }
    NoteNaming::Keyboard.parse(text).ok_or_else(|| {
        format!(
            "Cannot read note {text:?}; use MIDI 0-127 or names from C-2 to G8, \
             where C3 is middle C"
        )
    })
}

/// Name of a MIDI note, `C3` = 60.
pub fn note_name(note: u8) -> String {
    NoteNaming::Keyboard.name(i32::from(note))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::{
        mcp::notes::{note_name, parse_note, parse_note_name},
        note_name::NoteNaming,
    };

    #[test]
    fn names_use_middle_c_three() {
        assert_eq!(parse_note_name("C3").unwrap(), 60);
        assert_eq!(parse_note_name("C4").unwrap(), 72);
        assert_eq!(note_name(60), "C3");
        assert_eq!(parse_note_name("C-2").unwrap(), 0);
        assert_eq!(parse_note_name("G8").unwrap(), 127);
        assert!(parse_note_name("G#8").is_err());
        assert!(parse_note_name("H2").is_err());
    }

    #[test]
    fn numbers_and_text_numbers_are_accepted() {
        assert_eq!(parse_note(&json!(64)).unwrap(), 64);
        assert_eq!(parse_note(&json!("64")).unwrap(), 64);
        assert!(parse_note(&json!(128)).is_err());
        assert!(parse_note(&json!(true)).is_err());
    }

    #[test]
    fn tools_read_the_names_the_ui_shows() {
        for note in 0..=127 {
            let shown = NoteNaming::Keyboard.name(i32::from(note));
            assert_eq!(note_name(note), shown);
            assert_eq!(parse_note_name(&shown).unwrap(), note);
        }
    }
}
