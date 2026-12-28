//! Byte-for-byte comparison of Rev2 Program Data `.syx` files.

use noctum_hesper::instrument::midi::{
    PROGRAM_DATA_SYSEX_LEN,
    program::{BANK_OFFSET, PROGRAM_OFFSET},
};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SyxCompareError {
    #[error("left file length {len} is not a multiple of {PROGRAM_DATA_SYSEX_LEN}")]
    InvalidLeftLength { len: usize },
    #[error("right file length {len} is not a multiple of {PROGRAM_DATA_SYSEX_LEN}")]
    InvalidRightLength { len: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyxMismatch {
    pub slot: usize,
    pub bank: u8,
    pub program: u8,
    pub byte_offset: usize,
    pub left: u8,
    pub right: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyxCompareReport {
    pub left_programs: usize,
    pub right_programs: usize,
    pub compared_slots: usize,
    pub length_mismatch: bool,
    pub total_mismatched_bytes: usize,
    pub mismatches: Vec<SyxMismatch>,
}

impl SyxCompareReport {
    pub fn is_identical(&self) -> bool {
        !self.length_mismatch && self.total_mismatched_bytes == 0
    }

    pub fn mismatches_truncated(&self) -> bool {
        self.mismatches.len() < self.total_mismatched_bytes
    }
}

pub fn compare_rev2_syx(
    left: &[u8],
    right: &[u8],
    max_mismatches: usize,
) -> Result<SyxCompareReport, SyxCompareError> {
    if !left.len().is_multiple_of(PROGRAM_DATA_SYSEX_LEN) {
        return Err(SyxCompareError::InvalidLeftLength { len: left.len() });
    }
    if !right.len().is_multiple_of(PROGRAM_DATA_SYSEX_LEN) {
        return Err(SyxCompareError::InvalidRightLength { len: right.len() });
    }

    let left_programs = left.len() / PROGRAM_DATA_SYSEX_LEN;
    let right_programs = right.len() / PROGRAM_DATA_SYSEX_LEN;
    let compared_slots = left_programs.min(right_programs);
    let length_mismatch = left_programs != right_programs;

    let mut mismatches = Vec::new();
    let mut total_mismatched_bytes = 0usize;
    for slot in 0..compared_slots {
        let left_offset = slot * PROGRAM_DATA_SYSEX_LEN;
        let right_offset = slot * PROGRAM_DATA_SYSEX_LEN;
        let left_message = &left[left_offset..left_offset + PROGRAM_DATA_SYSEX_LEN];
        let right_message = &right[right_offset..right_offset + PROGRAM_DATA_SYSEX_LEN];
        if left_message == right_message {
            continue;
        }
        let bank = left_message[BANK_OFFSET];
        let program = left_message[PROGRAM_OFFSET];
        for (byte_offset, (left_byte, right_byte)) in
            left_message.iter().zip(right_message.iter()).enumerate()
        {
            if left_byte != right_byte {
                total_mismatched_bytes += 1;
                if mismatches.len() < max_mismatches {
                    mismatches.push(SyxMismatch {
                        slot,
                        bank,
                        program,
                        byte_offset,
                        left: *left_byte,
                        right: *right_byte,
                    });
                }
            }
        }
    }

    Ok(SyxCompareReport {
        left_programs,
        right_programs,
        compared_slots,
        length_mismatch,
        total_mismatched_bytes,
        mismatches,
    })
}

pub fn format_compare_report(
    left_path: &str,
    right_path: &str,
    report: &SyxCompareReport,
) -> String {
    let mut lines = Vec::new();
    lines.push(format!("compare {left_path} vs {right_path}"));
    lines.push(format!(
        "programs: left={} right={} compared={}",
        report.left_programs, report.right_programs, report.compared_slots
    ));
    if report.length_mismatch {
        let longer = if report.left_programs > report.right_programs {
            "left"
        } else {
            "right"
        };
        lines.push(format!(
            "length mismatch: program counts differ ({longer} is longer; only first {} slots compared)",
            report.compared_slots
        ));
    }
    if report.total_mismatched_bytes == 0 {
        lines.push("mismatched bytes: 0".to_string());
        if report.is_identical() {
            lines.push("result: identical".to_string());
        } else {
            lines.push("result: length differs; compared slots match".to_string());
        }
    } else if report.mismatches_truncated() {
        lines.push(format!(
            "mismatched bytes: {} (showing first {})",
            report.total_mismatched_bytes,
            report.mismatches.len()
        ));
        for mismatch in &report.mismatches {
            lines.push(format_mismatch_line(mismatch));
        }
        lines.push("result: differ".to_string());
    } else {
        lines.push(format!(
            "mismatched bytes: {}",
            report.total_mismatched_bytes
        ));
        for mismatch in &report.mismatches {
            lines.push(format_mismatch_line(mismatch));
        }
        lines.push("result: differ".to_string());
    }
    lines.join("\n")
}

fn format_mismatch_line(mismatch: &SyxMismatch) -> String {
    format!(
        "  bank {} program {} slot {} byte {}: left=0x{:02x} right=0x{:02x}",
        mismatch.bank,
        mismatch.program,
        mismatch.slot,
        mismatch.byte_offset,
        mismatch.left,
        mismatch.right
    )
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::{StoredProgram, midi::encode};

    use super::{SyxCompareError, compare_rev2_syx};

    fn encode_slot(bank: u8, program: u8) -> Vec<u8> {
        let mut message = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(bank, program, &StoredProgram::default(), &mut message).unwrap();
        message
    }

    #[test]
    fn identical_files_report_zero_mismatches() {
        let mut file = Vec::new();
        for program in 0..3 {
            file.extend_from_slice(&encode_slot(0, program));
        }
        let report = compare_rev2_syx(&file, &file, 32).unwrap();
        assert!(report.is_identical());
        assert_eq!(report.compared_slots, 3);
        assert_eq!(report.total_mismatched_bytes, 0);
        assert!(report.mismatches.is_empty());
    }

    #[test]
    fn flipped_byte_reports_slot_and_sysex_bank_program() {
        let mut left = Vec::new();
        left.extend_from_slice(&encode_slot(4, 5));
        let mut right = left.clone();
        let byte_offset = 10;
        right[byte_offset] ^= 0x01;

        let report = compare_rev2_syx(&left, &right, 32).unwrap();
        assert!(!report.is_identical());
        assert_eq!(report.total_mismatched_bytes, 1);
        assert_eq!(report.mismatches.len(), 1);
        let mismatch = &report.mismatches[0];
        assert_eq!(mismatch.slot, 0);
        assert_eq!(mismatch.bank, 4);
        assert_eq!(mismatch.program, 5);
        assert_eq!(mismatch.byte_offset, byte_offset);
    }

    #[test]
    fn length_mismatch_is_reported() {
        let mut left = Vec::new();
        for program in 0..3 {
            left.extend_from_slice(&encode_slot(0, program));
        }
        let right = &left[..left.len() - noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        let report = compare_rev2_syx(&left, right, 32).unwrap();
        assert!(report.length_mismatch);
        assert_eq!(report.left_programs, 3);
        assert_eq!(report.right_programs, 2);
        assert_eq!(report.compared_slots, 2);
        assert!(!report.is_identical());
        assert_eq!(report.total_mismatched_bytes, 0);
    }

    #[test]
    fn truncates_shown_mismatches_but_keeps_total() {
        let mut left = Vec::new();
        left.extend_from_slice(&encode_slot(0, 0));
        let mut right = left.clone();
        for byte in &mut right[10..20] {
            *byte ^= 0x01;
        }
        let report = compare_rev2_syx(&left, &right, 3).unwrap();
        assert_eq!(report.total_mismatched_bytes, 10);
        assert_eq!(report.mismatches.len(), 3);
        assert!(report.mismatches_truncated());
    }

    #[test]
    fn rejects_non_multiple_length() {
        let error = compare_rev2_syx(&[0_u8; 10], &[0_u8; 10], 1).unwrap_err();
        assert!(matches!(
            error,
            SyxCompareError::InvalidLeftLength { len: 10 }
        ));
    }
}
