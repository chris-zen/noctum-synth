//! What a host tells an instrument while it runs.
//!
//! A [`ControlMessage`] names no instrument: parameters, layers and the ends
//! of a modulation route are numbers from the instrument's own lists.
//! Code that knows no instrument can therefore queue, record and send them. An
//! instrument turns the numbers into its own enums once, when a message comes
//! in, and ignores the ones it does not have.
//!
//! A number from another instrument's list is only noticed when it is outside
//! this one's. Build numbers from the instrument's enums or tables, not by hand.

use crate::{
    midi::clock::MidiRealtimeEvent, param::ParamIndex, sequencer::BankEdit, voice::ChordMemory,
};

/// A layer of an instrument, from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerIndex(pub u8);

/// The layer a message is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerTarget {
    /// The layer last chosen with [`ControlMessage::SetEditLayer`].
    Edit,
    Explicit(LayerIndex),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportCommand {
    /// Plays from the first step.
    Start,
    /// Plays on from where it stopped.
    Continue,
    Stop,
}

/// A parameter of the whole instrument, by its position in the instrument's
/// table of global parameters: a [`ParamTable`](crate::param::ParamTable) apart
/// from the one of the layer parameters, which [`ParamIndex`] numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlobalParamIndex(pub u16);

/// A modulation source, by its position in the instrument's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModSourceIndex(pub u8);

/// A modulation destination, by its position in the instrument's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModDestinationIndex(pub u8);

/// One slot of the modulation matrix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModulationRoute {
    pub enabled: bool,
    /// Ignored in a slot whose source is fixed.
    pub source: ModSourceIndex,
    pub destination: ModDestinationIndex,
    pub amount: f32,
}

/// Control and performance input that every instrument takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ControlMessage {
    /// Sets one parameter of a layer, in the unit of its
    /// [`ParamSpec`](crate::param::ParamSpec).
    SetParam {
        target: LayerTarget,
        param: ParamIndex,
        value: f32,
    },
    /// Replaces the voicing that unison plays in chord mode.
    SetUnisonChord {
        target: LayerTarget,
        chord: ChordMemory,
    },
    /// Replaces a whole slot of the modulation matrix.
    SetModulation {
        target: LayerTarget,
        slot: u8,
        route: ModulationRoute,
    },
    /// Sets the source of a slot; does nothing where the source is fixed.
    SetModulationSource {
        target: LayerTarget,
        slot: u8,
        source: ModSourceIndex,
    },
    SetModulationDestination {
        target: LayerTarget,
        slot: u8,
        destination: ModDestinationIndex,
    },
    SetModulationAmount {
        target: LayerTarget,
        slot: u8,
        amount: f32,
    },
    /// Changes a layer's patterns, which play on.
    EditPattern {
        target: LayerTarget,
        edit: BankEdit,
    },
    /// Starts or stops what a layer's patterns play on their own.
    RunSequencer {
        target: LayerTarget,
        command: TransportCommand,
    },
    /// Starts or stops telling the host about played keys, for a
    /// [`PatternRecorder`](crate::sequencer::PatternRecorder) to write into a
    /// pattern.
    RecordPattern {
        target: LayerTarget,
        recording: bool,
    },
    /// Chooses the layer that [`LayerTarget::Edit`] reaches.
    SetEditLayer(LayerIndex),
    /// Sets a parameter of the whole instrument, not of a layer.
    SetGlobalParam {
        param: GlobalParamIndex,
        value: f32,
    },
    MidiRealtime(MidiRealtimeEvent),
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    AllNotesOff,
    PitchBend {
        value: f32,
    },
    ModWheel {
        value: f32,
    },
    Pressure {
        value: f32,
    },
    SustainPedal {
        pressed: bool,
    },
    ControlChange {
        controller: u8,
        value: f32,
    },
}

impl ControlMessage {
    /// Whether the message carries a NaN value.
    ///
    /// NaN has no meaning as a control value and survives every clamp, so an
    /// instrument drops such a message instead of letting it into its DSP
    /// state. Infinities are left alone: the receiving parameter clamps them to
    /// the end of its range.
    pub const fn carries_nan(&self) -> bool {
        match *self {
            Self::SetParam { value, .. }
            | Self::SetGlobalParam { value, .. }
            | Self::SetModulation {
                route: ModulationRoute { amount: value, .. },
                ..
            }
            | Self::SetModulationAmount { amount: value, .. }
            | Self::NoteOn {
                velocity: value, ..
            }
            | Self::PitchBend { value }
            | Self::ModWheel { value }
            | Self::Pressure { value }
            | Self::ControlChange { value, .. } => value.is_nan(),
            Self::SetUnisonChord { .. }
            | Self::SetModulationSource { .. }
            | Self::SetModulationDestination { .. }
            | Self::EditPattern { .. }
            | Self::RunSequencer { .. }
            | Self::RecordPattern { .. }
            | Self::SetEditLayer(_)
            | Self::MidiRealtime(_)
            | Self::NoteOff { .. }
            | Self::AllNotesOff
            | Self::SustainPedal { .. } => false,
        }
    }

    /// The layer the message is addressed to, if it is for one.
    pub const fn target(&self) -> Option<LayerTarget> {
        match *self {
            Self::SetParam { target, .. }
            | Self::SetUnisonChord { target, .. }
            | Self::SetModulation { target, .. }
            | Self::SetModulationSource { target, .. }
            | Self::SetModulationDestination { target, .. }
            | Self::SetModulationAmount { target, .. }
            | Self::EditPattern { target, .. }
            | Self::RunSequencer { target, .. }
            | Self::RecordPattern { target, .. } => Some(target),
            _ => None,
        }
    }

    /// Builds an edit-layer parameter update for controls without an explicit
    /// layer.
    pub fn edit_param(param: impl Into<ParamIndex>, value: f32) -> Self {
        Self::SetParam {
            target: LayerTarget::Edit,
            param: param.into(),
            value,
        }
    }

    /// Builds an edit-layer chord-memory update.
    pub const fn edit_unison_chord(chord: ChordMemory) -> Self {
        Self::SetUnisonChord {
            target: LayerTarget::Edit,
            chord,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_message_with_a_value_reports_nan() {
        let target = LayerTarget::Edit;
        let messages = |value| {
            [
                ControlMessage::edit_param(ParamIndex(0), value),
                ControlMessage::SetGlobalParam {
                    param: GlobalParamIndex(0),
                    value,
                },
                ControlMessage::SetModulation {
                    target,
                    slot: 0,
                    route: ModulationRoute {
                        enabled: true,
                        source: ModSourceIndex(0),
                        destination: ModDestinationIndex(0),
                        amount: value,
                    },
                },
                ControlMessage::SetModulationAmount {
                    target,
                    slot: 0,
                    amount: value,
                },
                ControlMessage::NoteOn {
                    note: 60,
                    velocity: value,
                },
                ControlMessage::PitchBend { value },
                ControlMessage::ModWheel { value },
                ControlMessage::Pressure { value },
                ControlMessage::ControlChange {
                    controller: 1,
                    value,
                },
            ]
        };
        assert!(messages(f32::NAN).iter().all(ControlMessage::carries_nan));
        assert!(
            !messages(f32::INFINITY)
                .iter()
                .any(ControlMessage::carries_nan)
        );
    }

    /// Hosts keep queues of these in small memories.
    #[test]
    fn a_message_stays_small() {
        assert!(size_of::<ControlMessage>() <= 24);
    }
}
