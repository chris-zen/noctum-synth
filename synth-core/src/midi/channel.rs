//! MIDI channels, and sets of them for what listens to several.

/// One of the 16 MIDI channels, from 0 for the one players call channel 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MidiChannel(u8);

impl MidiChannel {
    pub const COUNT: u8 = 16;

    /// The channel `index`, from 0. Higher bits are dropped, so the status byte
    /// of a channel message gives its channel.
    pub const fn from_index(index: u8) -> Self {
        Self(index % Self::COUNT)
    }

    pub const fn index(self) -> u8 {
        self.0
    }

    /// The number players know it by, from 1.
    pub const fn number(self) -> u8 {
        self.0 + 1
    }

    /// The channel after this one; channel 1 comes after channel 16.
    pub const fn next(self) -> Self {
        Self::from_index(self.0 + 1)
    }
}

/// Some of the MIDI channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelSet(u16);

impl ChannelSet {
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(u16::MAX);

    pub const fn only(channel: MidiChannel) -> Self {
        Self(1 << channel.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether the two sets have a channel in common.
    pub const fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_follow_each_other_around() {
        assert_eq!(MidiChannel::from_index(0x93), MidiChannel::from_index(3));
        assert_eq!(MidiChannel::from_index(3).number(), 4);
        assert_eq!(MidiChannel::from_index(3).next().index(), 4);
        assert_eq!(MidiChannel::from_index(15).next().index(), 0);
    }

    #[test]
    fn sets_hold_the_channels_put_in_them() {
        let [first, second] = [0, 15].map(|index| ChannelSet::only(MidiChannel::from_index(index)));
        let both = first.with(second);
        assert!(both.meets(first) && both.meets(second));
        assert!(!first.meets(second));
        assert_eq!(both.without(first), second);
        assert!(both.without(both).is_empty());
        assert!(ChannelSet::ALL.meets(second));
        assert!(!ChannelSet::NONE.meets(ChannelSet::ALL));
    }
}
