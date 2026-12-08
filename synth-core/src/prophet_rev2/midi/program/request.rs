//! Rev2 SysEx program dump request encode.

use crate::prophet_rev2::midi::program::{
    MAX_BANK, REQUEST_EDIT_BUFFER_COMMAND, REQUEST_EDIT_BUFFER_SYSEX_LEN, REQUEST_PROGRAM_COMMAND,
    REQUEST_PROGRAM_SYSEX_LEN, SYSEX_END, SYSEX_MANUFACTURER, SYSEX_MODEL, SYSEX_START, SysexError,
};

const REQUEST_PROGRAM_HEADER: [u8; 4] = [
    SYSEX_START,
    SYSEX_MANUFACTURER,
    SYSEX_MODEL,
    REQUEST_PROGRAM_COMMAND,
];

const REQUEST_EDIT_BUFFER_HEADER: [u8; 4] = [
    SYSEX_START,
    SYSEX_MANUFACTURER,
    SYSEX_MODEL,
    REQUEST_EDIT_BUFFER_COMMAND,
];

/// Encode a Prophet Rev2 Request Program Dump message.
pub fn program_dump(bank: u8, program: u8, output: &mut [u8]) -> Result<usize, SysexError> {
    if bank > MAX_BANK {
        return Err(SysexError::InvalidBank);
    }
    if program & 0x80 != 0 {
        return Err(SysexError::NonSevenBitData);
    }
    if output.len() < REQUEST_PROGRAM_SYSEX_LEN {
        return Err(SysexError::OutputTooSmall);
    }

    output[..4].copy_from_slice(&REQUEST_PROGRAM_HEADER);
    output[4] = bank;
    output[5] = program;
    output[6] = SYSEX_END;
    Ok(REQUEST_PROGRAM_SYSEX_LEN)
}

/// Encode a Prophet Rev2 Request Program Edit Buffer Dump message.
pub fn program_edit_buffer(output: &mut [u8]) -> Result<usize, SysexError> {
    if output.len() < REQUEST_EDIT_BUFFER_SYSEX_LEN {
        return Err(SysexError::OutputTooSmall);
    }

    output[..4].copy_from_slice(&REQUEST_EDIT_BUFFER_HEADER);
    output[4] = SYSEX_END;
    Ok(REQUEST_EDIT_BUFFER_SYSEX_LEN)
}

#[cfg(test)]
mod tests {
    use super::{program_dump, program_edit_buffer};
    use crate::prophet_rev2::midi::program::{
        REQUEST_EDIT_BUFFER_SYSEX_LEN, REQUEST_PROGRAM_SYSEX_LEN, SysexError,
    };

    #[test]
    fn program_dump_matches_users_guide_examples() {
        let cases = [
            (0, 0, [0xf0, 0x01, 0x2f, 0x05, 0x00, 0x00, 0xf7]),
            (3, 42, [0xf0, 0x01, 0x2f, 0x05, 0x03, 0x2a, 0xf7]),
            (7, 127, [0xf0, 0x01, 0x2f, 0x05, 0x07, 0x7f, 0xf7]),
        ];
        for (bank, program, expected) in cases {
            let mut output = [0_u8; REQUEST_PROGRAM_SYSEX_LEN];
            let len = program_dump(bank, program, &mut output).unwrap();
            assert_eq!(len, REQUEST_PROGRAM_SYSEX_LEN);
            assert_eq!(output, expected);
        }
    }

    #[test]
    fn program_dump_rejects_invalid_bank_and_program() {
        let mut output = [0_u8; REQUEST_PROGRAM_SYSEX_LEN];
        assert_eq!(
            program_dump(8, 0, &mut output),
            Err(SysexError::InvalidBank)
        );
        assert_eq!(
            program_dump(0, 0x80, &mut output),
            Err(SysexError::NonSevenBitData)
        );
        assert_eq!(
            program_dump(0, 0, &mut [0_u8; REQUEST_PROGRAM_SYSEX_LEN - 1]),
            Err(SysexError::OutputTooSmall)
        );
    }

    #[test]
    fn edit_buffer_request_matches_users_guide() {
        let mut output = [0_u8; REQUEST_EDIT_BUFFER_SYSEX_LEN];
        let len = program_edit_buffer(&mut output).unwrap();
        assert_eq!(len, REQUEST_EDIT_BUFFER_SYSEX_LEN);
        assert_eq!(output, [0xf0, 0x01, 0x2f, 0x06, 0xf7]);
    }
}
