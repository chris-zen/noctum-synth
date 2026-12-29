//! What MIDI messages mean to Talos, the same for every host.
//!
//! A host finds the messages in what its port gives it, passes the ones for its
//! channel to [`decode`] and its clock to [`realtime`], and sends on what comes
//! out. A selected pattern has to reach its own copy of the patterns too.
//!
//! Program Change is not decoded: it loads a program, which is up to the host.

use noctum_core::{
    ControlMessage, control::LayerTarget, midi::clock::MidiRealtimeEvent, sequencer::BankEdit,
};

use crate::{
    global_param::GlobalParam,
    kit::{FIRST_VOICE_NOTE, VOICES},
    param::{ParamId, VoiceParam},
};

pub const VOLUME: u8 = 7;
/// Controller of the level of the first voice, the one many small controllers give their
/// first knob. Those of the others follow it.
pub const FIRST_KNOB: u8 = 70;
pub const ALL_SOUND_OFF: u8 = 120;
pub const ALL_NOTES_OFF: u8 = 123;

/// When a pattern that a note chose starts, while another one plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PatternChange {
    /// At the end of the loop, or in the first sixteenth note of one at once.
    #[default]
    LoopEnd,
    Now,
}

/// The message that the channel message `message` asks for, if it is one that Talos takes.
/// `knob` tells which parameter a controller turns; [`default_knob`] is one.
///
/// Notes 0 to 15 select patterns 1 to 16. Their velocity and their end mean nothing.
/// The channel is not looked at.
pub fn decode(
    message: &[u8],
    change: PatternChange,
    knob: impl FnOnce(u8) -> Option<ParamId>,
) -> Option<ControlMessage> {
    let [status, first @ 0..=127, second @ 0..=127] = *message else {
        return None;
    };
    match (status & 0xf0, first) {
        (0x90, note @ 0..FIRST_VOICE_NOTE) if second > 0 => Some(ControlMessage::EditPattern {
            target: LayerTarget::Edit,
            edit: BankEdit::Select {
                pattern: note,
                now: change == PatternChange::Now,
            },
        }),
        (0x80 | 0x90, 0..FIRST_VOICE_NOTE) => None,
        (0x90, note) if second > 0 => Some(ControlMessage::NoteOn {
            note,
            velocity: amount(second),
        }),
        (0x80 | 0x90, note) => Some(ControlMessage::NoteOff { note }),
        (0xb0, VOLUME) => Some(GlobalParam::MasterVolume(amount(second)).into()),
        (0xb0, ALL_SOUND_OFF) => Some(ControlMessage::ControlChange {
            controller: ALL_SOUND_OFF,
            value: 0.0,
        }),
        (0xb0, ALL_NOTES_OFF) => Some(ControlMessage::AllNotesOff),
        (0xb0, controller) if !is_reserved(controller) => {
            let id = knob(controller)?;
            let spec = id.spec();
            let value = spec.min + amount(second) * (spec.max - spec.min);
            Some(ControlMessage::edit_param(id, value))
        }
        _ => None,
    }
}

/// The MIDI clock or transport message that `message` is, if it is one.
pub fn realtime(message: &[u8], timestamp_micros: u64) -> Option<MidiRealtimeEvent> {
    match message {
        [0xf8] => Some(MidiRealtimeEvent::TimingClock { timestamp_micros }),
        [0xfa] => Some(MidiRealtimeEvent::Start),
        [0xfb] => Some(MidiRealtimeEvent::Continue),
        [0xfc] => Some(MidiRealtimeEvent::Stop),
        _ => None,
    }
}

/// The parameter that `controller` turns unless the player has chosen otherwise: the
/// levels of the voices.
pub fn default_knob(controller: u8) -> Option<ParamId> {
    let voice = controller.checked_sub(FIRST_KNOB)?;
    (usize::from(voice) < VOICES).then_some(ParamId::Voice(voice, VoiceParam::Level))
}

/// Whether `controller` has a fixed meaning, so that no parameter can have it.
pub const fn is_reserved(controller: u8) -> bool {
    matches!(controller, VOLUME | ALL_SOUND_OFF..=127)
}

/// Seven bits as 0 to 1.
fn amount(value: u8) -> f32 {
    f32::from(value) / 127.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_notes_select_patterns_and_the_others_play() {
        for note in 0..=127 {
            let on = decoded(&[0x99, note, 127]);
            let off = [decoded(&[0x99, note, 0]), decoded(&[0x89, note, 64])];
            if note < 16 {
                assert_eq!(on, Some(select(note, false)));
                assert_eq!(off, [None; 2]);
            } else {
                assert_eq!(
                    on,
                    Some(ControlMessage::NoteOn {
                        note,
                        velocity: 1.0
                    })
                );
                assert_eq!(off, [Some(ControlMessage::NoteOff { note }); 2]);
            }
        }
        let now = decode(&[0x90, 3, 1], PatternChange::Now, default_knob);
        assert_eq!(now, Some(select(3, true)));
    }

    #[test]
    fn controllers_turn_levels_and_keep_their_fixed_meanings() {
        let level = ParamId::Voice(7, VoiceParam::Level);
        assert_eq!(
            decoded(&[0xb0, 77, 127]),
            Some(ControlMessage::edit_param(level, 1.0))
        );
        assert_eq!(decoded(&[0xb0, 78, 127]), None);
        assert_eq!(
            decoded(&[0xb0, VOLUME, 0]),
            Some(GlobalParam::MasterVolume(0.0).into())
        );
        assert_eq!(
            decoded(&[0xb0, ALL_NOTES_OFF, 0]),
            Some(ControlMessage::AllNotesOff)
        );
        let pan = ParamId::Voice(0, VoiceParam::Pan);
        let learned = |controller| {
            decode(&[0xb0, controller, 0], PatternChange::LoopEnd, |_| {
                Some(pan)
            })
        };
        assert_eq!(learned(20), Some(ControlMessage::edit_param(pan, -1.0)));
        assert_eq!(learned(121), None);
    }

    #[test]
    fn what_it_does_not_take_is_ignored() {
        let messages: [&[u8]; 6] = [
            &[],
            &[0xc0, 3],
            &[0xe0, 0, 64],
            &[0x90, 60],
            &[0x90, 200, 1],
            &[0xf8],
        ];
        for message in messages {
            assert_eq!(decoded(message), None, "{message:?}");
        }
    }

    fn decoded(message: &[u8]) -> Option<ControlMessage> {
        decode(message, PatternChange::LoopEnd, default_knob)
    }

    fn select(pattern: u8, now: bool) -> ControlMessage {
        ControlMessage::EditPattern {
            target: LayerTarget::Edit,
            edit: BankEdit::Select { pattern, now },
        }
    }
}
