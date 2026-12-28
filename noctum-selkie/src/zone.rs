//! Where a timbre is reached and how it sits in the mix.

use noctum_core::midi::MidiChannel;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// The keys and channel that play a timbre, and its level, place and pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
pub struct Zone {
    /// The lowest key that plays it.
    pub low: u8,
    /// The highest, which is not below [`Self::low`] unless no key is to play it.
    pub high: u8,
    /// The MIDI channel from 1 to 16 that plays it, or 0 for every channel.
    pub channel: u8,
    /// Level in the mix, from 0 to 1.
    pub level: f32,
    /// Place in the mix, from -1 left to 1 right.
    pub pan: f32,
    /// Semitones added to the keys that play it.
    pub transpose: i8,
}

impl Zone {
    /// Every key and channel, at full level in the middle.
    pub const DEFAULT: Self = Self {
        low: 0,
        high: 127,
        channel: 0,
        level: 1.0,
        pan: 0.0,
        transpose: 0,
    };

    /// The furthest a zone transposes, in semitones either way.
    pub const MAX_TRANSPOSE: i8 = 48;

    /// The zone with its values in range.
    pub fn validated(self) -> Self {
        let finite = |value: f32, or: f32| if value.is_finite() { value } else { or };
        Self {
            low: self.low.min(127),
            high: self.high.min(127),
            channel: if self.channel > 16 { 0 } else { self.channel },
            level: finite(self.level, 1.0).clamp(0.0, 1.0),
            pan: finite(self.pan, 0.0).clamp(-1.0, 1.0),
            transpose: self
                .transpose
                .clamp(-Self::MAX_TRANSPOSE, Self::MAX_TRANSPOSE),
        }
    }

    /// The note that the timbre plays for `note` from `channel`, or `None` if the key
    /// or the channel is not its. A key of no channel, as of a host's own keyboard, is
    /// every timbre's.
    pub fn note(&self, channel: Option<MidiChannel>, note: u8) -> Option<u8> {
        let on_channel =
            channel.is_none_or(|channel| self.channel == 0 || channel.index() + 1 == self.channel);
        if !on_channel || !(self.low..=self.high).contains(&note) {
            return None;
        }
        u8::try_from(i16::from(note) + i16::from(self.transpose))
            .ok()
            .filter(|&note| note < 128)
    }

    /// Whether held keys would no longer find their notes after a change to `other`.
    pub(crate) fn routes_as(&self, other: &Self) -> bool {
        (self.low, self.high, self.channel, self.transpose)
            == (other.low, other.high, other.channel, other.transpose)
    }

    /// The gains of the left and right sides.
    pub(crate) fn gains(&self) -> [f32; 2] {
        let level = self.level.clamp(0.0, 1.0);
        let pan = self.pan.clamp(-1.0, 1.0);
        [level * (1.0 - pan.max(0.0)), level * (1.0 + pan.min(0.0))]
    }
}

impl Default for Zone {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_takes_its_keys_and_channel_and_transposes() {
        let zone = Zone {
            low: 48,
            high: 59,
            channel: 2,
            transpose: -12,
            ..Zone::DEFAULT
        };
        let second = Some(MidiChannel::from_index(1));
        assert_eq!(zone.note(None, 48), Some(36));
        assert_eq!(zone.note(second, 59), Some(47));
        assert_eq!(zone.note(second, 60), None);
        assert_eq!(zone.note(Some(MidiChannel::from_index(0)), 48), None);
        let high = Zone {
            transpose: 24,
            ..Zone::DEFAULT
        };
        assert_eq!(high.note(None, 120), None);
    }

    #[test]
    fn pan_takes_from_the_far_side() {
        let at = |pan| Zone {
            level: 0.5,
            pan,
            ..Zone::DEFAULT
        };
        assert_eq!(at(0.0).gains(), [0.5, 0.5]);
        assert_eq!(at(1.0).gains(), [0.0, 0.5]);
        assert_eq!(at(-0.5).gains(), [0.5, 0.25]);
    }
}
