//! Prophet Rev2 bank selection parsing for bulk SysEx retrieve.

use synth_core::midi::rev2::program::MAX_BANK;

const PROGRAMS_PER_BANK: u8 = 128;

pub fn programs_per_bank() -> u8 {
    PROGRAMS_PER_BANK
}

/// Parse a bank selection string into a sorted unique list of banks.
///
/// Accepts forms like `0`, `0,2,4`, `0-3`, and `0-3,6`.
pub fn parse_banks_spec(spec: &str) -> Result<Vec<u8>, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("--banks must not be empty".to_string());
    }

    let mut banks = Vec::new();
    for part in trimmed.split(',') {
        let part = part.trim();
        if part.is_empty() {
            return Err("--banks contains an empty entry".to_string());
        }
        if let Some((start, end)) = part.split_once('-') {
            if start.is_empty() || end.is_empty() {
                return Err(format!(
                    "--banks entry `{part}` is not a valid bank or range"
                ));
            }
            let start = parse_bank_value(start.trim(), "--banks")?;
            let end = parse_bank_value(end.trim(), "--banks")?;
            if start > end {
                return Err(format!(
                    "--banks range `{part}` must have start <= end"
                ));
            }
            for bank in start..=end {
                banks.push(bank);
            }
        } else {
            banks.push(parse_bank_value(part, "--banks")?);
        }
    }

    banks.sort_unstable();
    banks.dedup();
    Ok(banks)
}

pub fn all_banks() -> Vec<u8> {
    (0..=MAX_BANK).collect()
}

fn parse_bank_value(value: &str, flag: &str) -> Result<u8, String> {
    if value.is_empty() {
        return Err(format!("{flag} bank value must not be empty"));
    }
    if value.starts_with('-') {
        return Err(format!(
            "{flag} bank must be an integer from 0 to {MAX_BANK} (got `{value}`)"
        ));
    }
    value
        .parse::<u16>()
        .ok()
        .and_then(|candidate| u8::try_from(candidate).ok())
        .filter(|candidate| *candidate <= MAX_BANK)
        .ok_or_else(|| format!("{flag} bank must be an integer from 0 to {MAX_BANK}"))
}

#[cfg(test)]
mod tests {
    use super::{all_banks, parse_banks_spec};

    #[test]
    fn parses_single_bank() {
        assert_eq!(parse_banks_spec("0").unwrap(), vec![0]);
    }

    #[test]
    fn parses_comma_list() {
        assert_eq!(parse_banks_spec("0,2,4").unwrap(), vec![0, 2, 4]);
    }

    #[test]
    fn parses_range() {
        assert_eq!(parse_banks_spec("0-3").unwrap(), vec![0, 1, 2, 3]);
    }

    #[test]
    fn parses_range_and_list() {
        assert_eq!(parse_banks_spec("0-3,6").unwrap(), vec![0, 1, 2, 3, 6]);
    }

    #[test]
    fn dedups_overlap() {
        assert_eq!(parse_banks_spec("0-2,1,2").unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn rejects_empty() {
        assert!(parse_banks_spec("").is_err());
        assert!(parse_banks_spec("  ").is_err());
        assert!(parse_banks_spec("0,,1").is_err());
    }

    #[test]
    fn rejects_out_of_range() {
        assert!(parse_banks_spec("8").is_err());
        assert!(parse_banks_spec("0-8").is_err());
    }

    #[test]
    fn rejects_negative_and_malformed() {
        assert!(parse_banks_spec("-1").is_err());
        assert!(parse_banks_spec("0--1").is_err());
    }

    #[test]
    fn rejects_inverted_range() {
        assert!(parse_banks_spec("3-1").is_err());
    }

    #[test]
    fn all_banks_covers_zero_through_seven() {
        assert_eq!(all_banks(), vec![0, 1, 2, 3, 4, 5, 6, 7]);
    }
}
