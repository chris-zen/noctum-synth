//! Times in a recording, written the way a listener reads them from a player.

use crate::error::Error;

/// A span of a recording in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub start_s: f64,
    pub end_s: f64,
}

impl Region {
    pub fn duration_s(&self) -> f64 {
        self.end_s - self.start_s
    }
}

/// Parses `83.5`, `1:23`, `01:23.250` or `1:02:03` into seconds.
pub fn parse_time(text: &str) -> Result<f64, Error> {
    let invalid = || {
        Error::Invalid(format!(
            "Cannot read the time {text:?}; use seconds (83.5), m:ss (1:23) or h:mm:ss"
        ))
    };
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return Err(invalid());
    }
    let mut seconds = 0.0;
    for (index, part) in parts.iter().enumerate() {
        let is_last = index + 1 == parts.len();
        let plain = !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (is_last && byte == b'.'));
        let value: f64 = part.parse().ok().filter(|_| plain).ok_or_else(invalid)?;
        // Only the leading field may reach 60: "90" and "90:00" are fine, "1:90" is not.
        if index > 0 && value >= 60.0 {
            return Err(invalid());
        }
        seconds = seconds * 60.0 + value;
    }
    Ok(seconds)
}

/// Seconds as `m:ss.mmm`.
pub fn format_time(seconds: f64) -> String {
    let millis = (seconds.max(0.0) * 1000.0).round() as u64;
    format!(
        "{}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    )
}

#[cfg(test)]
mod tests {
    use crate::time::{format_time, parse_time};

    #[test]
    fn reads_player_times() {
        assert_eq!(parse_time("83.5").unwrap(), 83.5);
        assert_eq!(parse_time("1:23").unwrap(), 83.0);
        assert_eq!(parse_time("01:23.250").unwrap(), 83.25);
        assert_eq!(parse_time("1:02:03").unwrap(), 3723.0);
        assert_eq!(parse_time(" 0 ").unwrap(), 0.0);
    }

    #[test]
    fn rejects_what_is_not_a_time() {
        for text in [
            "", "1:", ":10", "-3", "1:90", "1.5:00", "abc", "1:2:3:4", "inf", "1e3",
        ] {
            assert!(parse_time(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn writes_minutes_and_seconds() {
        assert_eq!(format_time(83.25), "1:23.250");
        assert_eq!(format_time(0.0), "0:00.000");
    }
}
