//! Host-to-engine control messages.
//!
//! Most of them are the shared [`ControlMessage`], whose numbers this module
//! turns into the Rev2's own enums and back. The sequencers have messages of
//! their own until there is a sequencer that instruments share.

use synth_core::{
    control::{
        ControlMessage, LayerIndex, LayerTarget, ModDestinationIndex, ModSourceIndex,
        ModulationRoute,
    },
    param::ParamIndex,
};

use crate::rev2::{
    DedicatedModSource, GlobalParam, LayerId, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination,
    ModMatrixSlot, ModRoute, ModSource, ParamId, SequenceClear, SequenceUpdate,
    SequencerRecordCommand, sequencer::model::SequencerTransportCommand,
};

/// Everything a host can send the Rev2.
///
/// [`SynthEngineWithMemory::handle_control`] takes whatever turns into one: a
/// [`ControlMessage`], a [`GlobalParam`] or a [`SequencerMessage`].
///
/// [`SynthEngineWithMemory::handle_control`]: crate::rev2::SynthEngineWithMemory::handle_control
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rev2Message {
    Control(ControlMessage),
    Sequencer(SequencerMessage),
}

impl Rev2Message {
    /// The layer the message is addressed to, if it is for one.
    pub const fn target(&self) -> Option<LayerTarget> {
        match self {
            Self::Control(message) => message.target(),
            Self::Sequencer(
                SequencerMessage::SetSequence { target, .. }
                | SequencerMessage::SetSequencerTransport { target, .. }
                | SequencerMessage::SetSequencerRunning { target, .. }
                | SequencerMessage::SequencerRecord { target, .. }
                | SequencerMessage::ClearSequence { target, .. },
            ) => Some(*target),
        }
    }

    /// The global parameter that the message changes, if it is one.
    pub fn global_param(&self) -> Option<GlobalParam> {
        match self {
            Self::Control(message) => GlobalParam::from_message(message),
            Self::Sequencer(_) => None,
        }
    }

    /// Whether the message changes which layers play or which one is edited.
    pub fn is_layer_setup(&self) -> bool {
        matches!(self, Self::Control(ControlMessage::SetEditLayer(_)))
            || self.global_param().is_some_and(GlobalParam::is_in_program)
    }

    /// Whether the message changes something that a program stores.
    pub fn changes_program(&self) -> bool {
        match self {
            Self::Control(message) => match message {
                ControlMessage::SetParam { .. }
                | ControlMessage::SetUnisonChord { .. }
                | ControlMessage::SetModulation { .. }
                | ControlMessage::SetModulationSource { .. }
                | ControlMessage::SetModulationDestination { .. }
                | ControlMessage::SetModulationAmount { .. } => true,
                _ => self.global_param().is_some_and(GlobalParam::is_in_program),
            },
            Self::Sequencer(message) => matches!(
                message,
                SequencerMessage::SetSequence { .. } | SequencerMessage::ClearSequence { .. }
            ),
        }
    }
}

/// Control of a layer's gated and polyphonic sequencers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SequencerMessage {
    SetSequence {
        target: LayerTarget,
        update: SequenceUpdate,
    },
    SetSequencerTransport {
        target: LayerTarget,
        command: SequencerTransportCommand,
    },
    /// Convenience transport control used by UI and Rev2 play/stop NRPN paths.
    SetSequencerRunning { target: LayerTarget, running: bool },
    SequencerRecord {
        target: LayerTarget,
        command: SequencerRecordCommand,
    },
    ClearSequence {
        target: LayerTarget,
        section: SequenceClear,
    },
}

/// One independently addressable field of a modulation route.
///
/// MIDI NRPN messages update modulation source, amount, and destination as
/// separate parameters, whereas the UI normally submits a complete route.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModulationParam {
    Source(ModSource),
    Destination(ModDestination),
    Amount(f32),
}

