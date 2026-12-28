//! Note names, numbered the way the Prophet Rev2 numbers them or the usual way.
//!
//! Only the octave label differs between the two numberings; MIDI note numbers
//! are never shifted, and middle C is always 60.

const SHARP_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// How octaves are numbered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteNaming {
    /// Middle C is `C3` and note 0 is `C-2`, as in the Rev2 split point range
    /// (`C-2...C8`). Used everywhere except where [`Self::Panel`] applies.
    Keyboard,
    /// Note 0 is `C0`, so middle C is `C5`. The Rev2 polyphonic sequencer
    /// (`C0 - G10`) and the Osc Freq knob number their values this way.
    Panel,
    /// Middle C is `C4` and 440 Hz is `A4`: the usual convention, for naming
    /// an audio frequency rather than a key.
    Concert,
}

impl NoteNaming {
    /// Name of a note number, with sharps. Numbers outside MIDI 0-127 are named
    /// by the same rule.
    pub fn name(self, note: i32) -> String {
        let pitch_class = SHARP_NAMES[note.rem_euclid(12) as usize];
        format!("{pitch_class}{}", note.div_euclid(12) + self.first_octave())
    }

    /// Reads a name such as `E2`, `F#3`, `Bb4` or `C-1` as a MIDI note number.
    pub fn parse(self, text: &str) -> Option<u8> {
        let mut chars = text.trim().chars();
        let base = match chars.next()?.to_ascii_uppercase() {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let rest = chars.as_str();
        let (accidental, octave) = if let Some(octave) = rest.strip_prefix(['#', '♯']) {
            (1, octave)
        } else if let Some(octave) = rest.strip_prefix(['b', '♭']) {
            (-1, octave)
        } else {
            (0, rest)
        };
        let octave: i32 = octave.trim().parse().ok()?;
        let note = octave
            .checked_sub(self.first_octave())?
            .checked_mul(12)?
            .checked_add(base + accidental)?;
        u8::try_from(note).ok().filter(|note| *note <= 127)
    }

    /// Octave number of note 0.
    pub fn first_octave(self) -> i32 {
        match self {
            Self::Keyboard => -2,
            Self::Panel => 0,
            Self::Concert => -1,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::note_name::NoteNaming;

    #[test]
    fn middle_c_and_the_ends_of_the_range() {
        for (naming, lowest, middle, highest) in [
            (NoteNaming::Keyboard, "C-2", "C3", "G8"),
            (NoteNaming::Panel, "C0", "C5", "G10"),
            (NoteNaming::Concert, "C-1", "C4", "G9"),
        ] {
            for (note, name) in [(0, lowest), (60, middle), (127, highest)] {
                assert_eq!(naming.name(i32::from(note)), name);
                assert_eq!(naming.parse(name), Some(note));
            }
        }
    }

    #[test]
    fn every_note_round_trips() {
        for naming in [NoteNaming::Keyboard, NoteNaming::Panel, NoteNaming::Concert] {
            for note in 0..=127u8 {
                assert_eq!(naming.parse(&naming.name(i32::from(note))), Some(note));
            }
        }
    }

    #[test]
    fn accidentals_and_bad_text() {
        let naming = NoteNaming::Keyboard;
        assert_eq!(naming.parse("a3"), Some(69));
        assert_eq!(naming.parse("Bb2"), Some(58));
        assert_eq!(naming.parse("B♭2"), Some(58));
        assert_eq!(naming.parse("F♯2"), Some(54));
        assert_eq!(naming.parse("Cb3"), Some(59));
        for bad in ["", "C", "H2", "G#8", "C-3", "C3x", "C999999999"] {
            assert_eq!(naming.parse(bad), None, "{bad:?}");
        }
    }
}
