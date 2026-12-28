//! What the analysis found, as compact JSON for an agent to read.

use serde_json::{Map, Value, json};

use noctum_analysis::{
    compare::Comparison,
    features::{
        Features, NoteFeatures,
        envelope::CURVE_STEP_S,
        harmonics::SLICE_CENTRES,
        timbre::{BRIGHTNESS_STEP_S, NOISE_FLOOR_DB, band_hz},
    },
    stats::Modulation,
    transcribe::NoteEvent,
};

use crate::mcp::notes::note_name;

/// Points a curve over a note is thinned to.
const CURVE_POINTS: usize = 16;
/// Harmonics listed per moment.
const LISTED_HARMONICS: usize = 16;
/// Bands quieter than this are not listed.
const LISTED_BAND_DB: f32 = -42.0;

/// Parts of the features a report can include.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Envelope,
    Pitch,
    Harmonics,
    Spectrum,
}

impl Section {
    pub const ALL: [Self; 4] = [Self::Envelope, Self::Pitch, Self::Harmonics, Self::Spectrum];

    pub fn key(self) -> &'static str {
        match self {
            Self::Envelope => "envelope",
            Self::Pitch => "pitch",
            Self::Harmonics => "harmonics",
            Self::Spectrum => "spectrum",
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|section| section.key().eq_ignore_ascii_case(text.trim()))
            .ok_or_else(|| {
                format!(
                    "Unknown section {text:?}; options are {}",
                    Self::ALL.map(Self::key).join(", ")
                )
            })
    }
}

/// Three significant digits: as much as these measurements can claim.
pub fn short(value: f32) -> Value {
    let value = f64::from(value);
    if value == 0.0 || !value.is_finite() {
        return json!(0);
    }
    let scale = 10f64.powi(2 - value.abs().log10().floor() as i32);
    let rounded = (value * scale).round() / scale;
    if rounded.fract() == 0.0 {
        json!(rounded as i64)
    } else {
        json!(rounded)
    }
}

/// The note list, with `index` as `describe_audio` takes it.
pub fn notes_json(notes: &[NoteEvent]) -> Value {
    notes
        .iter()
        .enumerate()
        .map(|(index, note)| {
            let nearest = note.midi.round().clamp(0.0, 127.0) as u8;
            json!({
                "index": index,
                "note": note_name(nearest),
                "midi": nearest,
                "cents": short(100.0 * (note.midi - note.midi.round())),
                "start_s": short(note.start_s),
                "length_s": short(note.length_s),
                "level_db": short(note.level_db),
                "confidence": short(note.confidence),
            })
        })
        .collect()
}

