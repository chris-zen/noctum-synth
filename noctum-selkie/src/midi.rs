//! What MIDI messages mean to Selkie, the same for every host.
//!
//! A host finds the messages in what its port gives it, passes the ones for its
//! channel to [`decode`] and its clock to [`realtime`], and sends on what comes
//! out.

use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget},
    midi::{
        clock::MidiRealtimeEvent,
        nrpn::{self, NrpnDecoder, ParamSend},
    },
};

use crate::{global_param::GlobalParam, param::ParamId};

pub const MOD_WHEEL: u8 = 1;
pub const VOLUME: u8 = 7;
pub const SUSTAIN_PEDAL: u8 = 64;
pub const LEGATO_PEDAL: u8 = 68;
/// Controller of the first of [`KNOBS`], the one many small controllers give
/// their first knob. The others follow it.
pub const FIRST_KNOB: u8 = 70;
pub const ALL_SOUND_OFF: u8 = 120;
pub const RESET_CONTROLLERS: u8 = 121;
pub const ALL_NOTES_OFF: u8 = 123;

/// The parameters that a controller can turn: the knobs, in the order of the
/// panel.
pub const KNOBS: [ParamId; 10] = [
    ParamId::ExciterColour,
    ParamId::ExciterShape,
    ParamId::ExciterContour,
    ParamId::ExciterLevel,
    ParamId::ResonatorStructure,
    ParamId::ResonatorBrightness,
    ParamId::ResonatorDamping,
    ParamId::ResonatorLevel,
    ParamId::PlayGlide,
    ParamId::PlayDamper,
];

/// The controller of each parameter that has one, beside [`LEGATO_PEDAL`].
pub const CONTROLLERS: [(u8, ParamId); 33] = [
    (12, ParamId::ExciterEngine),
    (13, ParamId::ResonatorEngine),
    (14, ParamId::LfoRate),
    (15, ParamId::LfoWave),
    (16, ParamId::EnvelopeAttack),
    (17, ParamId::EnvelopeDecay),
    (18, ParamId::EnvelopeSustain),
    (19, ParamId::EnvelopeRelease),
    (20, ParamId::DelayMix),
    (21, ParamId::DelayTime),
    (22, ParamId::DelayFeedback),
    (23, ParamId::DelayTone),
    (24, ParamId::ReverbMix),
    (25, ParamId::ReverbDecay),
    (26, ParamId::ReverbTone),
    (70, ParamId::ExciterColour),
    (71, ParamId::ExciterShape),
    (72, ParamId::ExciterContour),
    (73, ParamId::ExciterLevel),
    (74, ParamId::ResonatorStructure),
    (75, ParamId::ResonatorBrightness),
    (76, ParamId::ResonatorDamping),
    (77, ParamId::ResonatorLevel),
    (78, ParamId::PlayGlide),
    (79, ParamId::PlayDamper),
    (80, ParamId::Mod1Amount),
    (81, ParamId::Mod2Amount),
    (82, ParamId::Mod3Amount),
    (83, ParamId::Mod4Amount),
    (84, ParamId::Mod5Amount),
    (85, ParamId::Mod6Amount),
    (86, ParamId::Mod7Amount),
    (87, ParamId::Mod8Amount),
];

/// The timbres that NRPN numbers address, as many as a setup can have.
pub const NRPN_TIMBRES: u8 = 4;

/// Timbres are this far apart in NRPN numbers.
pub const NRPN_TIMBRE: u16 = 1024;

/// The timbre and parameter of an NRPN number.
pub fn nrpn_param(number: u16) -> Option<(u8, ParamId)> {
    let timbre = number / NRPN_TIMBRE;
    let id = *ParamId::ALL.get(usize::from(number % NRPN_TIMBRE))?;
    (timbre < u16::from(NRPN_TIMBRES)).then_some((timbre as u8, id))
}

/// The NRPN number of a parameter of the timbre `timbre`.
pub fn nrpn_number(timbre: u8, id: ParamId) -> u16 {
    u16::from(timbre) * NRPN_TIMBRE + id.index().position() as u16
}

/// The controller of a parameter, if it has one.
pub fn controller_of(id: ParamId) -> Option<u8> {
    if id == ParamId::PlayLegato {
        return Some(LEGATO_PEDAL);
    }
    CONTROLLERS
        .into_iter()
        .find_map(|(controller, own)| (own == id).then_some(controller))
}

/// Passes what tells of a parameter of the timbre `timbre` to `emit`. Controllers
/// have no timbre, so only the first one's are sent as such.
pub fn param_messages(
    send: ParamSend,
    channel: u8,
    timbre: u8,
    id: ParamId,
    value: f32,
    emit: impl FnMut([u8; 3]),
) {
    let controller = controller_of(id).filter(|_| timbre == 0);
    let number = nrpn_number(timbre, id);
    send.send(channel, controller, number, id.spec(), value, emit);
}

