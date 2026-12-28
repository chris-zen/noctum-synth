//! Scales, and how they move notes.

/// MIDI note 60, the key that transposes by nothing.
pub const MIDDLE_C: u8 = 60;

/// The notes of a scale in every octave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale {
    /// The first note of the scale, from 0 for C to 11 for B.
    pub root: u8,
    pub kind: ScaleKind,
}

impl Scale {
    pub fn contains(self, note: u8) -> bool {
        self.kind.notes() & (1 << self.offset(note)) != 0
    }

    /// The nearest note of the scale, and the lower one of two that are as near.
    pub fn nearest(self, note: u8) -> u8 {
        let lower = (0..=note).rev().find(|&note| self.contains(note));
        let higher = (note..=127).find(|&note| self.contains(note));
        match (lower, higher) {
            (Some(lower), Some(higher)) if higher - note < note - lower => higher,
            (Some(lower), _) => lower,
            (None, higher) => higher.unwrap_or(note),
        }
    }

    /// The first note of the scale above or below `note`, or `note` at the end of
    /// the range.
    pub fn next(self, note: u8, up: bool) -> u8 {
        let found = if up {
            (note.saturating_add(1)..=127).find(|&note| self.contains(note))
        } else {
            (0..note).rev().find(|&note| self.contains(note))
        };
        found.unwrap_or(note)
    }

    /// Moves `note` by `degrees` notes of the scale. A note outside the scale
    /// keeps its distance to the nearest one in it. The result stays in the MIDI
    /// range.
    pub fn shift(self, note: u8, degrees: i32) -> u8 {
        let nearest = self.nearest(note);
        let moved = self.note_at(self.degree(nearest) + degrees);
        (moved + i32::from(note) - i32::from(nearest)).clamp(0, 127) as u8
    }

    /// Moves `note` by as many notes of the scale as `key` is away from
    /// [`MIDDLE_C`]. A key outside the scale counts as the nearest one in it.
    pub fn transpose(self, note: u8, key: u8) -> u8 {
        let degree = |key| self.degree(self.nearest(key));
        self.shift(note, degree(key) - degree(MIDDLE_C))
    }

    /// The place of a note of the scale among all of them.
    fn degree(self, note: u8) -> i32 {
        let from_root = i32::from(note) - i32::from(self.root);
        let below = self.kind.notes() & ((1 << self.offset(note)) - 1);
        from_root.div_euclid(12) * self.kind.len() + below.count_ones() as i32
    }

    /// The MIDI note at a place that [`Self::degree`] gives. It can be out of
    /// range.
    fn note_at(self, degree: i32) -> i32 {
        let octave = degree.div_euclid(self.kind.len());
        let mut notes = self.kind.notes();
        for _ in 0..degree.rem_euclid(self.kind.len()) {
            notes &= notes - 1;
        }
        i32::from(self.root) + octave * 12 + notes.trailing_zeros() as i32
    }

    /// Semitones from the root below `note`.
    fn offset(self, note: u8) -> u8 {
        (note + 12 - self.root % 12) % 12
    }

    pub(super) fn bounded(self) -> Self {
        Self {
            root: self.root.min(11),
            ..self
        }
    }
}

#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScaleKind {
    #[default]
    Major,
    Minor,
    HarmonicMinor,
    MelodicMinor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
    MajorPentatonic,
    MinorPentatonic,
    Blues,
    WholeTone,
    HalfWhole,
    WholeHalf,
}

