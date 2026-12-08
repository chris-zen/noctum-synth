use synth_core::{
    EffectParams, EffectType, MeasuredBankId,
    dsp::BandlimitingMethod,
    prophet_rev2::{EffectParam, LayerPatch, ParamId, SourceEngineKind},
};

use crate::{engine::SynthEngineControl, ui::params::layout::apply_param};

const EFFECT_TYPE_COUNT: usize = 13;

#[derive(Clone, Copy)]
struct EffectRuntimeParams {
    clock_sync: bool,
    param1: f32,
    param2: f32,
}

impl Default for EffectRuntimeParams {
    fn default() -> Self {
        let params = EffectParams::default();
        Self {
            clock_sync: params.clock_sync,
            param1: params.param1,
            param2: params.param2,
        }
    }
}

#[derive(Clone)]
pub struct ParamsState {
    pub source_engine: SourceEngineKind,
    pub blep_method: BandlimitingMethod,
    pub measured_bank: MeasuredBankId,
    pub selected_lfo: usize,
    pub selected_mod_route: usize,
    effect_runtime_params: [EffectRuntimeParams; EFFECT_TYPE_COUNT],
    pub master_volume: f32,
    pub play_pitch_class: u8,
    pub play_octave: i8,
}

impl Default for ParamsState {
    fn default() -> Self {
        Self {
            source_engine: SourceEngineKind::default_engine(),
            blep_method: BandlimitingMethod::Blep,
            measured_bank: MeasuredBankId::Monologue,
            selected_lfo: 0,
            selected_mod_route: 0,
            effect_runtime_params: [EffectRuntimeParams::default(); EFFECT_TYPE_COUNT],
            master_volume: 1.0,
            play_pitch_class: 0,
            play_octave: 3,
        }
    }
}

impl ParamsState {
    pub(crate) fn store_active_effect_params(&mut self, layer: &LayerPatch) {
        let index = layer.effects.effect_type.index();
        self.effect_runtime_params[index] = EffectRuntimeParams {
            clock_sync: layer.effects.clock_sync,
            param1: layer.effects.param1,
            param2: layer.effects.param2,
        };
    }

    pub(crate) fn select_effect(
        &mut self,
        layer: &mut LayerPatch,
        engine: &SynthEngineControl,
        effect_type: usize,
    ) {
        self.store_active_effect_params(layer);
        let params = self.effect_runtime_params[effect_type];
        layer.effects.effect_type = EffectType::from_index(effect_type);
        layer.effects.clock_sync = params.clock_sync;
        layer.effects.param1 = params.param1;
        layer.effects.param2 = params.param2;
        apply_param(
            layer,
            engine,
            ParamId::Effect(EffectParam::Type),
            effect_type as f32,
        );
        apply_param(
            layer,
            engine,
            ParamId::Effect(EffectParam::ClockSync),
            f32::from(params.clock_sync),
        );
        apply_param(
            layer,
            engine,
            ParamId::Effect(EffectParam::Param1),
            params.param1,
        );
        apply_param(
            layer,
            engine,
            ParamId::Effect(EffectParam::Param2),
            params.param2,
        );
    }
}
