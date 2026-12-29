//! The layer's part of the render phases (`render-phases`): what the voice
//! and effect chains read and write of the layer. Its sequencers are planned
//! with [`super::sequencers`].

use noctum_core::{
    dsp::parameter_smoother::ParameterSmoother,
    sequencer::RowValues,
    voice::{RegionFrame, VoiceRegion, WarmBlocks},
};

use crate::instrument::{
    EffectModulation,
    effects::EffectsState,
    layer::Layer,
    voice::{PatchModulation, PerformanceModulation},
};

/// What a layer's voice blocks read while they render: nothing here changes
/// between two events.
#[derive(Clone, Copy)]
pub(crate) struct LayerVoices<'a, const PACKS: usize> {
    pub region: VoiceRegion,
    pub performance: PerformanceModulation<'static>,
    pub modulation: &'a PatchModulation,
    pub warm: WarmBlocks<'a, PACKS>,
}

/// What a layer's effects read and write while they render.
pub(crate) struct EffectsSection<'a> {
    pub effects: &'a mut EffectsState,
    pub program_volume: &'a mut ParameterSmoother,
    pub pan: &'a mut ParameterSmoother,
    last_modulation: &'a mut EffectModulation,
}

impl<const PACKS: usize> Layer<PACKS> {
    /// The values of the pattern's rows, if they changed since the last call.
    pub(crate) fn take_changed_row_values(&mut self) -> Option<&RowValues> {
        self.pattern.take_changed_values()
    }

    pub(crate) const fn row_values(&self) -> &RowValues {
        self.pattern.values()
    }

    /// The layer's voice and effect halves, which render side by side.
    pub(crate) fn split_for_render(&mut self) -> (LayerVoices<'_, PACKS>, EffectsSection<'_>) {
        (
            LayerVoices {
                region: self.player.region(),
                performance: self.performance,
                modulation: &self.modulation,
                warm: self.player.warm_blocks(),
            },
            EffectsSection {
                effects: &mut self.effects,
                program_volume: &mut self.program_volume,
                pan: &mut self.pan,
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
