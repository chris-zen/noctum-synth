//! Which layers each key, wheel and pedal reaches.
//!
//! A [`KeyRouter`] never touches a layer: it returns the layers to tell, bit
//! `n` for layer `n`, and the engine passes the message on
//! ([`layers_in`](crate::voice::layers_in)).

use crate::{midi::ChannelSet, pressed_keys::PressedKeys, voice::LayerZones};

/// Follows the keys and pedals that are down, and sends each to the layers
/// whose [zone](LayerZones) has it.
///
/// A key comes up on the layers it was last sent to. [`Self::set_zones`] sends
/// every held key anew.
/// `channels` are those that a message counts for: one for a MIDI message,
/// [`ChannelSet::ALL`] for keys of no channel.
pub struct KeyRouter<const LAYERS: usize> {
    zones: LayerZones<LAYERS>,
    held: PressedKeys,
    /// The channels each key is held on.
    held_on: [ChannelSet; 128],
    /// The layers each held key was sent to.
    sent_to: [u8; 128],
    /// The channels whose sustain pedal is down.
    pedals: ChannelSet,
}

impl<const LAYERS: usize> KeyRouter<LAYERS> {
    pub fn new(zones: LayerZones<LAYERS>) -> Self {
        Self {
            zones,
            held: PressedKeys::default(),
            held_on: [ChannelSet::NONE; 128],
            sent_to: [0; 128],
            pedals: ChannelSet::NONE,
        }
    }

    #[inline]
    pub const fn zones(&self) -> &LayerZones<LAYERS> {
        &self.zones
    }

    /// Changes the zones, and sends every held key to the layers that now have
    /// it. The layers must have been silenced: the engine then starts what
    /// [`Self::held_keys`] and [`Self::sustained`] return.
    pub fn set_zones(&mut self, zones: LayerZones<LAYERS>) {
        self.zones = zones;
        self.sent_to.fill(0);
        for (note, _) in self.held.iter() {
            let note_index = usize::from(note);
            self.sent_to[note_index] = self.zones.layers_for_note(self.held_on[note_index], note);
        }
    }

    /// Presses a key. Returns the layers that play it.
    pub fn press(&mut self, channels: ChannelSet, note: u8, velocity: f32) -> u8 {
        self.hold(channels, note, velocity);
        let Some(sent_to) = self.sent_to.get_mut(usize::from(note)) else {
            return 0;
        };
        let layers = self.zones.layers_for_note(channels, note);
        *sent_to |= layers;
        layers
    }

    /// Remembers a pressed key without sending it to a layer, for the next
    /// [`Self::set_zones`].
    pub fn hold(&mut self, channels: ChannelSet, note: u8, velocity: f32) {
        if let Some(held_on) = self.held_on.get_mut(usize::from(note)) {
            *held_on = held_on.with(channels);
            self.held.press(note, velocity);
        }
    }

    /// Releases a key. Returns the layers that played it.
    ///
    /// The key also comes up on the other channels that only those layers hear.
    pub fn release(&mut self, channels: ChannelSet, note: u8) -> u8 {
        let listeners = self.zones.listeners(channels);
        self.release_from(self.heard_with(channels, listeners), listeners, note)
    }

    /// Releases every key, and the pedals, of the layers that listen to
    /// `channels`. The engine silences them itself.
    pub fn release_all(&mut self, channels: ChannelSet) {
        let listeners = self.zones.listeners(channels);
        let channels = self.heard_with(channels, listeners);
        for note in 0..128 {
            self.release_from(channels, listeners, note);
        }
        self.pedals = self.pedals.without(channels);
    }

    /// Moves the sustain pedal. Returns the enabled layers that hear it.
    pub fn set_pedal(&mut self, channels: ChannelSet, pressed: bool) -> u8 {
        let listeners = self.zones.listeners(channels);
        self.pedals = if pressed {
            self.pedals.with(channels)
        } else {
            self.pedals.without(self.heard_with(channels, listeners))
        };
        listeners & self.zones.enabled()
    }

