//! NRPN: a parameter number and a value of 14 bits each, in controllers.

use crate::param::{ParamKind, ParamSpec, ParamUnit};

pub const DATA_ENTRY: u8 = 6;
pub const DATA_ENTRY_FINE: u8 = 38;
pub const DATA_INCREMENT: u8 = 96;
pub const DATA_DECREMENT: u8 = 97;
pub const NUMBER_FINE: u8 = 98;
pub const NUMBER: u8 = 99;
pub const RPN_FINE: u8 = 100;
pub const RPN: u8 = 101;

/// The most a number or a value can be.
pub const MAX: u16 = 0x3fff;

const CHANNELS: usize = 16;
const BIPOLAR_CENTRE: u16 = 8_192;

/// Whether NRPN uses `controller`, so that no knob can have it.
pub const fn is_nrpn(controller: u8) -> bool {
    matches!(
        controller,
        DATA_ENTRY | DATA_ENTRY_FINE | DATA_INCREMENT..=RPN
    )
}

/// What a controller of NRPN asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nrpn {
    pub number: u16,
    pub value: u16,
}

#[derive(Debug, Clone, Copy, Default)]
struct Channel {
    number: Option<u8>,
    number_fine: Option<u8>,
    data: Option<u8>,
    value: Option<u16>,
}

impl Channel {
    fn number(&self) -> Option<u16> {
        Some(u16::from(self.number?) << 7 | u16::from(self.number_fine?))
    }
}

/// Puts the controllers of each channel together. A value is complete with its
/// fine byte.
#[derive(Debug, Clone, Default)]
pub struct NrpnDecoder {
    channels: [Channel; CHANNELS],
}

impl NrpnDecoder {
    /// Takes a controller for which [`is_nrpn`] holds, and returns what it
    /// completes. `limit` gives the most the value of a number can be, so that
    /// steps stop there.
    pub fn control_change(
        &mut self,
        channel: u8,
        controller: u8,
        value: u8,
        limit: impl Fn(u16) -> u16,
    ) -> Option<Nrpn> {
        let state = &mut self.channels[usize::from(channel & 0x0f)];
        let value = value & 0x7f;
        match controller {
            NUMBER | NUMBER_FINE => {
                let previous = state.number();
                if controller == NUMBER {
                    state.number = Some(value);
                } else {
                    state.number_fine = Some(value);
                }
                state.data = None;
                if state.number() != previous {
                    state.value = None;
                }
                None
            }
            // What follows is for a registered parameter, of which none is taken.
            RPN | RPN_FINE => {
                *state = Channel::default();
                None
            }
            DATA_ENTRY => {
                state.data = Some(value);
                None
            }
            DATA_ENTRY_FINE => {
                let number = state.number()?;
                let new = u16::from(state.data?) << 7 | u16::from(value);
                let new = new.min(limit(number));
                state.value = Some(new);
                Some(Nrpn { number, value: new })
            }
            DATA_INCREMENT | DATA_DECREMENT => {
                let number = state.number()?;
                let old = state.value?;
                let new = if controller == DATA_INCREMENT {
                    old.saturating_add(1)
                } else {
                    old.saturating_sub(1)
                };
                let new = new.min(limit(number));
                state.value = Some(new);
                Some(Nrpn { number, value: new })
            }
            _ => None,
        }
    }
}

/// The four controller messages that set `number` to `value` on `channel`.
pub fn messages(channel: u8, number: u16, value: u16) -> [[u8; 3]; 4] {
    let status = 0xb0 | (channel & 0x0f);
    let high = |x: u16| (x >> 7) as u8 & 0x7f;
    let low = |x: u16| x as u8 & 0x7f;
    [
        [status, NUMBER, high(number)],
        [status, NUMBER_FINE, low(number)],
        [status, DATA_ENTRY, high(value)],
        [status, DATA_ENTRY_FINE, low(value)],
    ]
}

/// How a change of a parameter is sent back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum ParamSend {
    Off,
    /// As a controller if the parameter has one, else as an NRPN.
    #[default]
    Cc,
    /// Always as an NRPN, at its full resolution.
    Nrpn,
}

impl ParamSend {
    pub const ALL: [Self; 3] = [Self::Off, Self::Cc, Self::Nrpn];

    /// What a settings file keeps.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Cc => "cc",
            Self::Nrpn => "nrpn",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|send| send.name() == name)
    }

    /// Passes the messages that tell of `value` to `emit`, one by one. `controller`
    /// is that of the parameter, if it has one, and `number` its NRPN.
    pub fn send(
        self,
        channel: u8,
        controller: Option<u8>,
        number: u16,
        spec: &ParamSpec,
        value: f32,
        mut emit: impl FnMut([u8; 3]),
    ) {
        match (self, controller) {
            (Self::Off, _) => {}
            (Self::Cc, Some(controller)) => {
                emit([0xb0 | (channel & 0x0f), controller, byte_of(spec, value)])
            }
            _ => messages(channel, number, raw_of(spec, value))
                .into_iter()
                .for_each(emit),
        }
    }
}

/// Whether the value of `spec` is sent as itself: an index, a note or a tempo.
fn counts(spec: &ParamSpec) -> bool {
    matches!(
        spec.kind,
        ParamKind::Toggle
            | ParamKind::Choice { .. }
            | ParamKind::Continuous(ParamUnit::Bpm | ParamUnit::NoteIndex)
    )
}