impl ScaleKind {
    pub const ALL: [Self; 15] = [
        Self::Major,
        Self::Minor,
        Self::HarmonicMinor,
        Self::MelodicMinor,
        Self::Dorian,
        Self::Phrygian,
        Self::Lydian,
        Self::Mixolydian,
        Self::Locrian,
        Self::MajorPentatonic,
        Self::MinorPentatonic,
        Self::Blues,
        Self::WholeTone,
        Self::HalfWhole,
        Self::WholeHalf,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Major => "Major",
            Self::Minor => "Minor",
            Self::HarmonicMinor => "Harmonic minor",
            Self::MelodicMinor => "Melodic minor",
            Self::Dorian => "Dorian",
            Self::Phrygian => "Phrygian",
            Self::Lydian => "Lydian",
            Self::Mixolydian => "Mixolydian",
            Self::Locrian => "Locrian",
            Self::MajorPentatonic => "Major pentatonic",
            Self::MinorPentatonic => "Minor pentatonic",
            Self::Blues => "Blues",
            Self::WholeTone => "Whole tone",
            Self::HalfWhole => "Half-whole diminished",
            Self::WholeHalf => "Whole-half diminished",
        }
    }

    /// The semitones from the root that are in the scale, one bit each. The
    /// root always is.
    const fn notes(self) -> u16 {
        match self {
            Self::Major => 0b1010_1011_0101,
            Self::Minor => 0b0101_1010_1101,
            Self::HarmonicMinor => 0b1001_1010_1101,
            Self::MelodicMinor => 0b1010_1010_1101,
            Self::Dorian => 0b0110_1010_1101,
            Self::Phrygian => 0b0101_1010_1011,
            Self::Lydian => 0b1010_1101_0101,
            Self::Mixolydian => 0b0110_1011_0101,
            Self::Locrian => 0b0101_0110_1011,
            Self::MajorPentatonic => 0b0010_1001_0101,
            Self::MinorPentatonic => 0b0100_1010_1001,
            Self::Blues => 0b0100_1110_1001,
            Self::WholeTone => 0b0101_0101_0101,
            Self::HalfWhole => 0b0110_1101_1011,
            Self::WholeHalf => 0b1011_0110_1101,
        }
    }

    const fn len(self) -> i32 {
        self.notes().count_ones() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C_MAJOR: Scale = Scale {
        root: 0,
        kind: ScaleKind::Major,
    };

    #[test]
    fn scales_have_the_right_notes() {
        let d_minor = Scale {
            root: 2,
            kind: ScaleKind::Minor,
        };
        for (scale, notes) in [
            (C_MAJOR, [60, 62, 64, 65, 67, 69, 71]),
            (d_minor, [62, 64, 65, 67, 69, 70, 72]),
        ] {
            let first = notes[0];
            let found = (first..first + 12).filter(|&note| scale.contains(note));
            assert!(found.eq(notes), "{scale:?}");
        }
    }

    #[test]
    fn the_nearest_note_is_the_lower_of_two() {
        assert_eq!(C_MAJOR.nearest(61), 60);
        assert_eq!(C_MAJOR.nearest(64), 64);
        let pentatonic = Scale {
            root: 0,
            kind: ScaleKind::MajorPentatonic,
        };
        // E and G are 3 apart.
        assert_eq!(pentatonic.nearest(65), 64);
        assert_eq!(pentatonic.nearest(66), 67);
        let b_flat = Scale {
            root: 10,
            kind: ScaleKind::MajorPentatonic,
        };
        assert_eq!(b_flat.nearest(127), 127);
        assert_eq!(b_flat.nearest(1), 0);
    }

    #[test]
    fn the_next_note_is_in_the_scale_from_anywhere() {
        assert_eq!([60, 61].map(|note| C_MAJOR.next(note, true)), [62, 62]);
        assert_eq!([60, 61].map(|note| C_MAJOR.next(note, false)), [59, 60]);
        assert_eq!(C_MAJOR.next(127, true), 127);
        assert_eq!(C_MAJOR.next(0, false), 0);
    }

    #[test]
    fn shifts_count_the_notes_of_the_scale() {
        assert_eq!(C_MAJOR.shift(60, 2), 64);
        assert_eq!(C_MAJOR.shift(64, -3), 59);
        assert_eq!(C_MAJOR.shift(71, 7), 83);
        // C sharp stays a semitone above its neighbour.
        assert_eq!(C_MAJOR.shift(61, 1), 63);
        assert_eq!(C_MAJOR.shift(120, 40), 127);
        assert_eq!(C_MAJOR.shift(5, -40), 0);
        for kind in ScaleKind::ALL {
            for root in 0..12 {
                let scale = Scale { root, kind };
                for note in 30..90 {
                    let up = scale.shift(note, 5);
                    if scale.contains(note) {
                        assert!(scale.contains(up));
                        assert_eq!(scale.shift(up, -5), note, "{scale:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn middle_c_transposes_by_nothing_in_every_scale() {
        for kind in ScaleKind::ALL {
            for root in 0..12 {
                let scale = Scale { root, kind };
                assert!((0..=127).all(|note| scale.transpose(note, MIDDLE_C) == note));
            }
        }
        // A third up in the scale.
        assert_eq!(C_MAJOR.transpose(62, 64), 65);
    }
}
