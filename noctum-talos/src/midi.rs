//! What MIDI messages mean to Talos, the same for every host.
//!
//! A host finds the messages in what its port gives it, passes the ones for its
//! channel to [`decode`] and its clock to [`realtime`], and sends on what comes
//! out. A selected pattern has to reach its own copy of the patterns too.
//!
//! Program Change is not decoded: it loads a program, which is up to the host.

use noctum_core::{
    ControlMessage,
    control::LayerTarget,
    midi::{
        clock::MidiRealtimeEvent,
        nrpn::{self, NrpnDecoder, ParamSend},
    },
    sequencer::BankEdit,
};

use crate::{
    global_param::GlobalParam,
    kit::{FIRST_VOICE_NOTE, VOICES},
    param::{KitParam, ParamId, VoiceParam},
};

pub const VOLUME: u8 = 7;
/// Controller of the level of the first voice, the one many small controllers give their
/// first knob. Those of the others follow it.
pub const FIRST_KNOB: u8 = 70;
pub const ALL_SOUND_OFF: u8 = 120;
pub const ALL_NOTES_OFF: u8 = 123;

/// The controller of the tune, decay and color of the first voice. Those of the
/// others follow each.
pub const FIRST_TUNE: u8 = 12;
pub const FIRST_DECAY: u8 = 20;
pub const FIRST_COLOR: u8 = 80;
/// The controllers of the parameters of the kit that have one.
pub const KIT_CONTROLLERS: [(u8, KitParam); 4] = [
    (88, KitParam::Drive),
    (89, KitParam::DelayTime),
    (90, KitParam::DelayFeedback),
    (91, KitParam::ReverbDecay),
];

/// Voices are this far apart in NRPN numbers, and the kit starts here.
pub const NRPN_VOICE: u16 = 128;
pub const NRPN_KIT: u16 = 1024;

/// The parameter of an NRPN number.
pub fn nrpn_param(number: u16) -> Option<ParamId> {
    if let Some(position) = number.checked_sub(NRPN_KIT) {
        return KitParam::ALL
            .get(usize::from(position))
            .copied()
            .map(ParamId::Kit);
    }
    let voice = number / NRPN_VOICE;
    let param = VoiceParam::ALL.get(usize::from(number % NRPN_VOICE))?;
    (usize::from(voice) < VOICES).then_some(ParamId::Voice(voice as u8, *param))
}

/// The NRPN number of a parameter.
pub fn nrpn_number(id: ParamId) -> u16 {
    match id {
        ParamId::Voice(voice, param) => u16::from(voice) * NRPN_VOICE + param as u16,
        ParamId::Kit(param) => NRPN_KIT + param as u16,
    }
}

/// The controller of a parameter, if it has one.
pub fn controller_of(id: ParamId) -> Option<u8> {
    (0..=127).find(|&controller| default_knob(controller) == Some(id))
}

/// Passes what tells of a parameter to `emit`.
pub fn param_messages(
    send: ParamSend,
    channel: u8,
    id: ParamId,
    value: f32,
    emit: impl FnMut([u8; 3]),
) {
    let number = nrpn_number(id);
    send.send(channel, controller_of(id), number, id.spec(), value, emit);
}

/// Takes `message` if it is a controller of NRPN, and passes what it sets to
/// `emit`.
pub fn decode_nrpn(
    decoder: &mut NrpnDecoder,
    message: &[u8],
    emit: impl FnOnce(ControlMessage),
) -> bool {
    let [status, controller, value @ 0..=127] = *message else {
        return false;
    };
    if status & 0xf0 != 0xb0 || !nrpn::is_nrpn(controller) {
        return false;
    }
    let limit = |number| nrpn_param(number).map_or(0, |id| nrpn::limit(id.spec()));
    if let Some(set) = decoder.control_change(status & 0x0f, controller, value, limit)
        && let Some(id) = nrpn_param(set.number)
    {
        emit(ControlMessage::edit_param(
            id,
            nrpn::value_of(id.spec(), set.value),
        ));
    }
    true
}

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
            let value = nrpn::value_of_byte(id.spec(), second);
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

/// The parameter that `controller` turns unless the player has chosen otherwise.
pub fn default_knob(controller: u8) -> Option<ParamId> {
    let voices = [
        (FIRST_KNOB, VoiceParam::Level),
        (FIRST_TUNE, VoiceParam::Tune),
        (FIRST_DECAY, VoiceParam::Decay),
        (FIRST_COLOR, VoiceParam::Color),
    ];
    for (first, param) in voices {
        if let Some(voice) = controller.checked_sub(first)
            && usize::from(voice) < VOICES
        {
            return Some(ParamId::Voice(voice, param));
        }
    }
    KIT_CONTROLLERS
        .into_iter()
        .find_map(|(own, param)| (own == controller).then_some(ParamId::Kit(param)))
}

/// Whether `controller` has a fixed meaning, so that no parameter can have it.
pub const fn is_reserved(controller: u8) -> bool {
    matches!(controller, VOLUME | ALL_SOUND_OFF..=127) || nrpn::is_nrpn(controller)
}

/// Seven bits as 0 to 1.
fn amount(value: u8) -> f32 {
    f32::from(value) / 127.0
}

#[cfg(test)]
mod tests {
    extern crate std;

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
        assert_eq!(default_knob(19), Some(ParamId::Voice(7, VoiceParam::Tune)));
        assert_eq!(default_knob(91), Some(ParamId::Kit(KitParam::ReverbDecay)));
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

    /// DAW projects and controllers keep these numbers.
    #[test]
    fn controllers_keep_their_numbers() {
        let mut table: std::vec::Vec<_> = ParamId::all()
            .filter_map(|id| Some((controller_of(id)?, id.spec().key)))
            .collect();
        table.sort_unstable();
        let table: std::string::String = table
            .iter()
            .map(|(controller, key)| std::format!("{controller}\t{key}\n"))
            .collect();
        let golden = include_str!("../tests/golden/controllers-v1.txt");
        assert_eq!(table, golden, "got:\n{table}");
    }

    #[test]
    fn every_parameter_comes_back_from_its_nrpn() {
        let mut decoder = NrpnDecoder::default();
        for id in ParamId::all() {
            let spec = id.spec();
            let number = nrpn_number(id);
            assert_eq!(nrpn_param(number), Some(id));
            let mut set = None;
            for message in nrpn::messages(9, number, nrpn::raw_of(spec, spec.max)) {
                assert!(decode_nrpn(&mut decoder, &message, |m| set = Some(m)));
            }
            assert_eq!(
                set,
                Some(ControlMessage::edit_param(id, spec.max)),
                "{id:?}"
            );
        }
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