impl ModulationParam {
    /// The message that sets this field of `route`.
    pub fn message(self, target: LayerTarget, route: ModRoute) -> ControlMessage {
        let slot = route.slot();
        match self {
            Self::Source(source) => ControlMessage::SetModulationSource {
                target,
                slot,
                source: source.into(),
            },
            Self::Destination(destination) => ControlMessage::SetModulationDestination {
                target,
                slot,
                destination: destination.into(),
            },
            Self::Amount(amount) => ControlMessage::SetModulationAmount {
                target,
                slot,
                amount,
            },
        }
    }

    /// The route and field that `message` sets, if it sets one the Rev2 has.
    pub fn from_message(message: &ControlMessage) -> Option<(LayerTarget, ModRoute, Self)> {
        let (target, slot, parameter) = match *message {
            ControlMessage::SetModulationSource {
                target,
                slot,
                source,
            } => (target, slot, Self::Source(source.try_into().ok()?)),
            ControlMessage::SetModulationDestination {
                target,
                slot,
                destination,
            } => (
                target,
                slot,
                Self::Destination(destination.try_into().ok()?),
            ),
            ControlMessage::SetModulationAmount {
                target,
                slot,
                amount,
            } => (target, slot, Self::Amount(amount)),
            _ => return None,
        };
        Some((target, ModRoute::from_slot(slot)?, parameter))
    }
}

/// A number that names nothing the Rev2 has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownIndex;

impl From<ControlMessage> for Rev2Message {
    fn from(message: ControlMessage) -> Self {
        Self::Control(message)
    }
}

impl From<SequencerMessage> for Rev2Message {
    fn from(message: SequencerMessage) -> Self {
        Self::Sequencer(message)
    }
}

impl From<GlobalParam> for Rev2Message {
    fn from(param: GlobalParam) -> Self {
        Self::Control(param.into())
    }
}

impl From<LayerId> for LayerIndex {
    fn from(layer: LayerId) -> Self {
        Self(match layer {
            LayerId::A => 0,
            LayerId::B => 1,
        })
    }
}

impl LayerId {
    /// The layer that `target` names while `edit` is the edited one, or `None`
    /// if the Rev2 has no such layer.
    pub fn from_target(target: LayerTarget, edit: Self) -> Option<Self> {
        match target {
            LayerTarget::Edit => Some(edit),
            LayerTarget::Explicit(layer) => layer.try_into().ok(),
        }
    }
}

impl TryFrom<LayerIndex> for LayerId {
    type Error = UnknownIndex;

    fn try_from(index: LayerIndex) -> Result<Self, UnknownIndex> {
        match index.0 {
            0 => Ok(Self::A),
            1 => Ok(Self::B),
            _ => Err(UnknownIndex),
        }
    }
}

impl TryFrom<ParamIndex> for ParamId {
    type Error = UnknownIndex;

    fn try_from(index: ParamIndex) -> Result<Self, UnknownIndex> {
        Self::from_index(index).ok_or(UnknownIndex)
    }
}

impl From<ModSource> for ModSourceIndex {
    fn from(source: ModSource) -> Self {
        Self(source.index() as u8)
    }
}

impl TryFrom<ModSourceIndex> for ModSource {
    type Error = UnknownIndex;

    fn try_from(index: ModSourceIndex) -> Result<Self, UnknownIndex> {
        let source = Self::ALL.get(usize::from(index.0));
        source.copied().ok_or(UnknownIndex)
    }
}

impl From<ModDestination> for ModDestinationIndex {
    fn from(destination: ModDestination) -> Self {
        Self(destination.index() as u8)
    }
}

impl TryFrom<ModDestinationIndex> for ModDestination {
    type Error = UnknownIndex;

    fn try_from(index: ModDestinationIndex) -> Result<Self, UnknownIndex> {
        let destination = Self::ALL.get(usize::from(index.0));
        destination.copied().ok_or(UnknownIndex)
    }
}

