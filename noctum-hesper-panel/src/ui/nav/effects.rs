//! What the two effect knobs are called and what they read for each effect.
//!
//! The mapping is that of `noctum-hesper/src/instrument/effects.rs`, where the DSP
//! applies it; keep the two together.

use core::f32::consts::{LN_10, TAU};
use core::fmt::Write;

use noctum_core::math::F32;
use noctum_hesper::instrument::EffectType;

use crate::ui::{
    draw::math::round,
    nav::format::{Text, decimal, frequency, percent},
};

/// Beat lengths a synced delay steps through, one per tenth of the knob.
const BEATS: [&str; 11] = [
    "1/1", "1/2 Dot", "1/2", "1/4 Dot", "1/4", "1/2 Trip", "1/8 Dot", "1/8", "1/8 Trip",
    "1/16 Dot", "1/16",
];
/// The rate at which the tone curves were tuned as per-sample coefficients.
const CURVES_TUNED_AT_HZ: f32 = 48_000.0;

/// The name of the effect's first or second knob.
pub(crate) fn knob_name(effect: EffectType, knob: usize) -> &'static str {
    let (first, second) = match effect {
        EffectType::DelayMono | EffectType::DdlStereo | EffectType::Bbd => ("Delay", "Feedback"),
        EffectType::Chorus
        | EffectType::PhaserHigh
        | EffectType::PhaserLow
        | EffectType::PhaserMst
        | EffectType::Flanger1
        | EffectType::Flanger2 => ("Rate", "Depth"),
        EffectType::Reverb => ("Time", "Color"),
        EffectType::RingMod => ("Tuning", "Tracking"),
        EffectType::Distortion => ("Gain", "Tone"),
        EffectType::HighPassFilter => ("Cutoff", "Gain"),
    };
    if knob == 1 { first } else { second }
}

/// Writes the first knob at `value`. `synced` counts only for the delays, and
/// `tracking` only for the ring modulator.
pub(crate) fn first_knob(
    text: &mut Text,
    effect: EffectType,
    value: f32,
    synced: bool,
    tracking: bool,
) {
    match effect {
        EffectType::DelayMono | EffectType::DdlStereo | EffectType::Bbd if synced => {
            let beat = round(value * 10.0).clamp(0, 10) as usize;
            let _ = text.push_str(BEATS[beat]);
        }
        EffectType::DelayMono | EffectType::DdlStereo | EffectType::Bbd => {
            let _ = write!(text, "{} ms", round(1.0 + value * 999.0));
        }
        EffectType::Chorus => decimal(text, 0.05 + value * 7.5, 2, " Hz"),
        EffectType::PhaserHigh | EffectType::PhaserLow | EffectType::PhaserMst => {
            decimal(text, 0.03 + value * 5.5, 2, " Hz");
        }
        EffectType::Flanger1 | EffectType::Flanger2 => decimal(text, 0.03 + value * 4.0, 2, " Hz"),
        EffectType::Reverb => {
            let seconds = 0.7 * F32(value * F32(6.0).accurate_ln().as_f32()).exp().as_f32();
            decimal(text, seconds, 1, " s");
        }
        EffectType::RingMod if tracking => {
            let _ = text.push('x');
            decimal(text, 0.25 + value * 4.0, 2, "");
        }
        EffectType::RingMod => {
            let _ = write!(text, "{} Hz", round(20.0 + value * 1980.0));
        }
        EffectType::Distortion => {
            let _ = write!(text, "{} dB", round(decibels(1.0 + value * 40.0)));
        }
        EffectType::HighPassFilter => {
            frequency(
                text,
                20.0 * F32(value * F32(600.0).accurate_ln().as_f32())
                    .exp()
                    .as_f32(),
            );
        }
    }
}

/// Writes the second knob at `value`. The ring modulator's is a switch, not
/// written here.
pub(crate) fn second_knob(text: &mut Text, effect: EffectType, value: f32) {
    match effect {
        EffectType::DelayMono | EffectType::DdlStereo => percent(text, value * 0.85),
        EffectType::Bbd => percent(text, value * 0.78),
        EffectType::Chorus => decimal(text, 1.0 + value * 12.0, 1, " ms"),
        EffectType::Flanger1 | EffectType::Flanger2 => decimal(text, 0.2 + value * 2.7, 1, " ms"),
        EffectType::PhaserHigh | EffectType::PhaserLow | EffectType::PhaserMst => {
            percent(text, value);
        }
        EffectType::Reverb => corner(text, 0.08 + value * 0.34),
        EffectType::Distortion => corner(text, 0.03 + value * 0.55),
        EffectType::HighPassFilter => {
            let _ = text.push('+');
            decimal(text, decibels(1.0 + value * 0.75), 1, " dB");
        }
        EffectType::RingMod => {}
    }
}

/// The corner frequency of a one-pole filter with this coefficient.
fn corner(text: &mut Text, coefficient: f32) {
    let hertz = -F32(1.0 - coefficient).accurate_ln().as_f32() * CURVES_TUNED_AT_HZ / TAU;
    frequency(text, hertz);
}

fn decibels(gain: f32) -> f32 {
    20.0 * F32(gain).accurate_ln().as_f32() / LN_10
}
