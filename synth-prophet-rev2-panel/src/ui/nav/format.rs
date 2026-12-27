//! Values as the screen writes them, where the shared words do not fit.

pub(crate) use synth_panel::nav::format::*;

use synth_core::param::{ParamKind, ParamSpec, ParamUnit};
use synth_prophet::rev2::ParamId;

/// Writes a continuous parameter in its unit.
pub(crate) fn parameter(text: &mut Text, spec: &ParamSpec, value: f32) {
    match (spec.kind, ParamId::from_index(spec.index)) {
        // An LFO is slow: the hundredths tell its rates apart.
        (ParamKind::Continuous(ParamUnit::Hz), Some(ParamId::Lfo(..))) => {
            decimal(text, value, 2, " Hz");
        }
        _ => synth_panel::nav::format::parameter(text, spec, value),
    }
}