/// One note's features.
pub fn note_features_json(note: &NoteFeatures, sections: &[Section]) -> Value {
    let mut report = Map::new();
    report.insert(
        "note".into(),
        json!(note_name(note.note.midi.round().clamp(0.0, 127.0) as u8)),
    );
    report.insert("start_s".into(), short(note.note.start_s));
    report.insert("length_s".into(), short(note.note.length_s));
    for section in sections {
        let value = match section {
            Section::Envelope => envelope_json(note),
            Section::Pitch => json!({
                "cents": short(note.pitch.cents),
                "starts_cents_off": short(note.pitch.start_cents),
                "vibrato": modulation_json(note.pitch.vibrato, "cents"),
                "heard_semitones_from_note": note.pitch.heard_semitones.map(short),
            }),
            Section::Harmonics => json!({
                "about": "dB of harmonics 1, 2, 3... relative to their total, at shares of the held time",
                "at": SLICE_CENTRES,
                "levels_db": note
                    .harmonics
                    .levels
                    .iter()
                    .map(|slice| {
                        slice
                            .iter()
                            .take(LISTED_HARMONICS)
                            .map(|level| level.round() as i32)
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>(),
            }),
            Section::Spectrum => spectrum_json(note),
        };
        report.insert(section.key().into(), value);
    }
    Value::Object(report)
}

/// Level and width of the whole sound.
pub fn overall_json(features: &Features) -> Value {
    json!({
        "level_db": short(features.level_db),
        "stereo": features.stereo.map_or_else(
            || json!("mono: width cannot be judged"),
            |stereo| json!({
                "correlation": short(stereo.correlation),
                "side_to_mid_db": short(stereo.side_to_mid_db),
            }),
        ),
    })
}

/// Score and distances; differences are returned apart so that an instrument can
/// add its advice to each.
pub fn comparison_json(comparison: &Comparison) -> (Map<String, Value>, Vec<Map<String, Value>>) {
    let mut report = Map::new();
    report.insert("score".into(), short(comparison.score));
    let distances: Map<String, Value> = comparison
        .distances
        .iter()
        .map(|(aspect, distance)| {
            let value = distance.map_or_else(|| json!("not comparable"), short);
            (aspect.key().to_owned(), value)
        })
        .collect();
    report.insert("distances".into(), Value::Object(distances));
    report.insert("notes_compared".into(), json!(comparison.notes_compared));
    let differences = comparison
        .differences
        .iter()
        .map(|difference| {
            let mut entry = Map::new();
            entry.insert("candidate_is".into(), json!(difference.word()));
            entry.insert("reference".into(), short(difference.reference));
            entry.insert("candidate".into(), short(difference.candidate));
            entry.insert("unit".into(), json!(difference.quality.unit()));
            entry.insert("size".into(), short(difference.amount.abs()));
            entry
        })
        .collect();
    (report, differences)
}

fn envelope_json(note: &NoteFeatures) -> Value {
    let envelope = &note.envelope;
    let step = envelope.curve.len().div_ceil(CURVE_POINTS).max(1);
    json!({
        "attack_s": short(envelope.attack_s),
        "decay_s": envelope.decay_s.map(short),
        "sustain_db": short(envelope.sustain_db),
        "release_s": envelope.release_s.map(short),
        "times_below_s_are_not_resolved": short(envelope.resolution_s),
        "tremolo": modulation_json(envelope.tremolo, "dB"),
        "curve_db": envelope
            .curve
            .iter()
            .step_by(step)
            .map(|level| level.round() as i32)
            .collect::<Vec<_>>(),
        "curve_step_s": short(step as f32 * CURVE_STEP_S),
    })
}

fn spectrum_json(note: &NoteFeatures) -> Value {
    let timbre = &note.timbre;
    let step = timbre.brightness.len().div_ceil(CURVE_POINTS).max(1);
    json!({
        "centroid_hz": short(timbre.centroid_hz),
        "noise_db": if timbre.noise_db > NOISE_FLOOR_DB {
            short(timbre.noise_db)
        } else {
            json!("none measurable")
        },
        "bands_hz_db": timbre
            .bands
            .iter()
            .enumerate()
            .filter(|(_, level)| **level > LISTED_BAND_DB)
            .map(|(band, level)| json!([short(band_hz(band)), level.round() as i32]))
            .collect::<Vec<_>>(),
        "centroid_over_time_hz": timbre
            .brightness
            .iter()
            .step_by(step)
            .map(|semitones| semitones.map(|s| (440.0 * (s / 12.0).exp2()).round() as i32))
            .collect::<Vec<_>>(),
        "centroid_step_s": short(step as f32 * BRIGHTNESS_STEP_S),
        "brightness_wobble": modulation_json(timbre.wobble, "semitones"),
    })
}

fn modulation_json(modulation: Option<Modulation>, unit: &str) -> Value {
    modulation.map_or(Value::Null, |modulation| {
        json!({
            "rate_hz": short(modulation.rate_hz),
            "depth": short(modulation.depth),
            "unit": unit,
        })
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::mcp::report::{Section, short};

    #[test]
    fn numbers_keep_three_digits() {
        assert_eq!(short(1234.5), json!(1230));
        assert_eq!(short(-0.012349), json!(-0.0123));
        assert_eq!(short(f32::NAN), json!(0));
    }

    #[test]
    fn sections_parse_by_name() {
        assert_eq!(Section::parse("Envelope"), Ok(Section::Envelope));
        assert!(Section::parse("loudness").is_err());
    }
}
