use core::cell::RefCell;

use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use heapless::Deque;

use synth_prophet::rev2::{
    ControlMessage, LayerTarget, Rev2Message, SequenceUpdate, SequencerMessage,
};

// Keep this small so the bounded in-place scan spends negligible time in its
// critical section even under an NRPN flood.
pub const CONTROL_QUEUE_CAPACITY: usize = 32;

pub struct ControlQueue {
    queue: Mutex<CriticalSectionRawMutex, RefCell<Deque<Rev2Message, CONTROL_QUEUE_CAPACITY>>>,
}

impl ControlQueue {
    pub const fn new() -> Self {
        Self {
            queue: Mutex::new(RefCell::new(Deque::new())),
        }
    }

    /// Enqueue a control, replacing an older queued update to the same
    /// parameter or modulation-route field when possible.
    pub fn try_send(
        &self,
        command: impl Into<Rev2Message>,
    ) -> Result<(), embassy_sync::channel::TrySendError<Rev2Message>> {
        let command = command.into();
        self.queue.lock(|queue| {
            let mut queue = queue.borrow_mut();
            let replacement = queue.iter().enumerate().find_map(|(index, existing)| {
                (replaceable_same_field(existing, &command)
                    && replacement_preserves_edit_order(&queue, index, &command))
                .then_some(index)
            });
            if let Some(existing) = replacement.and_then(|index| queue.iter_mut().nth(index)) {
                *existing = command;
                return Ok(());
            }
            if queue.is_full() && command.is_layer_setup() {
                evict_oldest_parameter(&mut queue);
            }
            queue
                .push_back(command)
                .map_err(embassy_sync::channel::TrySendError::Full)
        })
    }

    pub fn try_receive(&self) -> Result<Rev2Message, embassy_sync::channel::TryReceiveError> {
        self.queue.lock(|queue| {
            queue
                .borrow_mut()
                .pop_front()
                .ok_or(embassy_sync::channel::TryReceiveError::Empty)
        })
    }
    /// Free queue slots, for producers that wait instead of overflowing.
    pub fn free(&self) -> usize {
        self.queue
            .lock(|queue| CONTROL_QUEUE_CAPACITY - queue.borrow().len())
    }
}

fn uses_edit_target(command: &Rev2Message) -> bool {
    command.target() == Some(LayerTarget::Edit)
}

fn replacement_preserves_edit_order(
    queue: &Deque<Rev2Message, CONTROL_QUEUE_CAPACITY>,
    existing_index: usize,
    incoming: &Rev2Message,
) -> bool {
    let later = queue.iter().skip(existing_index + 1);
    // A field must not move ahead of a write of its whole route, which would
    // then undo it.
    if let Rev2Message::Control(
        ControlMessage::SetModulationSource { slot, .. }
        | ControlMessage::SetModulationDestination { slot, .. }
        | ControlMessage::SetModulationAmount { slot, .. },
    ) = incoming
        && queue.iter().skip(existing_index + 1).any(|command| {
            matches!(
                command,
                Rev2Message::Control(ControlMessage::SetModulation { slot: whole, .. })
                    if *whole == *slot
            )
        })
    {
        return false;
    }
    let sets_edit_layer = |command: &Rev2Message| {
        matches!(
            command,
            Rev2Message::Control(ControlMessage::SetEditLayer(_))
        )
    };
    if uses_edit_target(incoming) {
        !later.into_iter().any(sets_edit_layer)
    } else if sets_edit_layer(incoming) {
        !later.into_iter().any(uses_edit_target)
    } else {
        true
    }
}

fn evict_oldest_parameter(queue: &mut Deque<Rev2Message, CONTROL_QUEUE_CAPACITY>) {
    let Some(index) = queue.iter().position(|command| !command.is_layer_setup()) else {
        return;
    };

    // Rotate the selected entry to the front, remove it, then restore the
    // relative order of every retained command. Each push follows a pop, so it
    // cannot exceed the fixed capacity.
    for _ in 0..index {
        if let Some(command) = queue.pop_front() {
            let _ = queue.push_back(command);
        }
    }
    let _ = queue.pop_front();
    for _ in 0..queue.len().saturating_sub(index) {
        if let Some(command) = queue.pop_front() {
            let _ = queue.push_back(command);
        }
    }
}

fn replaceable_same_field(existing: &Rev2Message, incoming: &Rev2Message) -> bool {
    match (existing, incoming) {
        (Rev2Message::Control(existing), Rev2Message::Control(incoming)) => {
            control_same_field(existing, incoming)
        }
        (
            Rev2Message::Sequencer(SequencerMessage::SetSequence {
                target: left_target,
                update: left,
            }),
            Rev2Message::Sequencer(SequencerMessage::SetSequence {
                target: right_target,
                update: right,
            }),
        ) => left_target == right_target && sequence_same_field(*left, *right),
        _ => false,
    }
}

