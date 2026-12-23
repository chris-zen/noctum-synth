//! The layer's part of the render phases (`render-phases`): what the voice
//! and effect chains read and write of the layer. Its sequencers are planned
//! with [`super::sequencers`].

use synth_core::{
    dsp::parameter_smoother::ParameterSmoother,
    voice::{RegionFrame, VoiceRegion, WarmBlocks},
};

use crate::rev2::{
    EffectModulation,
    effects::EffectsState,
    layer::LayerEngine,
    voice::{PatchModulation, PerformanceModulation},
};

/// What a layer's voice blocks read while they render: nothing here changes
/// between two events.
#[derive(Clone, Copy)]
pub(crate) struct LayerVoices<'a, const PACKS: usize> {
    pub region: VoiceRegion,
    pub performance: PerformanceModulation,
    pub modulation: &'a PatchModulation,
    pub warm: WarmBlocks<'a, PACKS>,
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
                warm: self.unison.warm_blocks(self.region, &self.allocated),
            },
            EffectsSection {
                effects: &mut self.effects,
                program_volume: &mut self.program_volume,
                last_modulation: &mut self.last_effect_modulation,
            },
        )
    }
}

impl EffectsSection<'_> {
    /// Records the mean effect modulation of a frame, as the per-sample render
    /// does after its voices, and returns it.
    pub(crate) fn set_modulation(
        &mut self,
        frame: &RegionFrame<EffectModulation>,
    ) -> EffectModulation {
        *self.last_modulation = EffectModulation::mean(frame);
        *self.last_modulation
    }
}
