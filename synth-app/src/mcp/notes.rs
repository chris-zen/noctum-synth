//! Note names for MCP tools.
//!
//! Tools use scientific pitch notation, where middle C is `C4` = MIDI 60, because
//! that is what most musicians and language models assume. The app's sequencer
//! editor uses Prophet naming instead (`C0` = MIDI 0, so middle C reads `C5`);
//! replies always include the MIDI number so either side can check.

use serde_json::Value;

const SHARP_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Parses a MIDI note number or a name such as `E2`, `F#3`, `Bb4`, or `C-1`.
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

/// Parses a note name (`C4` = 60) or a decimal MIDI number given as text.
pub fn parse_note_name(text: &str) -> Result<u8, String> {
    let trimmed = text.trim();
    if let Ok(number) = trimmed.parse::<u8>() {
        return (number <= 127)
            .then_some(number)
            .ok_or_else(|| format!("Note number must be 0-127, got {number}"));
    }
    let invalid = || format!("Cannot read note {text:?}; use names like C4 (middle C), F#2, Bb3");
    let mut chars = trimmed.chars();
    let letter = chars.next().ok_or_else(invalid)?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return Err(invalid()),
    };
    let rest = chars.as_str();
    let (accidental, octave_text) = match rest.chars().next() {
        Some('#' | '♯') => (1, &rest[rest.chars().next().unwrap().len_utf8()..]),
        Some('b' | '♭') => (-1, &rest[rest.chars().next().unwrap().len_utf8()..]),
        _ => (0, rest),
    };
    let octave: i32 = octave_text.trim().parse().map_err(|_| invalid())?;
    let midi = (octave + 1) * 12 + base + accidental;
    u8::try_from(midi)
        .ok()
        .filter(|note| *note <= 127)
        .ok_or_else(|| format!("Note {text:?} is outside MIDI 0-127"))
}

/// Name of a MIDI note with sharps, `C4` = 60.
pub fn note_name(note: u8) -> String {
    let octave = i32::from(note) / 12 - 1;
    format!("{}{octave}", SHARP_NAMES[usize::from(note % 12)])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::mcp::notes::{note_name, parse_note, parse_note_name};

    #[test]
    fn names_use_middle_c_four() {
        assert_eq!(parse_note_name("C4").unwrap(), 60);
        assert_eq!(parse_note_name("A4").unwrap(), 69);
        assert_eq!(parse_note_name("e2").unwrap(), 40);
        assert_eq!(parse_note_name("F#3").unwrap(), 54);
        assert_eq!(parse_note_name("Bb3").unwrap(), 58);
        assert_eq!(parse_note_name("C-1").unwrap(), 0);
        assert_eq!(parse_note_name("G9").unwrap(), 127);
        assert!(parse_note_name("G#9").is_err());
        assert!(parse_note_name("H2").is_err());
        assert!(parse_note_name("C").is_err());
    }

    #[test]
    fn numbers_and_text_numbers_are_accepted() {
        assert_eq!(parse_note(&json!(64)).unwrap(), 64);
        assert_eq!(parse_note(&json!("64")).unwrap(), 64);
        assert!(parse_note(&json!(128)).is_err());
        assert!(parse_note(&json!(true)).is_err());
    }

    #[test]
    fn names_round_trip() {
        for note in 0..=127 {
            assert_eq!(parse_note_name(&note_name(note)).unwrap(), note);
        }
        assert_eq!(note_name(60), "C4");
        assert_eq!(note_name(61), "C#4");
    }
}
