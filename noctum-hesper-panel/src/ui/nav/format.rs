//! Values as the screen writes them, where the shared words do not fit.

pub(crate) use noctum_panel::nav::format::*;

use noctum_core::param::{ParamKind, ParamSpec, ParamUnit};
use noctum_hesper::instrument::ParamId;

/// Writes a continuous parameter in its unit.
pub(crate) fn parameter(text: &mut Text, spec: &ParamSpec, value: f32) {
    match (spec.kind, ParamId::from_index(spec.index)) {
        // An LFO is slow: the hundredths tell its rates apart.
        (ParamKind::Continuous(ParamUnit::Hz), Some(ParamId::Lfo(..))) => {
            decimal(text, value, 2, " Hz");
        }
        _ => noctum_panel::nav::format::parameter(text, spec, value),
    }
}
