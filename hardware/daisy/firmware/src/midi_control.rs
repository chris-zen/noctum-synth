//! Pure MIDI-to-engine control translation shared by firmware and host tests.

use synth_core::midi::clock::MidiRealtimeEvent;
use synth_prophet::rev2::{
    ControlMessage, GlobalParam, Rev2Message, SequencerMessage, midi as rev2,
};
use wmidi::MidiMessage;

pub fn realtime_to_control(
    message: &MidiMessage<'_>,
    timestamp_micros: u64,
) -> Option<ControlMessage> {
    let event = match message {
        MidiMessage::TimingClock => MidiRealtimeEvent::TimingClock { timestamp_micros },
        MidiMessage::Start => MidiRealtimeEvent::Start,
        MidiMessage::Continue => MidiRealtimeEvent::Continue,
        MidiMessage::Stop => MidiRealtimeEvent::Stop,
        _ => return None,
    };
    Some(ControlMessage::MidiRealtime(event))
}

/// Convert a supported MIDI message into one real-time synth command.
///
/// Channel selection is intentionally omni for the initial firmware. Messages
/// without a corresponding performance control are ignored.
pub fn message_to_control(message: MidiMessage<'_>) -> Option<ControlMessage> {
    match message {
        MidiMessage::NoteOn(_, note, velocity) => Some(ControlMessage::NoteOn {
            note: u8::from(note),
            velocity: u8::from(velocity) as f32 / 127.0,
        }),
        MidiMessage::NoteOff(_, note, _) => Some(ControlMessage::NoteOff {
            note: u8::from(note),
        }),
        MidiMessage::PitchBendChange(_, bend) => Some(ControlMessage::PitchBend {
            value: u16::from(bend) as f32 / 16_383.0 * 2.0 - 1.0,
        }),
        MidiMessage::PolyphonicKeyPressure(_, _, pressure)
        | MidiMessage::ChannelPressure(_, pressure) => Some(ControlMessage::Pressure {
            value: u8::from(pressure) as f32 / 127.0,
        }),
        MidiMessage::ControlChange(_, controller, value) => {
            let controller = u8::from(controller);
            let value = u8::from(value);
            Some(match controller {
                1 => ControlMessage::ModWheel {
                    value: value as f32 / 127.0,
                },
                64 => ControlMessage::SustainPedal {
                    pressed: value >= 64,
                },
                120 | 123 => ControlMessage::AllNotesOff,
                _ => ControlMessage::ControlChange {
                    controller,
                    value: value as f32 / 127.0,
                },
            })
        }
        _ => None,
    }
}

/// Translate one MIDI message, including stateful Rev2 NRPN sequences.
pub fn message_to_controls(
    message: MidiMessage<'_>,
    decoder: &mut rev2::ControllerDecoder,
    mut emit: impl FnMut(Rev2Message),
) {
    if let MidiMessage::ControlChange(channel, controller, value) = message {
        let controller = u8::from(controller);
        let value = u8::from(value);
        if !matches!(controller, 1 | 64 | 120 | 123) {
            if decoder.control_change(channel.index(), controller, value, |update| match update {
                rev2::MidiUpdate::Param {
                    target,
                    param,
                    value,
                } => emit(
                    ControlMessage::SetParam {
                        target,
                        param: param.into(),
                        value,
                    }
                    .into(),
                ),
                rev2::MidiUpdate::MidiClockMode(mode) => {
                    emit(GlobalParam::MidiClockMode(mode).into());
                }
                rev2::MidiUpdate::MasterVolume(volume) => {
                    emit(GlobalParam::MasterVolume(volume).into());
                }
                rev2::MidiUpdate::LayerMode(mode) => emit(GlobalParam::LayerMode(mode).into()),
                rev2::MidiUpdate::SplitPoint(split_point) => {
                    emit(GlobalParam::SplitPoint(split_point).into())
                }
                rev2::MidiUpdate::Modulation {
                    target,
                    route,
                    parameter,
                } => emit(parameter.message(target, route).into()),
                rev2::MidiUpdate::EditLayer(layer) => {
                    emit(ControlMessage::SetEditLayer(layer.into()).into())
                }
                rev2::MidiUpdate::Sequence { target, update } => {
                    emit(SequencerMessage::SetSequence { target, update }.into())
                }
                rev2::MidiUpdate::SequencerRunning { target, running } => {
                    emit(SequencerMessage::SetSequencerRunning { target, running }.into())
                }
                rev2::MidiUpdate::SequencerRecording { target, recording } => emit(
                    SequencerMessage::SequencerRecord {
                        target,
                        command: if recording {
                            synth_prophet::rev2::SequencerRecordCommand::Start
                        } else {
                            synth_prophet::rev2::SequencerRecordCommand::Stop
                        },
                    }
                    .into(),
                ),
            }) {
                return;
            }
        }
    }
    if let Some(command) = message_to_control(message) {
        emit(command.into());
    }
}

