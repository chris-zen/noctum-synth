use crate::{
    domain::MidiChannel,
    midi::MidiTransport,
    targets::{TargetError, cc_status},
};

pub const PARAMETER_MSB_CC: u8 = 99;
pub const PARAMETER_LSB_CC: u8 = 98;
pub const VALUE_MSB_CC: u8 = 6;
pub const VALUE_LSB_CC: u8 = 38;
pub const DATA_INCREMENT_CC: u8 = 96;
pub const DATA_DECREMENT_CC: u8 = 97;
pub const RPN_MSB_CC: u8 = 101;
pub const RPN_LSB_CC: u8 = 100;
pub const NULL_PARAMETER_VALUE: u8 = 127;

pub const MAX_14_BIT: u16 = 0x3FFF;

fn require_14_bit(field: &'static str, value: u16) -> Result<(), TargetError> {
    if value <= MAX_14_BIT {
        Ok(())
    } else {
        Err(TargetError::Message(format!(
            "{field} {value} exceeds the 14-bit NRPN range 0..={MAX_14_BIT}"
        )))
    }
}

fn msb(value: u16) -> u8 {
    ((value >> 7) & 0x7F) as u8
}

fn lsb(value: u16) -> u8 {
    (value & 0x7F) as u8
}

fn select_parameter(
    midi: &mut dyn MidiTransport,
    channel: MidiChannel,
    parameter: u16,
) -> Result<(), TargetError> {
    require_14_bit("nrpn parameter", parameter)?;
    let status = cc_status(channel);
    midi.send(&[status, PARAMETER_MSB_CC, msb(parameter)])?;
    midi.send(&[status, PARAMETER_LSB_CC, lsb(parameter)])?;
    Ok(())
}

pub fn send_nrpn(
    midi: &mut dyn MidiTransport,
    channel: MidiChannel,
    parameter: u16,
    value: u16,
) -> Result<(), TargetError> {
    require_14_bit("nrpn value", value)?;
    select_parameter(midi, channel, parameter)?;
    let status = cc_status(channel);
    midi.send(&[status, VALUE_MSB_CC, msb(value)])?;
    midi.send(&[status, VALUE_LSB_CC, lsb(value)])?;
    Ok(())
}

pub fn send_nrpn_increment(
    midi: &mut dyn MidiTransport,
    channel: MidiChannel,
    parameter: u16,
) -> Result<(), TargetError> {
    select_parameter(midi, channel, parameter)?;
    midi.send(&[cc_status(channel), DATA_INCREMENT_CC, 0])?;
    Ok(())
}

pub fn send_nrpn_decrement(
    midi: &mut dyn MidiTransport,
    channel: MidiChannel,
    parameter: u16,
) -> Result<(), TargetError> {
    select_parameter(midi, channel, parameter)?;
    midi.send(&[cc_status(channel), DATA_DECREMENT_CC, 0])?;
    Ok(())
}

pub fn send_nrpn_reset(
    midi: &mut dyn MidiTransport,
    channel: MidiChannel,
) -> Result<(), TargetError> {
    let status = cc_status(channel);
    midi.send(&[status, RPN_MSB_CC, NULL_PARAMETER_VALUE])?;
    midi.send(&[status, RPN_LSB_CC, NULL_PARAMETER_VALUE])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::MidiChannel,
        midi::FakeMidiTransport,
        targets::nrpn::{send_nrpn, send_nrpn_decrement, send_nrpn_increment, send_nrpn_reset},
    };

    fn channel_1() -> MidiChannel {
        MidiChannel::try_new(1).unwrap()
    }

    #[test]
    fn send_nrpn_emits_select_then_value_msb_lsb() {
        let mut midi = FakeMidiTransport::default();
        send_nrpn(&mut midi, channel_1(), 90, 164).unwrap();
        assert_eq!(
            midi.sent,
            vec![
                vec![0xB0, 99, 0],
                vec![0xB0, 98, 90],
                vec![0xB0, 6, 1],
                vec![0xB0, 38, 36],
            ]
        );
    }

    #[test]
    fn send_nrpn_encodes_14_bit_boundaries() {
        let mut midi = FakeMidiTransport::default();
        send_nrpn(&mut midi, channel_1(), 0x3FFF, 0x3FFF).unwrap();
        assert_eq!(
            midi.sent,
            vec![
                vec![0xB0, 99, 127],
                vec![0xB0, 98, 127],
                vec![0xB0, 6, 127],
                vec![0xB0, 38, 127],
            ]
        );

        let mut zero = FakeMidiTransport::default();
        send_nrpn(&mut zero, channel_1(), 0, 0).unwrap();
        assert_eq!(
            zero.sent,
            vec![
                vec![0xB0, 99, 0],
                vec![0xB0, 98, 0],
                vec![0xB0, 6, 0],
                vec![0xB0, 38, 0],
            ]
        );
    }

    #[test]
    fn send_nrpn_uses_requested_channel() {
        let mut midi = FakeMidiTransport::default();
        let channel = MidiChannel::try_new(16).unwrap();
        send_nrpn(&mut midi, channel, 1024, 12).unwrap();
        assert_eq!(midi.sent[0], vec![0xBF, 99, 8]);
        assert_eq!(midi.sent[1], vec![0xBF, 98, 0]);
    }

    #[test]
    fn send_nrpn_rejects_out_of_range_values() {
        let mut midi = FakeMidiTransport::default();
        assert!(send_nrpn(&mut midi, channel_1(), 0x4000, 0).is_err());
        assert!(send_nrpn(&mut midi, channel_1(), 0, 0x4000).is_err());
        assert!(midi.sent.is_empty());
    }

    #[test]
    fn increment_and_decrement_select_then_bump() {
        let mut midi = FakeMidiTransport::default();
        send_nrpn_increment(&mut midi, channel_1(), 1025).unwrap();
        assert_eq!(
            midi.sent,
            vec![vec![0xB0, 99, 8], vec![0xB0, 98, 1], vec![0xB0, 96, 0]]
        );

        let mut dec = FakeMidiTransport::default();
        send_nrpn_decrement(&mut dec, channel_1(), 7).unwrap();
        assert_eq!(
            dec.sent,
            vec![vec![0xB0, 99, 0], vec![0xB0, 98, 7], vec![0xB0, 97, 0]]
        );

        let mut bad = FakeMidiTransport::default();
        assert!(send_nrpn_increment(&mut bad, channel_1(), 0x4000).is_err());
        assert!(send_nrpn_decrement(&mut bad, channel_1(), 0x4000).is_err());
    }

    #[test]
    fn reset_sends_null_rpn_pair() {
        let mut midi = FakeMidiTransport::default();
        send_nrpn_reset(&mut midi, channel_1()).unwrap();
        assert_eq!(midi.sent, vec![vec![0xB0, 101, 127], vec![0xB0, 100, 127]]);
    }
}
