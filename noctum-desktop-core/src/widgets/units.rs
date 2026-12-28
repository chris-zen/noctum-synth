//! Values as knob readouts show them, and back from what is typed.

use crate::note_name::NoteNaming;

/// Hertz without the unit, with more decimals the lower it is.
pub fn format_hz(value: f32) -> String {
    if value >= 100.0 {
        format!("{value:.0}")
    } else if value >= 10.0 {
        format!("{value:.1}")
    } else if value >= 1.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.3}")
    }
}

/// Hertz or kilohertz, with the unit.
pub fn format_hz_with_unit(value: f32) -> String {
    if value >= 1000.0 {
        format!("{:.2} kHz", value / 1000.0)
    } else if value >= 100.0 {
        format!("{value:.0} Hz")
    } else if value >= 10.0 {
        format!("{value:.1} Hz")
    } else {
        format!("{value:.2} Hz")
    }
}

/// Hertz from `3 kHz`, `250 Hz`, or a bare number in the unit that
/// [`format_hz_with_unit`] shows for `shown_hz`.
pub fn parse_hz_text(text: &str, shown_hz: f32) -> Option<f32> {
    let trimmed = text.trim().to_ascii_lowercase();
    let (number, scale) = if let Some(rest) = trimmed.strip_suffix("khz") {
        (rest.trim(), 1000.0)
    } else if let Some(rest) = trimmed.strip_suffix("hz") {
        (rest.trim(), 1.0)
    } else if shown_hz >= 1000.0 {
        (trimmed.as_str(), 1000.0)
    } else {
        (trimmed.as_str(), 1.0)
    };
    Some(number.parse::<f32>().ok()? * scale)
}

pub fn format_seconds_display(seconds: f32) -> String {
    if seconds < 1.0 {
        format!("{:.0}\u{a0}ms", seconds * 1000.0)
    } else {
        format!("{:.2}\u{a0}s", seconds)
    }
}

/// Seconds from `2 s`, `250 ms`, or a bare number in the unit that
/// [`format_seconds_display`] shows for `shown_seconds`.
pub fn parse_seconds_text(text: &str, shown_seconds: f32) -> Option<f32> {
    let trimmed = text.trim().to_ascii_lowercase();
    let (number, scale) = if let Some(rest) = trimmed.strip_suffix("ms") {
        (rest, 0.001)
    } else if let Some(rest) = trimmed.strip_suffix('s') {
        (rest, 1.0)
    } else if shown_seconds < 1.0 {
        (trimmed.as_str(), 0.001)
    } else {
        (trimmed.as_str(), 1.0)
    };
    Some(number.trim().parse::<f32>().ok()? * scale)
}

/// Name of the note a knob from 0 to `max` is at.
pub fn format_note_value(naming: NoteNaming, value: f32, max: f32) -> String {
    naming.name(value.clamp(0.0, max) as i32)
}

/// Note number from a name, up to `max`.
pub fn parse_note_value(naming: NoteNaming, text: &str, max: f32) -> Option<f32> {
    naming
        .parse(text)
        .map(f32::from)
        .filter(|value| *value <= max)
}

/// A linear gain from 0 to 1, in dB.
pub fn format_gain_db(linear: f32) -> String {
    let db = linear_gain_to_db(linear);
    if db.is_infinite() {
        "-inf dB".to_string()
    } else {
        format!("{db:.1} dB")
    }
}

/// Linear gain from `-6 dB`, `-6` or `-inf`.
pub fn parse_gain_db(input: &str) -> Option<f32> {
    let trimmed = input.trim().to_lowercase();
    if trimmed == "-inf" || trimmed == "-∞" {
        Some(0.0)
    } else if let Ok(db) = trimmed.replace("db", "").trim().parse::<f32>() {
        Some(db_to_linear_gain(db))
    } else {
        None
    }
}

fn linear_gain_to_db(linear: f32) -> f32 {
    if linear <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * linear.log10()
    }
}

fn db_to_linear_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use crate::{
        note_name::NoteNaming,
        widgets::units::{
            format_gain_db, format_note_value, format_seconds_display, parse_gain_db,
            parse_hz_text, parse_note_value, parse_seconds_text,
        },
    };

    #[test]
    fn note_readouts_under_the_knobs() {
        assert_eq!(format_note_value(NoteNaming::Panel, 24.0, 120.0), "C2");
        assert_eq!(parse_note_value(NoteNaming::Panel, "C2", 120.0), Some(24.0));
        assert_eq!(
            parse_note_value(NoteNaming::Panel, "C10", 120.0),
            Some(120.0)
        );
        assert_eq!(parse_note_value(NoteNaming::Panel, "C#10", 120.0), None);
    }

    #[test]
    fn format_seconds_display_switches_units_at_one_second() {
        assert_eq!(format_seconds_display(0.0), "0\u{a0}ms");
        assert_eq!(format_seconds_display(0.003), "3\u{a0}ms");
        assert_eq!(format_seconds_display(0.5), "500\u{a0}ms");
        assert_eq!(format_seconds_display(0.999), "999\u{a0}ms");
        assert_eq!(format_seconds_display(1.0), "1.00\u{a0}s");
        assert_eq!(format_seconds_display(24.66), "24.66\u{a0}s");
    }

    #[test]
    fn parse_seconds_text_takes_the_shown_unit_without_a_suffix() {
        assert_eq!(parse_seconds_text("250 ms", 2.0), Some(0.25));
        assert_eq!(parse_seconds_text("2\u{a0}s", 0.1), Some(2.0));
        assert_eq!(parse_seconds_text("250", 0.1), Some(0.25));
        assert_eq!(parse_seconds_text("2.5", 1.5), Some(2.5));
        assert_eq!(parse_seconds_text("slow", 0.1), None);
    }

    #[test]
    fn parse_hz_text_takes_the_shown_unit_without_a_suffix() {
        assert_eq!(parse_hz_text("3", 2500.0), Some(3000.0));
        assert_eq!(parse_hz_text("300", 250.0), Some(300.0));
        assert_eq!(parse_hz_text("300 Hz", 2500.0), Some(300.0));
        assert_eq!(parse_hz_text("3 kHz", 250.0), Some(3000.0));
    }

    #[test]
    fn gain_reads_back_in_db() {
        assert_eq!(format_gain_db(1.0), "0.0 dB");
        assert_eq!(format_gain_db(0.0), "-inf dB");
        assert_eq!(parse_gain_db("-inf"), Some(0.0));
        assert_eq!(parse_gain_db("0 dB"), Some(1.0));
        assert_eq!(parse_gain_db("loud"), None);
    }
}