/// The most the value of `spec` is over NRPN.
pub fn limit(spec: &ParamSpec) -> u16 {
    if counts(spec) { spec.max as u16 } else { MAX }
}

/// The value of `spec` that `raw` stands for.
pub fn value_of(spec: &ParamSpec, raw: u16) -> f32 {
    let raw = raw.min(limit(spec));
    if counts(spec) {
        spec.clamp(f32::from(raw))
    } else if spec.min < 0.0 {
        let offset = f32::from(raw) - f32::from(BIPOLAR_CENTRE);
        if offset > 0.0 {
            spec.max * offset / f32::from(MAX - BIPOLAR_CENTRE)
        } else {
            -spec.min * offset / f32::from(BIPOLAR_CENTRE)
        }
    } else {
        spec.min + f32::from(raw) / f32::from(MAX) * (spec.max - spec.min)
    }
}

/// What `value` of `spec` is sent as.
pub fn raw_of(spec: &ParamSpec, value: f32) -> u16 {
    let value = spec.clamp(value);
    let raw = if counts(spec) {
        value
    } else if spec.min < 0.0 {
        let steps = if value > 0.0 {
            value / spec.max * f32::from(MAX - BIPOLAR_CENTRE)
        } else {
            -value / spec.min * f32::from(BIPOLAR_CENTRE)
        };
        f32::from(BIPOLAR_CENTRE) + steps
    } else {
        (value - spec.min) / (spec.max - spec.min) * f32::from(MAX)
    };
    // The value is not negative, so this rounds.
    (raw + 0.5) as u16
}

/// The value of `spec` that the byte of a controller stands for: the whole range
/// in 7 bits, with 64 the middle of a range from -1 to 1.
pub fn value_of_byte(spec: &ParamSpec, byte: u8) -> f32 {
    let byte = byte & 0x7f;
    if spec.min < 0.0 {
        let offset = f32::from(byte) - 64.0;
        if offset > 0.0 {
            spec.max * offset / 63.0
        } else {
            -spec.min * offset / 64.0
        }
    } else {
        spec.clamp(spec.min + f32::from(byte) / 127.0 * (spec.max - spec.min))
    }
}

/// The byte of a controller that stands for `value`.
pub fn byte_of(spec: &ParamSpec, value: f32) -> u8 {
    let value = spec.clamp(value);
    let byte = if spec.min < 0.0 {
        64.0 + if value > 0.0 {
            value / spec.max * 63.0
        } else {
            -value / spec.min * 64.0
        }
    } else {
        (value - spec.min) / (spec.max - spec.min) * 127.0
    };
    (byte + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_complete_with_its_fine_byte_and_steps_stop_at_the_limit() {
        let mut decoder = NrpnDecoder::default();
        let mut set = |controller, value| decoder.control_change(2, controller, value, |_| 5);
        for (controller, value) in [(NUMBER, 1), (NUMBER_FINE, 2), (DATA_ENTRY, 0)] {
            assert_eq!(set(controller, value), None);
        }
        let nrpn = |value| Some(Nrpn { number: 130, value });
        assert_eq!(set(DATA_ENTRY_FINE, 4), nrpn(4));
        assert_eq!(set(DATA_INCREMENT, 0), nrpn(5));
        assert_eq!(set(DATA_INCREMENT, 0), nrpn(5));
        assert_eq!(set(DATA_DECREMENT, 0), nrpn(4));
        assert_eq!(set(RPN, 127), None);
        assert_eq!(set(DATA_ENTRY_FINE, 1), None);
    }

    #[test]
    fn reselecting_the_same_number_keeps_the_value_for_steps() {
        let mut decoder = NrpnDecoder::default();
        let mut set = |controller, value| decoder.control_change(2, controller, value, |_| MAX);
        for [_, controller, value] in messages(2, 130, 127) {
            set(controller, value);
        }
        for (step, value) in [(DATA_INCREMENT, 128), (DATA_DECREMENT, 127)] {
            set(NUMBER, 1);
            set(NUMBER_FINE, 2);
            assert_eq!(set(step, 0), Some(Nrpn { number: 130, value }));
        }
        set(NUMBER_FINE, 3);
        assert_eq!(set(DATA_INCREMENT, 0), None);
    }

    #[test]
    fn a_range_from_minus_one_rests_exactly_in_the_middle() {
        let spec = ParamSpec {
            index: crate::param::ParamIndex(0),
            key: "pan",
            label: "Pan",
            group: "voice",
            kind: ParamKind::Continuous(ParamUnit::Bipolar),
            min: -1.0,
            max: 1.0,
            description: "",
            hidden: false,
        };
        for (raw, value) in [(0, -1.0), (BIPOLAR_CENTRE, 0.0), (MAX, 1.0)] {
            assert_eq!(value_of(&spec, raw), value);
            assert_eq!(raw_of(&spec, value), raw);
        }
        for (byte, value) in [(0, -1.0), (64, 0.0), (127, 1.0)] {
            assert_eq!(value_of_byte(&spec, byte), value);
            assert_eq!(byte_of(&spec, value), byte);
        }
    }
}