/// Takes `message` if it is a controller of NRPN, and passes what it sets to
/// `emit`. A timbre is addressed by the number.
pub fn decode_nrpn(
    decoder: &mut NrpnDecoder,
    message: &[u8],
    mut emit: impl FnMut(ControlMessage),
) -> bool {
    let [status, controller, value @ 0..=127] = *message else {
        return false;
    };
    if status & 0xf0 != 0xb0 || !nrpn::is_nrpn(controller) {
        return false;
    }
    let limit = |number| nrpn_param(number).map_or(0, |(_, id)| nrpn::limit(id.spec()));
    if let Some(set) = decoder.control_change(status & 0x0f, controller, value, limit)
        && let Some((timbre, id)) = nrpn_param(set.number)
    {
        emit(ControlMessage::SetParam {
            target: LayerTarget::Explicit(LayerIndex(timbre)),
            param: id.into(),
            value: nrpn::value_of(id.spec(), set.value),
        });
    }
    true
}

/// The most messages that [`decode`] makes of one.
pub const MAX_DECODED: usize = RESET.len();

/// Lifts the pedal, brings the pitch wheel back to the middle and the mod wheel
/// down, and lets go of the aftertouch.
pub const RESET: [ControlMessage; 4] = [
    ControlMessage::SustainPedal { pressed: false },
    ControlMessage::PitchBend { value: 0.0 },
    ControlMessage::ModWheel { value: 0.0 },
    ControlMessage::Pressure { value: 0.0 },
];