    /// The held keys in the order they were pressed: note, velocity and the
    /// layers it was sent to.
    pub fn held_keys(&self) -> impl Iterator<Item = (u8, f32, u8)> {
        self.held
            .iter()
            .map(|(note, velocity)| (note, velocity, self.sent_to[usize::from(note)]))
    }

    /// The layers that `note` was sent to and still plays on.
    #[inline]
    pub fn layers_of(&self, note: u8) -> u8 {
        self.sent_to.get(usize::from(note)).copied().unwrap_or(0)
    }

    /// The enabled layers whose sustain pedal is down.
    pub fn sustained(&self) -> u8 {
        self.zones.listeners(self.pedals) & self.zones.enabled()
    }

    /// `channels`, and every other one that `listeners` hear and no other enabled
    /// layer does.
    fn heard_with(&self, channels: ChannelSet, listeners: u8) -> ChannelSet {
        let others = self.zones.enabled() & !listeners;
        let only_listeners = self
            .zones
            .channels(listeners)
            .without(self.zones.channels(others));
        channels.with(only_listeners)
    }

    fn release_from(&mut self, channels: ChannelSet, listeners: u8, note: u8) -> u8 {
        let index = usize::from(note);
        let (Some(held_on), Some(sent_to)) =
            (self.held_on.get_mut(index), self.sent_to.get_mut(index))
        else {
            return 0;
        };
        *held_on = held_on.without(channels);
        if held_on.is_empty() {
            self.held.release(note);
        }
        let layers = *sent_to & listeners;
        *sent_to &= !listeners;
        layers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        midi::MidiChannel,
        voice::{KeyRange, LayerZone, VoiceRegion},
    };

    const ONE: ChannelSet = ChannelSet::only(MidiChannel::from_index(0));
    const TWO: ChannelSet = ChannelSet::only(MidiChannel::from_index(1));
    const LOW: KeyRange = KeyRange::new(0, 60);
    const HIGH: KeyRange = KeyRange::new(60, 128);

    fn zones(keys: [KeyRange; 2], channels: [ChannelSet; 2]) -> LayerZones<2> {
        LayerZones::new(core::array::from_fn(|layer| LayerZone {
            enabled: true,
            keys: keys[layer],
            channels: channels[layer],
            voices: VoiceRegion::from_packs(layer, 1),
        }))
    }

    fn stack() -> LayerZones<2> {
        zones([KeyRange::ALL; 2], [ChannelSet::ALL; 2])
    }

    fn split() -> LayerZones<2> {
        zones([LOW, HIGH], [ChannelSet::ALL; 2])
    }

    fn by_channel() -> LayerZones<2> {
        zones([KeyRange::ALL; 2], [ONE, TWO])
    }

    fn held_notes<const N: usize>(router: &KeyRouter<N>) -> heapless::Vec<(u8, u8), 8> {
        router
            .held_keys()
            .map(|(note, _, layers)| (note, layers))
            .collect()
    }

    #[test]
    fn a_key_comes_up_on_the_layers_it_was_sent_to() {
        let mut router = KeyRouter::new(split());
        assert_eq!(router.press(ONE, 59, 1.0), 0b01);
        assert_eq!(router.press(ONE, 60, 1.0), 0b10);
        assert_eq!(router.layers_of(60), 0b10);
        assert_eq!(router.release(ONE, 60), 0b10);
        assert_eq!(router.release(ONE, 60), 0, "it is already up");
        assert_eq!(held_notes(&router), [(59, 0b01)]);
    }

    #[test]
    fn a_layer_of_every_channel_hears_a_release_on_any() {
        let mut router = KeyRouter::new(stack());
        router.press(ONE, 60, 1.0);
        assert_eq!(router.release(TWO, 60), 0b11);
        assert_eq!(held_notes(&router), []);
    }

