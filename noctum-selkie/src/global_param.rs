//! The parameters of the whole instrument, which no patch stores.

use noctum_core::{
    ControlMessage,
    control::GlobalParamIndex,
    midi::clock::MidiClockMode,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
};

/// A parameter of the whole instrument and its new value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GlobalParam {
    MasterVolume(f32),
    /// Whether the tempo comes from MIDI clock. Only the slave modes do
    /// anything, and no transport message does: there is nothing to start.
    MidiClockMode(MidiClockMode),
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
            1 => Some(Self::MidiClockMode(MidiClockMode::from_index(
                spec.clamp(value) as usize,
            ))),
            _ => None,
        }
    }
}

impl From<GlobalParam> for ControlMessage {
    fn from(param: GlobalParam) -> Self {
        let (index, value) = match param {
            GlobalParam::MasterVolume(volume) => (0, volume),
            GlobalParam::MidiClockMode(mode) => (1, mode.index() as f32),
        };
        Self::SetGlobalParam {
            param: GlobalParamIndex(index),
            value,
        }
    }
}

/// Every [`GlobalParam`], described for hosts.
pub static GLOBAL_PARAMS: ParamTable = ParamTable::new(&[
    ParamSpec {
        index: ParamIndex(0),
        key: "master_volume",
        label: "Master Volume",
        group: "output",
        kind: ParamKind::Continuous(ParamUnit::Amount),
        min: 0.0,
        max: 1.0,
        description: "Gain of the output.",
        hidden: false,
    },
    ParamSpec {
        index: ParamIndex(1),
        key: "midi_clock_mode",
        label: "MIDI Clock",
        group: "clock",
        kind: ParamKind::Choice {
            count: MidiClockMode::ALL.len(),
            label: |index| MidiClockMode::from_index(index).name(),
        },
        min: 0.0,
        max: (MidiClockMode::ALL.len() - 1) as f32,
        description: "Whether the tempo comes from MIDI clock.",
        hidden: false,
    },
]);
