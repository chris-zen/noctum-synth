//! A few level-independent measurements of a sound, to say which way an edit
//! moved it, and level-matched WAV files to listen to the same comparison.

use std::{
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    sync::Arc,
};

use noctum_analysis::{
    audio::{Audio, db, rms},
    features::Features,
};
use serde_json::{Value, json};

use crate::mcp::report::short;

/// Harmonics from this number up (1 = fundamental) count as upper.
const UPPER_FROM_HARMONIC: usize = 5;
/// The loudest sample of a written file.
const WAV_PEAK: f32 = 0.98;
/// Attempts whose audio is kept for listening; older ones keep their numbers.
pub const MAX_KEPT_AUDIO: usize = 8;

/// What a render or a reference measures, over the notes compared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Profile {
    /// Seconds to rise to the note's level, averaged over notes.
    pub attack_s: Option<f32>,
    /// Spectral centroid in Hz, averaged over notes by length.
    pub centroid_hz: f32,
    /// dB of the harmonics above the fourth relative to all of them.
    pub upper_harmonics_db: Option<f32>,
    /// Peak over RMS of the whole sound, in dB.
    pub crest_db: f32,
    pub rms_db: f32,
    pub peak_db: f32,
}

/// What an attempt kept beyond its score.
#[derive(Debug, Clone)]
pub struct Sound {
    pub profile: Profile,
    /// The reference as measured when the attempt was made.
    pub reference: Profile,
    /// The render, for the newest attempts only.
    pub audio: Option<Arc<Audio>>,
}

pub fn profile(features: &Features, audio: &Audio) -> Profile {
    let mono = audio.mono();
    let (rms_db, peak_db) = (db(rms(&mono)), db(audio.peak()));
    let mut attack = (0.0, 0.0);
    let mut centroid = (0.0, 0.0);
    let mut upper = (0.0, 0.0);
    for note in &features.notes {
        let weight = note.note.length_s.max(0.01);
        attack.0 += note.envelope.attack_s;
        attack.1 += 1.0;
        centroid.0 += note.timbre.centroid_hz * weight;
        centroid.1 += weight;
        let slices = &note.harmonics.levels;
        let share: f32 = slices
            .iter()
            .map(|levels| {
                levels
                    .iter()
                    .skip(UPPER_FROM_HARMONIC - 1)
                    .map(|level| 10f32.powf(level / 10.0))
                    .sum::<f32>()
            })
            .sum::<f32>()
            / slices.len().max(1) as f32;
        if !slices.is_empty() {
            upper.0 += share;
            upper.1 += 1.0;
        }
    }
    Profile {
        attack_s: (attack.1 > 0.0).then(|| attack.0 / attack.1),
        centroid_hz: if centroid.1 > 0.0 {
            centroid.0 / centroid.1
        } else {
            0.0
        },
        upper_harmonics_db: (upper.1 > 0.0).then(|| 10.0 * (upper.0 / upper.1).max(1e-9).log10()),
        crest_db: peak_db - rms_db,
        rms_db,
        peak_db,
    }
}

/// How `second` moved from `first`, and whether that is toward the reference.
pub fn changes(first: &Profile, second: &Profile, reference: &Profile) -> Value {
    let rows = [
        (
            "attack",
            "s",
            first.attack_s,
            second.attack_s,
            reference.attack_s,
        ),
        (
            "centroid",
            "Hz",
            Some(first.centroid_hz),
            Some(second.centroid_hz),
            Some(reference.centroid_hz),
        ),
        (
            "upper_harmonics",
            "dB",
            first.upper_harmonics_db,
            second.upper_harmonics_db,
            reference.upper_harmonics_db,
        ),
        (
            "crest",
            "dB",
            Some(first.crest_db),
            Some(second.crest_db),
            Some(reference.crest_db),
        ),
    ];
    rows.into_iter()
        .filter_map(|(name, unit, first, second, reference)| {
            let (first, second) = (first?, second?);
            let mut row = json!({
                "measure": name,
                "unit": unit,
                "from": short(first),
                "to": short(second),
                "change": short(second - first),
            });
            if let Some(reference) = reference {
                row["reference"] = short(reference);
                row["toward_reference"] =
                    json!((second - reference).abs() < (first - reference).abs());
            }
            Some(row)
        })
        .collect()
}

