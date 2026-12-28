//! The Rev2's keyboard modes as zones of the shared engine parts.

use noctum_core::{
    midi::{ChannelSet, MidiChannel},
    voice::{KeyRange, LayerZone, LayerZones},
};

use crate::instrument::{LayerId, LayerMode, MultiMode, VoiceRegion, program::DEFAULT_SPLIT_POINT};

/// The keyboard mode the voices are set up for, which trails the program while
/// a change fades out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LayerSetup {
    pub mode: LayerMode,
    pub split_point: u8,
    /// The layer being edited, which is the one that plays in Normal mode.
    pub selected: LayerId,
    /// Gives each layer a MIDI channel and half the voices, in place of `mode`.
    pub multi_mode: Option<MultiMode>,
}

impl Default for LayerSetup {
    fn default() -> Self {
        Self {
            mode: LayerMode::Normal,
            split_point: DEFAULT_SPLIT_POINT,
            selected: LayerId::A,
            multi_mode: None,
        }
    }
}

impl LayerSetup {
    /// The zones of an engine with `LAYERS` layers and `PACKS` voice blocks.
    ///
    /// An engine with one layer plays the selected one on every key, channel and
    /// voice, whatever the mode.
    ///
    /// Kept as one copy, as small devices are short of program memory.
    #[inline(never)]
    pub fn zones<const PACKS: usize, const LAYERS: usize>(self) -> LayerZones<LAYERS> {
        let half = PACKS / 2;
        LayerZones::new(core::array::from_fn(|index| {
            let whole = LayerZone {
                enabled: self.program_layer::<LAYERS>(index) == self.selected,
                keys: KeyRange::ALL,
                channels: ChannelSet::ALL,
                voices: VoiceRegion::all::<PACKS>(),
            };
            if LAYERS == 1 {
                return whole;
            }
            let voices = VoiceRegion::from_packs(index * half, half);
            if let Some(multi_mode) = self.multi_mode {
                let channel = multi_mode.channel(self.program_layer::<LAYERS>(index));
                return LayerZone {
                    enabled: true,
                    channels: ChannelSet::only(channel),
                    voices,
                    ..whole
                };
            }
            if self.mode == LayerMode::Normal {
                return whole;
            }
            let keys = match (self.mode, index) {
                (LayerMode::Split, 0) => KeyRange::new(0, self.split_point),
                (LayerMode::Split, _) => KeyRange::new(self.split_point, 128),
                _ => KeyRange::ALL,
            };
            LayerZone {
                enabled: true,
                keys,
                voices,
                ..whole
            }
        }))
    }

    /// The channel that playing without one, as from the host's own keys, counts
    /// as: that of the selected layer, if each has its own.
    pub fn local_channel<const LAYERS: usize>(self) -> Option<MidiChannel> {
        self.multi_mode
            .filter(|_| LAYERS > 1)
            .map(|multi_mode| multi_mode.channel(self.selected))
    }

    /// Whether every layer plays the same program layer, keys, channels and
    /// voices in both setups.
    pub fn plays_like<const PACKS: usize, const LAYERS: usize>(self, other: Self) -> bool {
        self.zones::<PACKS, LAYERS>() == other.zones::<PACKS, LAYERS>()
            && (0..LAYERS).all(|index| {
                self.program_layer::<LAYERS>(index) == other.program_layer::<LAYERS>(index)
            })
    }