    #[test]
    fn a_key_held_on_two_channels_comes_up_on_each() {
        let mut router = KeyRouter::new(by_channel());
        assert_eq!(router.press(ONE, 60, 1.0), 0b01);
        assert_eq!(router.press(TWO, 60, 1.0), 0b10);
        assert_eq!(router.release(ONE, 60), 0b01);
        assert_eq!(held_notes(&router), [(60, 0b10)]);
        assert_eq!(router.release(TWO, 60), 0b10);
        assert_eq!(held_notes(&router), []);
    }

    #[test]
    fn new_zones_take_over_the_held_keys_and_pedals() {
        let mut router = KeyRouter::new(stack());
        router.press(ONE, 72, 1.0);
        router.hold(TWO, 48, 0.5);
        assert_eq!(router.layers_of(48), 0, "only remembered");
        assert_eq!(router.set_pedal(TWO, true), 0b11);
        router.set_zones(split());
        assert_eq!(held_notes(&router), [(72, 0b10), (48, 0b01)]);
        assert_eq!(router.sustained(), 0b11);
        router.set_zones(by_channel());
        assert_eq!(held_notes(&router), [(72, 0b01), (48, 0b10)]);
        assert_eq!(router.sustained(), 0b10);
    }

    #[test]
    fn releasing_all_leaves_the_layers_of_other_channels() {
        let mut router = KeyRouter::new(by_channel());
        for channels in [ONE, TWO] {
            router.press(channels, 60, 1.0);
            router.set_pedal(channels, true);
        }
        router.release_all(ONE);
        assert_eq!(held_notes(&router), [(60, 0b10)]);
        assert_eq!(router.sustained(), 0b10);
        router.release_all(ChannelSet::ALL);
        assert_eq!(held_notes(&router), []);
        assert_eq!(router.sustained(), 0);
    }

    #[test]
    fn a_layer_keeps_a_key_that_another_releases_on_a_shared_channel() {
        let mut router = KeyRouter::new(zones([KeyRange::ALL; 2], [ONE, ChannelSet::ALL]));
        for channels in [ONE, TWO] {
            router.press(channels, 60, 1.0);
            router.set_pedal(channels, true);
        }
        assert_eq!(router.release(TWO, 60), 0b10);
        assert_eq!(router.set_pedal(TWO, false), 0b10);
        assert_eq!(held_notes(&router), [(60, 0b01)]);
        assert_eq!(router.sustained() & 0b01, 0b01);
        assert_eq!(router.release(ONE, 60), 0b01);
        assert_eq!(held_notes(&router), []);
    }

    #[test]
    fn a_disabled_layer_does_not_join_the_channels_of_others() {
        let zone = |layer, enabled, channels| LayerZone {
            enabled,
            keys: KeyRange::ALL,
            channels,
            voices: VoiceRegion::from_packs(layer, 1),
        };
        let mut router = KeyRouter::new(LayerZones::new([
            zone(0, true, ONE),
            zone(1, false, ChannelSet::ALL),
            zone(2, true, TWO),
        ]));
        router.press(ONE, 60, 1.0);
        router.press(TWO, 60, 1.0);
        assert_eq!(router.release(ONE, 60), 0b001);
        assert_eq!(held_notes(&router), [(60, 0b100)]);
    }

    #[test]
    fn a_disabled_layer_gets_no_keys_or_pedals() {
        let mut layers = [0, 1].map(|layer| LayerZone {
            enabled: true,
            keys: KeyRange::ALL,
            channels: ChannelSet::ALL,
            voices: VoiceRegion::from_packs(layer, 1),
        });
        layers[0].enabled = false;
        let mut router = KeyRouter::new(LayerZones::new(layers));
        assert_eq!(router.press(ONE, 60, 1.0), 0b10);
        assert_eq!(router.set_pedal(ONE, true), 0b10);
    }

    #[test]
    fn notes_that_midi_does_not_have_are_ignored() {
        let mut router = KeyRouter::new(stack());
        assert_eq!(router.press(ONE, 128, 1.0), 0);
        assert_eq!(router.release(ONE, 255), 0);
        assert_eq!(router.layers_of(200), 0);
        assert_eq!(held_notes(&router), []);
    }
}