fn control_same_field(existing: &ControlMessage, incoming: &ControlMessage) -> bool {
    if existing.target() != incoming.target() {
        return false;
    }
    match (existing, incoming) {
        (
            ControlMessage::SetParam { param: left, .. },
            ControlMessage::SetParam { param: right, .. },
        ) => left == right,
        (
            ControlMessage::SetModulationSource { slot: left, .. },
            ControlMessage::SetModulationSource { slot: right, .. },
        )
        | (
            ControlMessage::SetModulationDestination { slot: left, .. },
            ControlMessage::SetModulationDestination { slot: right, .. },
        )
        | (
            ControlMessage::SetModulationAmount { slot: left, .. },
            ControlMessage::SetModulationAmount { slot: right, .. },
        ) => left == right,
        (
            ControlMessage::SetGlobalParam { param: left, .. },
            ControlMessage::SetGlobalParam { param: right, .. },
        ) => left == right,
        (ControlMessage::SetEditLayer(_), ControlMessage::SetEditLayer(_)) => true,
        _ => false,
    }
}

fn sequence_same_field(left: SequenceUpdate, right: SequenceUpdate) -> bool {
    match (left, right) {
        (SequenceUpdate::Type(_), SequenceUpdate::Type(_))
        | (SequenceUpdate::GatedMode(_), SequenceUpdate::GatedMode(_))
        | (SequenceUpdate::PolyLength(_), SequenceUpdate::PolyLength(_))
        | (SequenceUpdate::GatedLength(_), SequenceUpdate::GatedLength(_)) => true,
        (
            SequenceUpdate::GatedDestination { track: left, .. },
            SequenceUpdate::GatedDestination { track: right, .. },
        ) => left == right,
        (
            SequenceUpdate::GatedStep {
                track: left_track,
                step: left_step,
                ..
            },
            SequenceUpdate::GatedStep {
                track: right_track,
                step: right_step,
                ..
            },
        ) => left_track == right_track && left_step == right_step,
        (
            SequenceUpdate::PolyNote {
                step: left_step,
                lane: left_lane,
                ..
            },
            SequenceUpdate::PolyNote {
                step: right_step,
                lane: right_lane,
                ..
            },
        )
        | (
            SequenceUpdate::PolyVelocity {
                step: left_step,
                lane: left_lane,
                ..
            },
            SequenceUpdate::PolyVelocity {
                step: right_step,
                lane: right_lane,
                ..
            },
        )
        | (
            SequenceUpdate::PolyLaneStep {
                step: left_step,
                lane: left_lane,
                ..
            },
            SequenceUpdate::PolyLaneStep {
                step: right_step,
                lane: right_lane,
                ..
            },
        ) => left_step == right_step && left_lane == right_lane,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use synth_prophet::rev2::{
        ControlMessage, FilterParam, GatedStep, GlobalParam, LayerId, LayerMode, LayerTarget,
        ModDestination, ModMatrixSlot, ModRoute, ModSource, ModulationParam, ParamId, Rev2Message,
        SequenceUpdate, SequencerMessage,
    };

    use super::{CONTROL_QUEUE_CAPACITY, ControlQueue};

    #[test]
    fn topology_control_survives_a_saturated_parameter_queue() {
        let queue = ControlQueue::new();
        assert!(
            queue
                .try_send(GlobalParam::LayerMode(LayerMode::Stack))
                .is_ok()
        );
        let parameters = [
            ModulationParam::Source(ModSource::Lfo1),
            ModulationParam::Destination(ModDestination::FilterCutoff),
            ModulationParam::Amount(0.5),
        ];
        let mut sent = 1;
        'fill: for index in 0..8 {
            for parameter in parameters {
                if sent == CONTROL_QUEUE_CAPACITY {
                    break 'fill;
                }
                assert!(
                    queue
                        .try_send(parameter.message(
                            LayerTarget::Explicit(LayerId::A.into()),
                            ModRoute::Free(index)
                        ))
                        .is_ok()
                );
                sent += 1;
            }
        }
        for index in 0..8 {
            if sent == CONTROL_QUEUE_CAPACITY {
                break;
            }
            assert!(
                queue
                    .try_send(ModulationParam::Amount(0.25).message(
                        LayerTarget::Explicit(LayerId::B.into()),
                        ModRoute::Free(index)
                    ))
                    .is_ok()
            );
            sent += 1;
        }
        assert_eq!(sent, CONTROL_QUEUE_CAPACITY);

        assert!(queue.try_send(GlobalParam::SplitPoint(72)).is_ok());
        assert!(
            queue
                .try_send(ControlMessage::SetEditLayer(LayerId::B.into()))
                .is_ok()
        );

        let mut found_mode = false;
        let mut found_split = false;
        let mut found_edit = false;
        while let Ok(command) = queue.try_receive() {
            found_mode |= command == GlobalParam::LayerMode(LayerMode::Stack).into();
            found_split |= command == GlobalParam::SplitPoint(72).into();
            found_edit |= command == ControlMessage::SetEditLayer(LayerId::B.into()).into();
        }
        assert!(found_mode);
        assert!(found_split);
        assert!(found_edit);
    }

    #[test]
    fn edit_target_updates_are_not_coalesced_across_layer_changes() {
        let queue = ControlQueue::new();
        assert!(
            queue
                .try_send(ControlMessage::edit_param(
                    ParamId::Filter(FilterParam::Cutoff),
                    0.1
                ))
                .is_ok()
        );
        assert!(
            queue
                .try_send(ControlMessage::SetEditLayer(LayerId::B.into()))
                .is_ok()
        );
        assert!(
            queue
                .try_send(ControlMessage::edit_param(
                    ParamId::Filter(FilterParam::Cutoff),
                    0.9
                ))
                .is_ok()
        );
        assert!(
            queue
                .try_send(ControlMessage::SetEditLayer(LayerId::A.into()))
                .is_ok()
        );

        assert_eq!(
            queue.try_receive(),
            Ok(ControlMessage::edit_param(ParamId::Filter(FilterParam::Cutoff), 0.1).into())
        );
        assert_eq!(
            queue.try_receive(),
            Ok(ControlMessage::SetEditLayer(LayerId::B.into()).into())
        );
        assert_eq!(
            queue.try_receive(),
            Ok(ControlMessage::edit_param(ParamId::Filter(FilterParam::Cutoff), 0.9).into())
        );
        assert_eq!(
            queue.try_receive(),
            Ok(ControlMessage::SetEditLayer(LayerId::A.into()).into())
        );
    }

    #[test]
    fn a_route_write_keeps_its_place_between_field_updates_and_layer_changes() {
        let queue = ControlQueue::new();
        let route = ModRoute::Free(0);
        let amount = |amount| ModulationParam::Amount(amount).message(LayerTarget::Edit, route);
        let clear = || ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: route.slot(),
            route: ModMatrixSlot {
                enabled: false,
                source: ModSource::Off,
                destination: ModDestination::Off,
                amount: 0.0,
            }
            .into(),
        };
        for command in [
            amount(0.1),
            clear(),
            // Must not replace the first: the clear would undo it.
            amount(0.2),
            ControlMessage::SetEditLayer(LayerId::B.into()),
            ControlMessage::SetEditLayer(LayerId::A.into()),
        ] {
            assert!(queue.try_send(command).is_ok());
        }

        let mut received = std::vec::Vec::new();
        while let Ok(command) = queue.try_receive() {
            received.push(command);
        }
        assert_eq!(
            received,
            [
                amount(0.1),
                clear(),
                amount(0.2),
                ControlMessage::SetEditLayer(LayerId::A.into()),
            ]
            .map(Rev2Message::from)
        );

        for command in [
            ControlMessage::SetEditLayer(LayerId::B.into()),
            clear(),
            // Must not replace the first: the clear is for layer B.
            ControlMessage::SetEditLayer(LayerId::A.into()),
        ] {
            assert!(queue.try_send(command).is_ok());
        }
        assert_eq!(queue.free(), CONTROL_QUEUE_CAPACITY - 3);
    }

    #[test]
    fn a_layer_change_does_not_overtake_a_sequencer_command_for_the_edited_layer() {
        let queue = ControlQueue::new();
        let sent = [
            ControlMessage::SetEditLayer(LayerId::A.into()).into(),
            SequencerMessage::SetSequencerRunning {
                target: LayerTarget::Edit,
                running: true,
            }
            .into(),
            ControlMessage::SetEditLayer(LayerId::B.into()).into(),
        ];
        for command in sent {
            assert!(queue.try_send(command).is_ok());
        }
        let received: std::vec::Vec<Rev2Message> =
            core::iter::from_fn(|| queue.try_receive().ok()).collect();
        assert_eq!(received, sent);
    }

    #[test]
    fn repeated_grid_drag_coalesces_to_one_sequence_command() {
        let queue = ControlQueue::new();
        for value in 0..=125 {
            assert!(
                queue
                    .try_send(SequencerMessage::SetSequence {
                        target: LayerTarget::Explicit(LayerId::A.into()),
                        update: SequenceUpdate::GatedStep {
                            track: 3,
                            step: 15,
                            value: GatedStep::Value(value),
                        },
                    })
                    .is_ok()
            );
        }
        assert!(matches!(
            queue.try_receive(),
            Ok(Rev2Message::Sequencer(SequencerMessage::SetSequence {
                update: SequenceUpdate::GatedStep {
                    track: 3,
                    step: 15,
                    value: GatedStep::Value(125),
                },
                ..
            }))
        ));
        assert!(queue.try_receive().is_err());
    }
}
