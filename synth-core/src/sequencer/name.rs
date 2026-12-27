//! The name that a user gives a pattern.

/// Bytes of the longest name. A small device, which shows none, keeps none.
const NAME_BYTES: usize = if cfg!(feature = "large-patterns") {
    32
} else {
    0
};

const PART_BYTES: usize = 8;

/// A name of up to 32 bytes, or an empty one. Unused bytes are 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternName([u8; NAME_BYTES]);

impl PatternName {
    pub const NONE: Self = Self([0; NAME_BYTES]);

    /// `name` without control characters, cut where it gets too long.
    pub fn new(name: &str) -> Self {
        let mut bytes = Self::NONE.0;
        let mut length = 0;
        for char in name.chars().filter(|char| !char.is_control()) {
            let end = length + char.len_utf8();
            let Some(place) = bytes.get_mut(length..end) else {
                break;
            };
            char.encode_utf8(place);
            length = end;
        }
        Self(bytes)
    }

    pub fn as_str(&self) -> &str {
        let length = self.0.iter().position(|byte| *byte == 0);
        let bytes = &self.0[..length.unwrap_or(NAME_BYTES)];
        core::str::from_utf8(bytes).unwrap_or_default()
    }

    /// The name in pieces that are small enough for an edit.
    pub fn parts(&self) -> impl Iterator<Item = NamePart> {
        let parts = self.0.as_chunks().0.iter();
        parts
            .zip(0..)
            .map(|(&bytes, place)| NamePart { place, bytes })
    }

    /// Returns whether the name has room for the part.
    pub(super) fn set_part(&mut self, part: NamePart) -> bool {
        let place = self.0.as_chunks_mut().0.get_mut(usize::from(part.place));
        place.map(|bytes| *bytes = part.bytes).is_some()
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::NONE
    }
}

/// A piece of a name. A whole one would make every message to an engine larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamePart {
    place: u8,
    bytes: [u8; PART_BYTES],
}

impl Default for PatternName {
    fn default() -> Self {
        Self::NONE
    }
}

#[cfg(all(test, feature = "large-patterns"))]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_cut_between_characters() {
        assert_eq!(PatternName::new("Bass 1").as_str(), "Bass 1");
        assert_eq!(PatternName::new("a\n\0b").as_str(), "ab");
        assert!(PatternName::new("").is_empty());
        let long = PatternName::new("0123456789012345678901234567890é");
        assert_eq!(long.as_str(), "0123456789012345678901234567890");
        let full = "01234567890123456789012345678901";
        assert_eq!(PatternName::new(full).as_str(), full);
    }

    #[test]
    fn the_parts_of_a_name_replace_another() {
        let mut name = PatternName::new("01234567890123456789012345678901");
        let new = PatternName::new("Bass é, second");
        for part in new.parts() {
            assert!(name.set_part(part));
        }
        assert_eq!(name, new);
        let bytes = [0; PART_BYTES];
        assert!(!name.set_part(NamePart { place: 4, bytes }));
    }
}
