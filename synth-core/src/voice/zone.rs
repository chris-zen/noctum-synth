//! Which keys, MIDI channels and voices each layer of an instrument has.
//!
//! A [`LayerZone`] says whether a layer plays, on which keys and channels, and
//! with which voices. Keyboard modes are setups of the same zones: two layers on all keys
//! are a stack, two on neighbouring key ranges a split, and one enabled layer
//! with every voice is the plain mode of a single sound. Layers on channels of
//! their own are separate instruments that share the voices.

use crate::{midi::ChannelSet, voice::VoiceRegion};

/// The keys from a first one up to, and without, an end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRange {
    first: u8,
    end: u8,
}

impl KeyRange {
    /// Every MIDI note.
    pub const ALL: Self = Self::new(0, 128);

    /// The notes `first..end`: none when `end` is not above `first`.
    pub const fn new(first: u8, end: u8) -> Self {
        Self { first, end }
    }

    pub const fn contains(self, note: u8) -> bool {
        note >= self.first && note < self.end
    }
}

/// What one layer plays, and with which voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerZone {
    /// A disabled layer neither plays nor renders.
    pub enabled: bool,
    /// The keys that reach the layer. Layers may share keys.
    pub keys: KeyRange,
    /// The MIDI channels the layer listens to. Layers may share channels.
    pub channels: ChannelSet,
    /// The layer's part of the voice pool.
    pub voices: VoiceRegion,
}

/// The zones of an instrument's layers, at most 8.
///
/// Two enabled layers never share a voice block, and each takes blocks after
/// those of the enabled layers before it: the render phases hand out the pool in
/// one pass. A disabled layer may name any voices, since it does not use them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerZones<const LAYERS: usize> {
    zones: [LayerZone; LAYERS],
    enabled: u8,
}

impl<const LAYERS: usize> LayerZones<LAYERS> {
    const _LAYERS_FIT_THE_MASK: () = assert!(LAYERS <= 8, "at most 8 layers");

    /// # Panics
    ///
    /// In debug builds, when enabled layers share voice blocks or take them out
    /// of order.
    pub fn new(zones: [LayerZone; LAYERS]) -> Self {
        let () = Self::_LAYERS_FIT_THE_MASK;
        debug_assert!(
            voices_are_in_order(&zones),
            "enabled layers share voices or take them out of order"
        );
        Self {
            zones,
            enabled: mask_of(&zones, |zone| zone.enabled),
        }
    }

    /// The enabled layers, bit `n` for layer `n`.
    #[inline]
    pub const fn enabled(&self) -> u8 {
        self.enabled
    }

    #[inline]
    pub const fn is_enabled(&self, layer: usize) -> bool {
        self.enabled & (1 << layer) != 0
    }

    /// The enabled layers that `note` reaches when it comes from `channels`, bit
    /// `n` for layer `n`.
    #[inline(never)]
    pub fn layers_for_note(&self, channels: ChannelSet, note: u8) -> u8 {
        self.enabled
            & mask_of(&self.zones, |zone| {
                zone.keys.contains(note) && zone.channels.meets(channels)
            })
    }

    /// The layers that listen to one of `channels`, bit `n` for layer `n`,
    /// disabled ones too.
    #[inline(never)]
    pub fn listeners(&self, channels: ChannelSet) -> u8 {
        mask_of(&self.zones, |zone| zone.channels.meets(channels))
    }

    /// Every channel that one of `layers` listens to, bit `n` for layer `n`.
    #[inline(never)]
    pub fn channels(&self, layers: u8) -> ChannelSet {
        self.zones
            .iter()
            .enumerate()
            .filter(|(layer, _)| layers & (1 << layer) != 0)
            .fold(ChannelSet::NONE, |channels, (_, zone)| {
                channels.with(zone.channels)
            })
    }

    /// The voices of `layer`.
    pub const fn voices(&self, layer: usize) -> VoiceRegion {
        self.zones[layer].voices
    }
}