/// Passes what the channel message `message` asks for to `emit`: at most
/// [`MAX_DECODED`] messages, and none if it is not one that Selkie takes.
/// `knob` tells which parameter a controller turns; [`default_knob`] is one.
///
/// The channel is not looked at. The synth is mono, so polyphonic aftertouch
/// counts as that of the channel.
pub fn decode(
    message: &[u8],
    knob: impl FnOnce(u8) -> Option<ParamId>,
    mut emit: impl FnMut(ControlMessage),
) {
    let (status, first, second) = match *message {
        // Channel aftertouch has one byte of data.
        [status, pressure] if status & 0xf0 == 0xd0 => (status, pressure, 0),
        [status, first, second] if status & 0xf0 != 0xd0 => (status, first, second),
        _ => return,
    };
    if first > 127 || second > 127 {
        return;
    }
    match status & 0xf0 {
        0x90 if second > 0 => emit(ControlMessage::NoteOn {
            note: first,
            velocity: amount(second),
        }),
        0x80 | 0x90 => emit(ControlMessage::NoteOff { note: first }),
        0xa0 => emit(ControlMessage::Pressure {
            value: amount(second),
        }),
        0xb0 => controller(first, second, knob, emit),
        0xd0 => emit(ControlMessage::Pressure {
            value: amount(first),
        }),
        0xe0 => emit(ControlMessage::PitchBend {
            value: bend(i16::from(first) | i16::from(second) << 7),
        }),
        _ => {}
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
    CONTROLLERS
        .into_iter()
        .find_map(|(own, id)| (own == controller).then_some(id))
}

/// Whether `controller` has a fixed meaning, so that no knob can have it.
pub const fn is_reserved(controller: u8) -> bool {
    matches!(
        controller,
        MOD_WHEEL | VOLUME | SUSTAIN_PEDAL | LEGATO_PEDAL | ALL_SOUND_OFF..=127
    ) || nrpn::is_nrpn(controller)
}

fn controller(
    controller: u8,
    value: u8,
    knob: impl FnOnce(u8) -> Option<ParamId>,
    mut emit: impl FnMut(ControlMessage),
) {
    let is_down = value >= 64;
    match controller {
        MOD_WHEEL => emit(ControlMessage::ModWheel {
            value: amount(value),
        }),
        VOLUME => emit(GlobalParam::MasterVolume(amount(value)).into()),
        SUSTAIN_PEDAL => emit(ControlMessage::SustainPedal { pressed: is_down }),
        LEGATO_PEDAL => emit(set_param(ParamId::PlayLegato, f32::from(u8::from(is_down)))),
        ALL_SOUND_OFF => emit(ControlMessage::ControlChange {
            controller: ALL_SOUND_OFF,
            value: 0.0,
        }),
        RESET_CONTROLLERS => RESET.into_iter().for_each(emit),
        ALL_NOTES_OFF => emit(ControlMessage::AllNotesOff),
        _ => {
            if let Some(id) = knob(controller) {
                emit(set_param(id, nrpn::value_of_byte(id.spec(), value)));
            }
        }
    }
}

fn set_param(id: ParamId, value: f32) -> ControlMessage {
    ControlMessage::SetParam {
        target: LayerTarget::Edit,
        param: id.into(),
        value,
    }
}

/// Seven bits as 0 to 1.
fn amount(value: u8) -> f32 {
    f32::from(value) / 127.0
}

/// The 14 bits of the pitch wheel as -1 to 1, with 0 exactly in the middle.
fn bend(position: i16) -> f32 {
    let offset = f32::from(position - 8_192);
    offset / if offset > 0.0 { 8_191.0 } else { 8_192.0 }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use super::*;

    #[test]
    fn notes() {
        let on = ControlMessage::NoteOn {
            note: 48,
            velocity: 1.0,
        };
        assert_eq!(decoded(&[0x95, 48, 127]), [on]);
        for release in [[0x90, 48, 0], [0x80, 48, 64]] {
            assert_eq!(decoded(&release), [ControlMessage::NoteOff { note: 48 }]);
        }
    }

    #[test]
    fn the_pitch_wheel_reaches_both_ends_and_rests_in_the_middle() {
        for (bytes, value) in [([0, 0], -1.0), ([0, 64], 0.0), ([127, 127], 1.0)] {
            assert_eq!(
                decoded(&[0xe0, bytes[0], bytes[1]]),
                [ControlMessage::PitchBend { value }]
            );
        }
    }

    #[test]
    fn both_aftertouches_are_pressure() {
        let pressed = [ControlMessage::Pressure { value: 1.0 }];
        assert_eq!(decoded(&[0xd3, 127]), pressed);
        assert_eq!(decoded(&[0xa0, 60, 127]), pressed);
    }

    #[test]
    fn the_default_map_gives_every_knob_a_controller_in_panel_order() {
        for (id, controller) in KNOBS.into_iter().zip(70..) {
            assert!(!is_reserved(controller));
            assert_eq!(
                decoded(&[0xb0, controller, 127]),
                [set_param(id, id.spec().max)]
            );
        }
        assert_eq!(decoded(&[0xb0, 69, 127]), []);
        assert_eq!(decoded(&[0xb0, 88, 127]), []);
    }

    /// The numbers are the positions of the preset format.
    /// DAW projects and controllers keep these numbers.
    #[test]
    fn controllers_keep_their_numbers() {
        let mut table: std::vec::Vec<_> = ParamId::ALL
            .into_iter()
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
        for (timbre, id) in (0..NRPN_TIMBRES).flat_map(|t| ParamId::ALL.map(|id| (t, id))) {
            let spec = id.spec();
            let number = nrpn_number(timbre, id);
            assert_eq!(nrpn_param(number), Some((timbre, id)));
            let mut set = Vec::new();
            for message in nrpn::messages(3, number, nrpn::raw_of(spec, spec.max)) {
                assert!(decode_nrpn(&mut decoder, &message, |m| set.push(m)));
            }
            assert_eq!(
                set,
                [ControlMessage::SetParam {
                    target: LayerTarget::Explicit(LayerIndex(timbre)),
                    param: id.into(),
                    value: spec.max,
                }],
                "{id:?}"
            );
        }
    }

    #[test]
    fn controllers_are_free_of_one_another() {
        for (index, (controller, id)) in CONTROLLERS.into_iter().enumerate() {
            assert!(!is_reserved(controller), "{controller}");
            assert!(!(40..=51).contains(&controller), "{controller}");
            for (other, taken) in &CONTROLLERS[index + 1..] {
                assert!(*other != controller && *taken != id, "{controller}");
            }
        }
    }

    #[test]
    fn controllers_with_a_fixed_meaning() {
        let cases = [
            (MOD_WHEEL, 127, ControlMessage::ModWheel { value: 1.0 }),
            (VOLUME, 0, GlobalParam::MasterVolume(0.0).into()),
            (
                SUSTAIN_PEDAL,
                64,
                ControlMessage::SustainPedal { pressed: true },
            ),
            (LEGATO_PEDAL, 63, set_param(ParamId::PlayLegato, 0.0)),
            (
                ALL_SOUND_OFF,
                0,
                ControlMessage::ControlChange {
                    controller: 120,
                    value: 0.0,
                },
            ),
            (ALL_NOTES_OFF, 0, ControlMessage::AllNotesOff),
        ];
        for (controller, value, expected) in cases {
            assert!(is_reserved(controller));
            // No knob can take it.
            let mut messages = Vec::new();
            let knob = |_| Some(ParamId::ResonatorDamping);
            decode(&[0xb0, controller, value], knob, |m| messages.push(m));
            assert_eq!(messages, [expected]);
        }
        assert_eq!(decoded(&[0xb0, RESET_CONTROLLERS, 0]), RESET);
    }

    #[test]
    fn what_is_not_a_message_for_selkie_does_nothing() {
        for message in [
            vec![],
            vec![0xf8],
            vec![0xd0, 127, 0],
            vec![0xa0, 60],
            vec![0xd0, 200],
            vec![0x90, 200, 1],
            vec![0xc0, 1],
        ] {
            assert_eq!(decoded(&message), [], "{message:?}");
        }
    }

    #[test]
    fn clock_and_transport() {
        assert_eq!(
            realtime(&[0xf8], 7),
            Some(MidiRealtimeEvent::TimingClock {
                timestamp_micros: 7
            })
        );
        assert_eq!(realtime(&[0xfc], 7), Some(MidiRealtimeEvent::Stop));
        assert_eq!(realtime(&[0x90, 1, 1], 7), None);
    }

    fn decoded(message: &[u8]) -> Vec<ControlMessage> {
        let mut messages = Vec::new();
        decode(message, default_knob, |message| messages.push(message));
        assert!(messages.len() <= MAX_DECODED);
        messages
    }
}
