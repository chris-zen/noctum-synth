mod amplifier;
mod arpeggiator;
mod aux_envelope;
mod effects;
mod filter;
mod layers;
mod lfo;
mod modulation;
mod oscillators;
mod patches;
mod state;
mod view;

use noctum_hesper::instrument::{LayerPatch, ParamId};

use crate::engine::SynthEngineControl;

#[cfg(test)]
pub(crate) use effects::effects_module;
pub(crate) use layers::{layer_control_bar, layer_index};
pub use state::ParamsState;
pub use view::show;

/// Sets a parameter in the layer on screen and in the engine.
pub(crate) fn apply_param(
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    param: ParamId,
    value: f32,
) {
    layer.set_param(param, value);
    engine.set_param(param, value);
}

#[cfg(test)]
mod value_edit_tests;