/// The layers set in `mask`, bit `n` for layer `n`, lowest first.
pub fn layers_in(mask: u8) -> impl Iterator<Item = usize> {
    (0..u8::BITS as usize).filter(move |index| mask & (1 << index) != 0)
}

fn mask_of(zones: &[LayerZone], test: impl Fn(&LayerZone) -> bool) -> u8 {
    zones.iter().enumerate().fold(0, |mask, (layer, zone)| {
        mask | (u8::from(test(zone)) << layer)
    })
}

fn voices_are_in_order(zones: &[LayerZone]) -> bool {
    let mut free_from = 0;
    zones.iter().filter(|zone| zone.enabled).all(|zone| {
        let blocks = zone.voices.packs();
        let in_order = blocks.start >= free_from;
        free_from = blocks.end;
        in_order
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::MidiChannel;

    #[test]
    fn a_key_range_holds_its_first_key_and_not_its_end() {
        let range = KeyRange::new(48, 60);
        assert!(!range.contains(47));
        assert!(range.contains(48));
        assert!(range.contains(59));
        assert!(!range.contains(60));
        assert!((0..128).all(|note| KeyRange::ALL.contains(note)));
        assert!((0..128).all(|note| !KeyRange::new(0, 0).contains(note)));
    }

    #[test]
    fn a_note_reaches_every_enabled_layer_that_has_its_key() {
        let zones = LayerZones::new([
            zone(true, KeyRange::ALL, 0, 1),
            zone(true, KeyRange::new(0, 60), 1, 1),
            zone(true, KeyRange::new(48, 72), 2, 1),
            zone(false, KeyRange::ALL, 3, 1),
        ]);
        assert_eq!(zones.enabled(), 0b0111);
        assert!(zones.is_enabled(2));
        assert!(!zones.is_enabled(3));
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 20), 0b0011);
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 50), 0b0111);
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 60), 0b0101);
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 72), 0b0001);
    }

    #[test]
    fn a_note_reaches_the_layers_that_listen_to_its_channel() {
        let [first, second, third] =
            [0, 1, 2].map(|index| ChannelSet::only(MidiChannel::from_index(index)));
        let on = |channels, zone| LayerZone { channels, ..zone };
        let zones = LayerZones::new([
            on(first, zone(true, KeyRange::ALL, 0, 1)),
            on(first.with(second), zone(true, KeyRange::new(60, 128), 1, 1)),
            on(second, zone(false, KeyRange::ALL, 2, 1)),
        ]);
        assert_eq!(zones.layers_for_note(first, 60), 0b011);
        assert_eq!(zones.layers_for_note(first, 59), 0b001);
        assert_eq!(zones.layers_for_note(second, 60), 0b010);
        assert_eq!(zones.layers_for_note(third, 60), 0);
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 60), 0b011);
        assert_eq!(zones.listeners(second), 0b110, "disabled ones too");
        assert_eq!(zones.channels(0b101), first.with(second));
        assert_eq!(zones.channels(0), ChannelSet::NONE);
    }

    #[test]
    fn enabled_layers_need_voices_of_their_own_in_order() {
        let whole = zone(true, KeyRange::ALL, 0, 4);
        let half = zone(true, KeyRange::ALL, 0, 2);
        let other_half = zone(true, KeyRange::ALL, 2, 2);
        let off = LayerZone {
            enabled: false,
            ..whole
        };
        assert!(voices_are_in_order(&[whole, off]));
        assert!(voices_are_in_order(&[off, half, other_half]));
        assert!(!voices_are_in_order(&[half, off, whole]));
        assert!(!voices_are_in_order(&[other_half, half]));
        assert_eq!(LayerZones::new([off, whole]).voices(1), whole.voices);
    }

    fn zone(enabled: bool, keys: KeyRange, start_pack: usize, pack_count: usize) -> LayerZone {
        LayerZone {
            enabled,
            keys,
            channels: ChannelSet::ALL,
            voices: VoiceRegion::from_packs(start_pack, pack_count),
        }
    }
}
