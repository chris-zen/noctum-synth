//! The layer's part of the render phases (`render-phases`): what the voice
//! and effect chains read and write of the layer. Its sequencers are planned
//! with [`super::sequencers`].

use core::ops::Range;

use synth_core::{VOICES_PER_BLOCK, dsp::parameter_smoother::ParameterSmoother};

use crate::rev2::{
    EffectModulation,
    effects::EffectsState,
    layer::{LayerEngine, UnisonSettings, VoicePool, VoiceRegion},
    voice::{PatchModulation, PerformanceModulation, VoiceBlock},
};

use super::AllocatedVoices;

/// What a layer's voice blocks read while they render: nothing here changes
/// between two events.
#[derive(Clone, Copy)]
pub(crate) struct LayerVoices<'a, const PACKS: usize> {
    pub region: VoiceRegion,
    pub performance: PerformanceModulation,
    pub modulation: &'a PatchModulation,
    unison: &'a UnisonSettings,
    allocated: &'a AllocatedVoices<PACKS>,
}

/// What a layer's effects read and write while they render.
pub(crate) struct EffectsSection<'a> {
    pub effects: &'a mut EffectsState,
    pub program_volume: &'a mut ParameterSmoother,
    last_modulation: &'a mut EffectModulation,
}

impl<const PACKS: usize> LayerEngine<PACKS> {
    pub(crate) const fn performance(&self) -> PerformanceModulation {
        self.performance
    }

    /// The layer's voice and effect halves, which render side by side.
    pub(crate) fn split_for_render(&mut self) -> (LayerVoices<'_, PACKS>, EffectsSection<'_>) {
        (
            LayerVoices {
                region: self.region,
                performance: self.performance,
                modulation: &self.modulation,
                unison: &self.unison,
                allocated: &self.allocated,
            },
            EffectsSection {
                effects: &mut self.effects,
                program_volume: &mut self.program_volume,
                last_modulation: &mut self.last_effect_modulation,
            },
        )
    }
}

impl<const PACKS: usize> LayerVoices<'_, PACKS> {
    /// How the idle blocks of this layer advance at one frame, from which
    /// lanes are silent before it (bit `lane` of `silent(block)`, region
    /// blocks in order): the block index that runs warm, or `None`.
    ///
    /// Only asked for a frame at which some block of the region is idle, so
    /// a silent lane exists and the allocation's first choice is decided by
    /// silence alone.
    pub(crate) fn warm_poly_block(&self, silent: impl Fn(usize) -> u8) -> Option<usize> {
        if self.unison.enabled {
            return None;
        }
        let voice_idx = self
            .allocated
            .first_silent(self.region.pack_count(), silent)?;
        Some(AllocatedVoices::<PACKS>::voice_location(voice_idx).block_index)
    }

    /// Region blocks that a unison group keeps warm, counted from the first.
    pub(crate) fn unison_warm_blocks(&self) -> usize {
        if !self.unison.enabled {
            return 0;
        }
        self.unison
            .mode
            .voice_count()
            .unwrap_or_else(|| self.unison.chord.intervals().len().max(1))
            .min(self.region.voice_capacity())
            .div_ceil(VOICES_PER_BLOCK)
    }
}

impl EffectsSection<'_> {
    /// Records the effect modulation of a frame, summed over `lanes` voices,
    /// as the per-sample render does after its voices, and returns its mean.
    pub(crate) fn set_modulation(
        &mut self,
        effects: EffectModulation,
        lanes: usize,
    ) -> EffectModulation {
        *self.last_modulation = if lanes == 0 {
            EffectModulation::default()
        } else {
            effects.scale(1.0 / lanes as f32)
        };
        *self.last_modulation
    }
}

impl<const PACKS: usize> VoicePool<PACKS> {
    pub(crate) fn blocks_mut(&mut self) -> &mut [VoiceBlock; PACKS] {
        &mut self.blocks
    }
}

impl VoiceRegion {
    pub(crate) const fn packs(self) -> Range<usize> {
        self.start_pack..self.start_pack + self.pack_count
    }
}

impl<const PACKS: usize> AllocatedVoices<PACKS> {
    /// The voice that [`Self::allocate`] picks when a lane of the region is
    /// silent, from silence masks instead of the blocks.
    fn first_silent(&self, block_count: usize, silent: impl Fn(usize) -> u8) -> Option<usize> {
        let voice_count = block_count * VOICES_PER_BLOCK;
        (0..voice_count)
            .map(|offset| (self.next_voice + offset) % voice_count)
            .find(|&idx| {
                let location = Self::voice_location(idx);
                silent(location.block_index) & (1 << location.lane) != 0
            })
    }
}