/// Writes the reference and the attempts at one loudness (the reference's RMS),
/// so that a listener compares sound, not level. Returns what was written.
pub fn write_level_matched(
    folder: &Path,
    stem: &str,
    reference: &Audio,
    attempts: &[(&str, &Audio)],
) -> Result<Vec<Value>, String> {
    std::fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let target = rms(&reference.mono());
    let gains: Vec<f32> = attempts
        .iter()
        .map(|(_, audio)| {
            let own = rms(&audio.mono());
            if own > 1e-9 { target / own } else { 1.0 }
        })
        .collect();
    let loudest = attempts
        .iter()
        .zip(&gains)
        .map(|((_, audio), gain)| audio.peak() * gain)
        .fold(reference.peak(), f32::max);
    let norm = if loudest > WAV_PEAK {
        WAV_PEAK / loudest
    } else {
        1.0
    };
    let mut written = Vec::new();
    let mut write = |name: &str, audio: &Audio, gain: f32| -> Result<(), String> {
        let path: PathBuf = folder.join(format!("{stem}_{name}.wav"));
        write_wav(&path, audio, gain * norm)?;
        written.push(json!({
            "file": path.display().to_string(),
            "sound": name,
            "raw_peak_db": short(db(audio.peak())),
            "raw_rms_db": short(db(rms(&audio.mono()))),
            "gain_db": short(db(gain * norm)),
        }));
        Ok(())
    };
    write("reference", reference, 1.0)?;
    for ((name, audio), gain) in attempts.iter().zip(&gains) {
        write(name, audio, *gain)?;
    }
    Ok(written)
}

fn write_wav(path: &Path, audio: &Audio, gain: f32) -> Result<(), String> {
    let fail = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
    let spec = hound::WavSpec {
        channels: audio.channels.len() as u16,
        sample_rate: audio.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let file = File::create(path).map_err(|error| fail(&error))?;
    let mut wav = hound::WavWriter::new(BufWriter::new(file), spec).map_err(|e| fail(&e))?;
    for frame in 0..audio.frames() {
        for channel in &audio.channels {
            wav.write_sample(channel[frame] * gain)
                .map_err(|e| fail(&e))?;
        }
    }
    wav.finalize().map_err(|e| fail(&e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: f32) -> Audio {
        let samples = (0..4_800)
            .map(|index| amplitude * (index as f32 * 0.1).sin())
            .collect();
        Audio::mono_from(48_000, samples)
    }

    #[test]
    fn the_attempt_is_written_as_loud_as_the_reference() {
        let folder = std::env::temp_dir().join(format!("noctum-profile-{}", std::process::id()));
        let reference = tone(0.2);
        let attempt = tone(0.05);
        let written =
            write_level_matched(&folder, "ref1", &reference, &[("try1", &attempt)]).unwrap();
        assert_eq!(written.len(), 2);
        let read = |name: &str| -> Vec<f32> {
            hound::WavReader::open(folder.join(name))
                .unwrap()
                .samples::<f32>()
                .map(Result::unwrap)
                .collect()
        };
        let (matched, original) = (
            rms(&read("ref1_try1.wav")),
            rms(&read("ref1_reference.wav")),
        );
        assert!((matched - original).abs() < 1e-4, "{matched} {original}");
        // Raw levels are reported as they were.
        assert!((written[1]["raw_peak_db"].as_f64().unwrap() - 20.0 * 0.05f64.log10()).abs() < 0.1);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_change_says_whether_it_went_toward_the_reference() {
        let at = |centroid_hz: f32| Profile {
            attack_s: Some(0.01),
            centroid_hz,
            upper_harmonics_db: None,
            crest_db: 3.0,
            rms_db: -20.0,
            peak_db: -17.0,
        };
        let rows = changes(&at(800.0), &at(1_200.0), &at(1_500.0));
        let centroid = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["measure"] == "centroid")
            .unwrap();
        assert_eq!(centroid["toward_reference"], true);
        assert_eq!(centroid["change"], 400);
    }
}