    /// The program's layer that the engine's layer `index` plays.
    pub const fn program_layer<const LAYERS: usize>(self, index: usize) -> LayerId {
        if LAYERS == 1 {
            return self.selected;
        }
        match index {
            0 => LayerId::A,
            _ => LayerId::B,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKS: usize = 4;

    #[test]
    fn normal_gives_the_selected_layer_every_key_and_voice() {
        for (selected, index) in [(LayerId::A, 0), (LayerId::B, 1)] {
            let zones = setup(LayerMode::Normal, selected).zones::<PACKS, 2>();
            assert_eq!(zones.enabled(), 1 << index);
            assert_eq!(zones.voices(index), VoiceRegion::all::<PACKS>());
            assert!(
                (0..128).all(|note| zones.layers_for_note(ChannelSet::ALL, note) == 1 << index)
            );
        }
    }

    #[test]
    fn stack_plays_both_layers_on_every_key_with_half_the_voices() {
        let zones = setup(LayerMode::Stack, LayerId::B).zones::<PACKS, 2>();
        assert!((0..128).all(|note| zones.layers_for_note(ChannelSet::ALL, note) == 0b11));
        assert_eq!(zones.voices(0), VoiceRegion::from_packs(0, 2));
        assert_eq!(zones.voices(1), VoiceRegion::from_packs(2, 2));
    }

    #[test]
    fn split_gives_layer_b_the_split_key_and_those_above() {
        let zones = setup(LayerMode::Split, LayerId::A).zones::<PACKS, 2>();
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 0), 0b01);
        assert_eq!(
            zones.layers_for_note(ChannelSet::ALL, DEFAULT_SPLIT_POINT - 1),
            0b01
        );
        assert_eq!(
            zones.layers_for_note(ChannelSet::ALL, DEFAULT_SPLIT_POINT),
            0b10
        );
        assert_eq!(zones.layers_for_note(ChannelSet::ALL, 127), 0b10);

        let at_the_bottom = LayerSetup {
            split_point: 0,
            ..setup(LayerMode::Split, LayerId::A)
        };
        assert_eq!(
            at_the_bottom
                .zones::<PACKS, 2>()
                .layers_for_note(ChannelSet::ALL, 0),
            0b10,
            "layer A has no keys"
        );
    }

    #[test]
    fn an_engine_with_one_layer_plays_the_selected_one_in_every_mode() {
        for mode in [LayerMode::Normal, LayerMode::Stack, LayerMode::Split] {
            let setup = setup(mode, LayerId::B);
            let zones = setup.zones::<PACKS, 1>();
            assert_eq!(setup.program_layer::<1>(0), LayerId::B);
            assert_eq!(zones.voices(0), VoiceRegion::all::<PACKS>());
            assert!((0..128).all(|note| zones.layers_for_note(ChannelSet::ALL, note) == 1));
        }
    }

    #[test]
    fn multi_mode_gives_each_layer_a_channel_and_half_the_voices_in_every_mode() {
        let multi_mode = MultiMode::new(MidiChannel::from_index(15));
        let [first, second, other] =
            [15, 0, 1].map(|index| ChannelSet::only(MidiChannel::from_index(index)));
        for mode in [LayerMode::Normal, LayerMode::Stack, LayerMode::Split] {
            for selected in [LayerId::A, LayerId::B] {
                let setup = LayerSetup {
                    multi_mode: Some(multi_mode),
                    ..setup(mode, selected)
                };
                let zones = setup.zones::<PACKS, 2>();
                for note in 0..128 {
                    assert_eq!(zones.layers_for_note(first, note), 0b01);
                    assert_eq!(zones.layers_for_note(second, note), 0b10);
                    assert_eq!(zones.layers_for_note(other, note), 0);
                }
                assert_eq!(zones.voices(0), VoiceRegion::from_packs(0, 2));
                assert_eq!(zones.voices(1), VoiceRegion::from_packs(2, 2));
                assert_eq!(
                    setup.local_channel::<2>(),
                    Some(multi_mode.channel(selected))
                );
                assert_eq!(setup.local_channel::<1>(), None);
                assert_eq!(setup.zones::<PACKS, 1>().layers_for_note(other, 60), 1);
            }
        }
    }

    #[test]
    fn only_what_a_mode_uses_makes_setups_play_differently() {
        use LayerId::{A, B};
        use LayerMode::{Normal, Split, Stack};
        let moved = |setup: LayerSetup| LayerSetup {
            split_point: 48,
            ..setup
        };
        for (mode, split_point_matters, selected_matters) in [
            (Normal, false, true),
            (Stack, false, false),
            (Split, true, false),
        ] {
            let a = setup(mode, A);
            let b = setup(mode, B);
            assert!(a.plays_like::<PACKS, 2>(a));
            assert_eq!(a.plays_like::<PACKS, 2>(moved(a)), !split_point_matters);
            assert_eq!(a.plays_like::<PACKS, 2>(b), !selected_matters);
            assert!(a.plays_like::<PACKS, 1>(moved(setup(Normal, A))));
            assert!(!a.plays_like::<PACKS, 1>(b));
        }
        assert!(!setup(Normal, A).plays_like::<PACKS, 2>(setup(Stack, A)));
        assert!(!setup(Stack, A).plays_like::<PACKS, 2>(setup(Split, A)));
    }

    fn setup(mode: LayerMode, selected: LayerId) -> LayerSetup {
        LayerSetup {
            mode,
            selected,
            ..LayerSetup::default()
        }
    }
}
