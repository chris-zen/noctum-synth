//! The parameters of the whole instrument, which no patch stores.

use synth_core::{
    ControlMessage,
    control::GlobalParamIndex,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
};

/// A parameter of the whole instrument and its new value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GlobalParam {
    MasterVolume(f32),
}

impl GlobalParam {
    /// The parameter `index` stands for, with `value` brought into its range.
    /// `None` when there is no such parameter or the value is NaN.
    pub fn from_index(index: GlobalParamIndex, value: f32) -> Option<Self> {
        let spec = GLOBAL_PARAMS.get(ParamIndex(index.0))?;
        if value.is_nan() {
            return None;
        }
        match index.0 {
            0 => Some(Self::MasterVolume(spec.clamp(value))),
            _ => None,
        }
    }
}

impl From<GlobalParam> for ControlMessage {
    fn from(param: GlobalParam) -> Self {
        let (index, value) = match param {
            GlobalParam::MasterVolume(volume) => (0, volume),
        };
        Self::SetGlobalParam {
            param: GlobalParamIndex(index),
            value,
        }
    }
}

/// Every [`GlobalParam`], described for hosts.
pub static GLOBAL_PARAMS: ParamTable = ParamTable::new(&[ParamSpec {
    index: ParamIndex(0),
    key: "master_volume",
    label: "Master Volume",
    group: "output",
    kind: ParamKind::Continuous(ParamUnit::Amount),
    min: 0.0,
    max: 1.0,
    description: "Gain of the output.",
    hidden: false,
}]);