#[cfg(test)]
mod tests {
    use synth_prophet::{
        rev2::midi as rev2,
        rev2::{ControlMessage, FilterParam, LayerId, LayerTarget, ParamId, Rev2Message},
    };
    use synth_prophet_rev2_panel::UiStatus;
    use wmidi::MidiMessage;

    use super::{message_to_control, message_to_controls};

    fn decode_sequence(bytes: &[[u8; 3]]) -> Option<Rev2Message> {
        let mut decoder = rev2::ControllerDecoder::default();
        let mut command = None;
        for bytes in bytes {
            message_to_controls(
                MidiMessage::try_from(bytes.as_slice()).expect("valid MIDI message"),
                &mut decoder,
                |next| command = Some(next),
            );
        }
        command
    }

    #[test]
    fn layer_b_nrpn_reaches_the_engine_with_an_explicit_target() {
        let command = decode_sequence(&[
            [0xb0, 99, 16],
            [0xb0, 98, 16],
            [0xb0, 6, 0],
            [0xb0, 38, 127],
        ]);
        assert_eq!(
            command,
            Some(
                ControlMessage::SetParam {
                    target: LayerTarget::Explicit(LayerId::B.into()),
                    param: ParamId::Filter(FilterParam::Resonance).into(),
                    value: 1.0
                }
                .into()
            )
        );
    }

    #[test]
    fn edit_layer_nrpn_reaches_the_engine_as_topology_control() {
        let command =
            decode_sequence(&[[0xb0, 99, 32], [0xb0, 98, 94], [0xb0, 6, 0], [0xb0, 38, 1]]);
        assert_eq!(
            command,
            Some(ControlMessage::SetEditLayer(LayerId::B.into()).into())
        );
    }

    #[test]
    fn note_recording_boundary_is_deliberately_channel_agnostic() {
        let on = MidiMessage::try_from([0x90, 60, 100].as_slice()).unwrap();
        let off = MidiMessage::try_from([0x8f, 60, 0].as_slice()).unwrap();
        assert!(matches!(
            message_to_control(on),
            Some(ControlMessage::NoteOn { note: 60, .. })
        ));
        assert!(matches!(
            message_to_control(off),
            Some(ControlMessage::NoteOff { note: 60 })
        ));
    }

    #[test]
    fn midi_edits_show_until_a_program_is_taken() {
        let status = UiStatus::new();
        status.set_program(0, 0);

        // Playing the synth changes nothing.
        status.observe(ControlMessage::ModWheel { value: 0.5 });
        status.observe(ControlMessage::NoteOff { note: 60 });
        assert!(!status.program().edited);

        // A parameter CC and an NRPN, as the MIDI task decodes them.
        for bytes in [
            &[[0xb0, 74, 64]][..],
            &[[0xb0, 99, 0], [0xb0, 98, 15], [0xb0, 6, 0], [0xb0, 38, 90]],
        ] {
            status.set_program(0, 0);
            let mut decoder = rev2::ControllerDecoder::default();
            for message in bytes {
                let message = MidiMessage::try_from(message.as_slice()).unwrap();
                message_to_controls(message, &mut decoder, |command| {
                    status.observe(command);
                });
            }
            assert!(status.program().edited);
        }
        assert_eq!(status.program().program, Some((0, 0)));
    }
}
