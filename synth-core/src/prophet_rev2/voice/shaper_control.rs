use crate::{
    prophet_rev2::{
        ParamId,
        patch::LayerPatch,
        voice::{
            ShaperControls, amplifier::Amplifier, filter::FilterControl, pan::Pan,
            shaper_stage::ShaperTerms,
        },
    },
    voice::block_layout::VoicesVecF32,
};

pub(crate) struct ShaperController {
    pub(crate) filter: FilterControl,
    pub(crate) amplifier: Amplifier,
    pub(crate) pan: Pan,
    terms: ShaperTerms,
}

impl ShaperController {
    pub(crate) fn new(sample_rate: f32) -> Self {
        Self {
            filter: FilterControl::new(sample_rate),
            amplifier: Amplifier::new(sample_rate),
            pan: Pan::new(),
            terms: ShaperTerms::new(),
        }
    }

    pub(crate) fn set_control_rate(&mut self, control_rate: f32) {
        self.filter.set_control_rate(control_rate);
        self.amplifier.set_control_rate(control_rate);
    }

    pub(crate) fn apply_params(&mut self, patch: &LayerPatch) {
        self.filter.apply_params(&patch.filter);
        self.amplifier.apply_params(&patch.amplifier);
        self.pan
            .apply_params(patch.amplifier.pan_spread, patch.amplifier.pan_mod_mode);
    }

    pub(crate) fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        self.filter.set_param(id, value)
            || self.amplifier.set_param(id, value)
            || self.pan.set_param(id, value)
    }

    pub(crate) fn resolve(&mut self, signals: &ShaperSignals) -> &ShaperTerms {
        let filter = self.filter.resolve(
            signals.note,
            signals.filter_env,
            signals.velocities,
            signals.cutoff_semitones,
            signals.cutoff_uniform_semitones,
            signals.resonance,
            signals.audio_mod,
        );
        self.amplifier.advance_smoothers();
        self.terms = ShaperTerms {
            filter,
            gain: self
                .amplifier
                .gain(signals.amp_env, signals.velocities, signals.amp_gain),
            lifecycle_gain: signals.lifecycle_gain,
            pan: self.pan.resolve(signals.pan, signals.pan_positions),
        };
        &self.terms
    }

    pub(crate) fn terms(&self) -> &ShaperTerms {
        &self.terms
    }

    pub(crate) fn controls(&self) -> ShaperControls {
        self.terms.controls()
    }
}

pub(crate) struct ShaperSignals {
    pub(crate) note: VoicesVecF32,
    pub(crate) filter_env: VoicesVecF32,
    pub(crate) amp_env: VoicesVecF32,
    pub(crate) velocities: VoicesVecF32,
    pub(crate) lifecycle_gain: VoicesVecF32,
    pub(crate) pan_positions: VoicesVecF32,
    pub(crate) cutoff_semitones: VoicesVecF32,
    pub(crate) cutoff_uniform_semitones: Option<f32>,
    pub(crate) resonance: VoicesVecF32,
    pub(crate) audio_mod: VoicesVecF32,
    pub(crate) amp_gain: VoicesVecF32,
    pub(crate) pan: VoicesVecF32,
}