impl From<ModMatrixSlot> for ModulationRoute {
    fn from(slot: ModMatrixSlot) -> Self {
        Self {
            enabled: slot.enabled,
            source: slot.source.into(),
            destination: slot.destination.into(),
            amount: slot.amount,
        }
    }
}

impl ModRoute {
    /// The matrix slot of this route in a [`ControlMessage`]: 0 to 7 for the
    /// free ones, then those with a fixed source.
    pub fn slot(self) -> u8 {
        match self {
            Self::Free(index) if index < MOD_MATRIX_FREE_SLOT_COUNT => index as u8,
            // Not a fixed one's number.
            Self::Free(_) => u8::MAX,
            Self::Dedicated(source) => (MOD_MATRIX_FREE_SLOT_COUNT + source.index()) as u8,
        }
    }

    pub fn from_slot(slot: u8) -> Option<Self> {
        let slot = usize::from(slot);
        match slot.checked_sub(MOD_MATRIX_FREE_SLOT_COUNT) {
            None => Some(Self::Free(slot)),
            Some(fixed) => DedicatedModSource::ALL
                .get(fixed)
                .copied()
                .map(Self::Dedicated),
        }
    }

    /// What `route` puts in this slot, or `None` if it names a source or a
    /// destination that the Rev2 does not have.
    pub(crate) fn read(self, route: &ModulationRoute) -> Option<ModMatrixSlot> {
        Some(ModMatrixSlot {
            enabled: route.enabled,
            source: match self {
                Self::Free(_) => route.source.try_into().ok()?,
                Self::Dedicated(source) => source.source(),
            },
            destination: route.destination.try_into().ok()?,
            amount: route.amount,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_enums_name_the_same_things() {
        for source in ModSource::ALL {
            assert_eq!(ModSourceIndex::from(source).try_into(), Ok(source));
        }
        for destination in ModDestination::ALL {
            assert_eq!(
                ModDestinationIndex::from(destination).try_into(),
                Ok(destination)
            );
        }
        for layer in [LayerId::A, LayerId::B] {
            assert_eq!(LayerIndex::from(layer).try_into(), Ok(layer));
        }
        assert_eq!(ModSource::try_from(ModSourceIndex(23)), Err(UnknownIndex));
        assert_eq!(
            ModDestination::try_from(ModDestinationIndex(u8::MAX)),
            Err(UnknownIndex)
        );
        assert_eq!(LayerId::try_from(LayerIndex(2)), Err(UnknownIndex));
    }

    #[test]
    fn every_route_has_a_slot_of_its_own() {
        let free = (0..MOD_MATRIX_FREE_SLOT_COUNT).map(ModRoute::Free);
        let fixed = DedicatedModSource::ALL.map(ModRoute::Dedicated);
        for (slot, route) in free.chain(fixed).enumerate() {
            assert_eq!(usize::from(route.slot()), slot);
            assert_eq!(ModRoute::from_slot(slot as u8), Some(route));
        }
        assert_eq!(ModRoute::from_slot(13), None);
        assert_eq!(ModRoute::from_slot(ModRoute::Free(8).slot()), None);
    }

    #[test]
    fn a_field_of_a_route_survives_its_message() {
        let target = LayerTarget::Explicit(LayerId::B.into());
        for route in [
            ModRoute::Free(3),
            ModRoute::Dedicated(DedicatedModSource::Breath),
        ] {
            for parameter in [
                ModulationParam::Source(ModSource::Lfo2),
                ModulationParam::Destination(ModDestination::Pan),
                ModulationParam::Amount(-0.5),
            ] {
                let message = parameter.message(target, route);
                assert_eq!(
                    ModulationParam::from_message(&message),
                    Some((target, route, parameter))
                );
            }
        }
        assert_eq!(
            ModulationParam::from_message(&ControlMessage::AllNotesOff),
            None
        );
    }

    /// The Micro keeps two queues of 32 in its fast memory.
    #[test]
    fn a_message_is_no_larger_than_before_it_was_shared() {
        assert!(size_of::<Rev2Message>() <= 32);
    }
}
