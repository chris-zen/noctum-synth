mod amplifier;
mod arpeggiator;
mod aux_envelope;
mod effects;
mod filter;
mod history_panel;
mod keyboard;
mod layers;
mod lfo;
mod modulation;
mod monitor;
mod oscillators;
mod patch_browser;
mod patches;
mod state;
mod view;

use synth_prophet::rev2::{LayerPatch, ParamId};

use crate::engine::SynthEngineControl;

#[cfg(test)]
pub(crate) use effects::effects_module;
pub(crate) use history_panel::step as history_step;
pub(crate) use layers::{layer_control_bar, layer_index};
pub use monitor::Monitor;
pub(crate) use patch_browser::{LivePatch, PatchBrowser};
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
