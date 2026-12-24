//! Values as the screen writes them. No float formatting: it is large.

use core::fmt::Write;

use synth_core::math::F32;
use synth_prophet::rev2::{ParamId, ParamKind, ParamUnit};

use crate::ui::draw::math::round;

/// 20 / ln(10).
const DECIBELS_PER_NEPER: f32 = 8.685_89;

/// The longest value written under a knob.
pub(crate) type Text = heapless::String<12>;

/// Writes a continuous parameter in its unit. A text too long for the buffer is
/// cut short; none of these is.
pub(crate) fn parameter(text: &mut Text, id: ParamId, value: f32) {
    let spec = id.spec();
    let ParamKind::Continuous(unit) = spec.kind else {
        return;
    };
    match unit {
        ParamUnit::Amount => percent(text, value),
        ParamUnit::Bipolar => signed(text, round(value * 100.0), " %"),
        ParamUnit::Cents if spec.min < 0.0 => signed(text, round(value), " ct"),
        ParamUnit::Cents => {
            let _ = write!(text, "{} ct", round(value));
        }
        ParamUnit::Semitones => {
            let _ = write!(text, "{} st", round(value));
        }
        ParamUnit::NoteIndex | ParamUnit::Bpm | ParamUnit::Samples => number(text, round(value)),
        ParamUnit::Hz if matches!(id, ParamId::Lfo(..)) => decimal(text, value, 2, " Hz"),
        ParamUnit::Hz => frequency(text, value),
        ParamUnit::Seconds if value < 1.0 => milliseconds(text, value),
        ParamUnit::Seconds => decimal(text, value, 1, " s"),
        ParamUnit::Multiplier => decimal(text, value, 2, "x"),
    }
}

/// A gain of 0 to 1 in decibels, or "Off" for silence.
pub(crate) fn volume(text: &mut Text, gain: f32) {
    if gain <= 0.0 {
        let _ = text.push_str("Off");
        return;
    }
    let tenths = round(F32(gain).accurate_ln().as_f32() * DECIBELS_PER_NEPER * 10.0).min(0);
    let sign = if tenths < 0 { "-" } else { "" };
    let tenths = tenths.unsigned_abs();
    let _ = write!(text, "{sign}{}.{} dB", tenths / 10, tenths % 10);
}

pub(crate) fn number(text: &mut Text, value: i32) {
    let _ = write!(text, "{value}");
}

pub(crate) fn percent(text: &mut Text, share: f32) {
    let _ = write!(text, "{} %", round(share * 100.0));
}

pub(crate) fn milliseconds(text: &mut Text, seconds: f32) {
    let _ = write!(text, "{} ms", round(seconds * 1000.0));
}

/// In hertz below a kilohertz, else in kilohertz.
pub(crate) fn frequency(text: &mut Text, hertz: f32) {
    if hertz < 999.5 {
        let _ = write!(text, "{} Hz", round(hertz));
    } else {
        decimal(text, hertz / 1000.0, 1, " kHz");
    }
}

/// A number of 0 or more with `places` decimals, 1 or 2.
pub(crate) fn decimal(text: &mut Text, value: f32, places: u32, unit: &str) {
    let one = 10i32.pow(places);
    let scaled = round(value * one as f32);
    let _ = write!(
        text,
        "{}.{:0width$}{unit}",
        scaled / one,
        scaled % one,
        width = places as usize
    );
}

/// With a plus sign above zero.
pub(crate) fn signed(text: &mut Text, value: i32, unit: &str) {
    let sign = if value > 0 { "+" } else { "" };
    let _ = write!(text, "{sign}{value}{unit}");
}

#[cfg(test)]
mod tests {
    use crate::ui::nav::format::{Text, volume};

    #[test]
    fn a_volume_reads_in_decibels() {
        let half = (64.0 / 127.0) * (64.0 / 127.0);
        for (gain, expected) in [(1.0, "0.0 dB"), (half, "-11.9 dB"), (0.0, "Off")] {
            let mut text = Text::new();
            volume(&mut text, gain);
            assert_eq!(text.as_str(), expected);
        }
    }
}
