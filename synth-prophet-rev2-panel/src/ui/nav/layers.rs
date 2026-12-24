//! The layer view: how the two layers combine.

use synth_prophet::rev2::{
    ControlMessage, GlobalParam, LayerId, LayerMode as SynthMode, MAX_SPLIT_POINT,
};

use crate::ui::{
    nav::{input::Turn, parameters::stepped},
    views::layers::{LayerMode, LayerSide, Layers},
};

/// Where a new program splits: C3, middle C.
const MIDDLE_C: u8 = 60;

pub(crate) struct LayerSetup(Layers);

impl LayerSetup {
    pub(crate) fn new() -> Self {
        Self(Layers {
            mode: LayerMode::Normal,
            edit: LayerSide::A,
            split: MIDDLE_C,
        })
    }

    pub(crate) fn sync(&mut self, mode: SynthMode, edit: LayerId, split: u8) {
        self.0 = Layers {
            mode: match mode {
                SynthMode::Normal => LayerMode::Normal,
                SynthMode::Stack => LayerMode::Stack,
                SynthMode::Split => LayerMode::Split,
            },
            edit: match edit {
                LayerId::A => LayerSide::A,
                LayerId::B => LayerSide::B,
            },
            split,
        };
    }

    /// Changes what `column` shows, and says what the synth has to do.
    pub(crate) fn turn(&mut self, column: usize, turn: Turn) -> Option<ControlMessage> {
        let detents = turn.detents;
        const MODES: [(LayerMode, SynthMode); 3] = [
            (LayerMode::Normal, SynthMode::Normal),
            (LayerMode::Stack, SynthMode::Stack),
            (LayerMode::Split, SynthMode::Split),
        ];
        const SIDES: [(LayerSide, LayerId); 2] =
            [(LayerSide::A, LayerId::A), (LayerSide::B, LayerId::B)];
        match column {
            0 => {
                let chosen = stepped(self.0.mode as usize, detents, MODES.len());
                let (shown, mode) = MODES[chosen];
                (shown != self.0.mode).then(|| {
                    self.0.mode = shown;
                    GlobalParam::LayerMode(mode).into()
                })
            }
            1 => {
                let chosen = stepped(self.0.edit as usize, detents, SIDES.len());
                let (shown, layer) = SIDES[chosen];
                (shown != self.0.edit).then(|| {
                    self.0.edit = shown;
                    ControlMessage::SetEditLayer(layer.into())
                })
            }
            2 => {
                let notes = usize::from(MAX_SPLIT_POINT) + 1;
                let split = stepped(self.0.split.into(), turn.wide_steps(), notes) as u8;
                (split != self.0.split).then(|| {
                    self.0.split = split;
                    GlobalParam::SplitPoint(split).into()
                })
            }
            _ => None,
        }
    }

    /// Edits `side`, and says what the synth has to do.
    pub(crate) fn edit(&mut self, side: LayerSide) -> Option<ControlMessage> {
        (side != self.0.edit).then(|| {
            self.0.edit = side;
            ControlMessage::SetEditLayer(
                match side {
                    LayerSide::A => LayerId::A,
                    LayerSide::B => LayerId::B,
                }
                .into(),
            )
        })
    }

    /// Edits the other layer.
    pub(crate) fn toggle_edit(&mut self) -> Option<ControlMessage> {
        self.edit(match self.0.edit {
            LayerSide::A => LayerSide::B,
            LayerSide::B => LayerSide::A,
        })
    }

    /// Whether both layers play at once, each with half the voices.
    pub(crate) fn shares_voices(&self) -> bool {
        self.0.mode != LayerMode::Normal
    }

    pub(crate) fn view(&self) -> Layers {
        self.0
    }
}
