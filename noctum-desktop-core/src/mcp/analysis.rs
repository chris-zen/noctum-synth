//! Measurements of rendered audio that an AI client can reason about.
//!
//! The client cannot listen, so a render is summarised as numbers that map to
//! what a sound designer hears: loudness and headroom, envelope shape,
//! brightness and spectral balance, pitch, rhythm, stereo width, and movement.
//! [`noctum_analysis`] measures; this module names and rounds for the client.

use serde_json::{Value, json};

use noctum_analysis::preview::{
    EnvelopeSummary, Levels, MAX_ONSETS, Onset, Pitch, Preview, Rhythm, SpectrumSummary,
    StereoSummary, Tremolo, measure,
};

use crate::mcp::{notes::note_name, round_sig};

pub use noctum_analysis::image::spectrogram_png;

/// Rendered stereo audio and engine observations.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
    pub limiter_engaged: bool,
    pub max_voices: usize,
    /// Times (s) of each note-off, for release analysis.
    pub releases: Vec<f32>,
}

impl Rendered {
    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(left, right)| 0.5 * (left + right))
            .collect()
    }
}

/// Every measurement of `rendered` as JSON.
pub fn analyse(rendered: &Rendered) -> Value {
    let preview = measure(
        &rendered.left,
        &rendered.right,
        rendered.sample_rate,
        &rendered.releases,
    );
    let Preview {
        duration_s,
        levels,
        envelope,
        spectrum,
        pitch,
        onsets,
        rhythm,
        stereo,
        tremolo,
    } = preview;
    json!({
        "duration_s": round_sig(duration_s),
        "sample_rate": rendered.sample_rate,
        "levels": levels_json(&levels),
        "envelope": envelope.map(|envelope| envelope_json(&envelope)),
        "spectrum": spectrum.map(|spectrum| spectrum_json(&spectrum)),
        "pitch": pitch.map(pitch_json),
        "onsets": onsets_json(&onsets, rhythm),
        "stereo": stereo_json(&stereo),
        "amplitude_modulation": tremolo_json(tremolo),
        "max_voices": rendered.max_voices,
        "output_limiter_engaged": rendered.limiter_engaged,
    })
}

fn levels_json(levels: &Levels) -> Value {
    json!({
        "peak_dbfs": round_sig(levels.peak_db),
        "rms_dbfs": round_sig(levels.rms_db),
        "crest_factor_db": round_sig(levels.peak_db - levels.rms_db),
        "dc_offset": round_sig(levels.dc_offset),
        "clipped_samples": levels.clipped_samples,
        "non_finite_samples": levels.non_finite_samples,
        "silent": levels.is_silent(),
    })
}

fn envelope_json(envelope: &EnvelopeSummary) -> Value {
    let points: Vec<Value> = envelope
        .points
        .iter()
        .map(|(time, level)| json!([round_sig(*time), round_sig(*level)]))
        .collect();
    json!({
        "peak_db": round_sig(envelope.peak_db),
        "time_to_peak_s": round_sig(envelope.time_to_peak_s),
        "attack_10_90_s": envelope.attack_10_90_s.map(round_sig),
        "decay_to_minus_12db_s": envelope.decay_to_minus_12db_s.map(round_sig),
        "sustain_level_db_rel_peak": envelope.sustain_level_db_rel_peak.map(round_sig),
        "release_to_minus_40db_s": envelope.release_to_minus_40db_s.map(round_sig),
        "end_level_db": round_sig(envelope.end_level_db),
        "points_s_db": points,
        "note": "points are [time_s, max RMS dBFS] over equal slices of the render",
    })
}

fn spectrum_json(spectrum: &SpectrumSummary) -> Value {
    let bands: serde_json::Map<String, Value> = spectrum
        .band_energy_percent
        .iter()
        .map(|(name, percent)| ((*name).to_owned(), json!(round_sig(*percent))))
        .collect();
    let partials: Vec<Value> = spectrum
        .partials
        .iter()
        .map(|partial| json!({ "hz": round_sig(partial.hz), "db_rel": round_sig(partial.db_rel) }))
        .collect();
    json!({
        "centroid_hz": round_sig(spectrum.centroid_hz),
        "rolloff_85_hz": round_sig(spectrum.rolloff_85_hz),
        "flatness": round_sig(spectrum.flatness),
        "band_energy_percent": bands,
        "strongest_partials": partials,
        "note": "flatness near 0 is tonal, near 1 noise-like; centroid tracks brightness",
    })
}

fn pitch_json(Pitch { hz, confidence }: Pitch) -> Value {
    let midi = 69.0 + 12.0 * (hz / 440.0).log2();
    let nearest = midi.round().clamp(0.0, 127.0);
    json!({
        "hz": round_sig(hz),
        "note": note_name(nearest as u8),
        "midi": nearest as u8,
        "cents_off": round_sig((midi - nearest) * 100.0),
        "confidence": round_sig(confidence),
    })
}

fn onsets_json(onsets: &[Onset], rhythm: Option<Rhythm>) -> Value {
    let events: Vec<Value> = onsets
        .iter()
        .map(|onset| {
            let mut event = json!({ "time_s": round_sig(onset.time_s) });
            if let Some(pitch) = onset.pitch {
                event["pitch"] = pitch_json(pitch);
            }
            event
        })
        .collect();
    let rhythm = rhythm.map(|rhythm| {
        json!({
            "mean_interval_s": round_sig(rhythm.mean_interval_s),
            "interval_spread_s": round_sig(rhythm.interval_spread_s),
            "notes_per_minute": round_sig(rhythm.notes_per_minute),
        })
    });
    json!({
        "count": events.len(),
        "truncated": events.len() == MAX_ONSETS,
        "events": events,
        "rhythm": rhythm,
    })
}

fn stereo_json(stereo: &StereoSummary) -> Value {
    json!({
        "correlation": round_sig(stereo.correlation),
        "side_to_mid_db": round_sig(stereo.side_to_mid_db),
        "balance_db_left_minus_right": round_sig(stereo.balance_db_left_minus_right),
        "note": "correlation 1 is mono, near 0 very wide; side_to_mid below -30 dB is effectively mono",
    })
}

fn tremolo_json(tremolo: Tremolo) -> Value {
    match tremolo {
        Tremolo::Unmeasurable => Value::Null,
        Tremolo::Absent => json!({ "detected": false }),
        Tremolo::Detected {
            rate_hz,
            depth_db_peak_to_peak,
        } => json!({
            "detected": true,
            "rate_hz": round_sig(rate_hz),
            "depth_db_peak_to_peak": round_sig(depth_db_peak_to_peak),
        }),
    }
}

/// Standard base64 for MCP image content.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(char::from(
                    ALPHABET[((value >> (18 - 6 * index)) & 63) as usize],
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use crate::mcp::analysis::{Rendered, analyse, base64, spectrogram_png};

    const RATE: u32 = 48_000;

    #[test]
    fn sine_reports_level_pitch_and_brightness() {
        let sine: Vec<f32> = (0..RATE)
            .map(|index| 0.5 * (TAU * 220.0 * index as f32 / RATE as f32).sin())
            .collect();
        let report = analyse(&stereo(sine, vec![1.0]));
        let rms = report["levels"]["rms_dbfs"].as_f64().unwrap();
        assert!((rms - (-9.03)).abs() < 0.1, "rms {rms}");
        assert_eq!(report["pitch"]["note"], "A2");
        let hz = report["pitch"]["hz"].as_f64().unwrap();
        assert!((hz - 220.0).abs() < 1.0, "pitch {hz}");
        let centroid = report["spectrum"]["centroid_hz"].as_f64().unwrap();
        assert!((centroid - 220.0).abs() < 30.0, "centroid {centroid}");
        let partial = report["spectrum"]["strongest_partials"][0]["hz"]
            .as_f64()
            .unwrap();
        assert!((partial - 220.0).abs() < 2.0, "partial {partial}");
        assert_eq!(report["stereo"]["correlation"], 1.0);
        assert_eq!(report["levels"]["silent"], false);
    }

    #[test]
    fn linear_attack_is_measured() {
        let samples: Vec<f32> = (0..RATE)
            .map(|index| {
                let time = index as f32 / RATE as f32;
                (time / 0.2).min(1.0) * 0.5 * (TAU * 440.0 * time).sin()
            })
            .collect();
        let report = analyse(&stereo(samples, vec![1.0]));
        let attack = report["envelope"]["attack_10_90_s"].as_f64().unwrap();
        assert!((attack - 0.16).abs() < 0.02, "attack {attack}");
    }

    #[test]
    fn note_train_gives_onsets_rhythm_and_pitches() {
        let mut samples = vec![0.0f32; RATE as usize * 2];
        let notes = [220.0, 330.0, 440.0, 330.0];
        for (step, hz) in notes.iter().enumerate() {
            let start = step * RATE as usize / 2;
            for index in 0..(RATE as usize / 4) {
                let time = index as f32 / RATE as f32;
                samples[start + index] = 0.4 * (TAU * hz * time).sin();
            }
        }
        let report = analyse(&stereo(samples, vec![0.25, 0.75, 1.25, 1.75]));
        assert_eq!(report["onsets"]["count"], 4);
        let interval = report["onsets"]["rhythm"]["mean_interval_s"]
            .as_f64()
            .unwrap();
        assert!((interval - 0.5).abs() < 0.02, "interval {interval}");
        assert_eq!(report["onsets"]["events"][2]["pitch"]["note"], "A3");
    }

    #[test]
    fn tremolo_rate_is_found() {
        let samples: Vec<f32> = (0..RATE * 2)
            .map(|index| {
                let time = index as f32 / RATE as f32;
                let level = 0.5 * (1.0 + 0.5 * (TAU * 5.0 * time).sin());
                level * (TAU * 300.0 * time).sin()
            })
            .collect();
        let report = analyse(&stereo(samples, vec![2.0]));
        assert_eq!(report["amplitude_modulation"]["detected"], true);
        let rate = report["amplitude_modulation"]["rate_hz"].as_f64().unwrap();
        assert!((rate - 5.0).abs() < 0.2, "rate {rate}");
    }

    #[test]
    fn silence_is_flagged_and_spectrogram_is_a_png() {
        let report = analyse(&stereo(vec![0.0; RATE as usize], vec![0.5]));
        assert_eq!(report["levels"]["silent"], true);
        let noise: Vec<f32> = (0..RATE).map(|_| fastrand::f32() - 0.5).collect();
        let png = spectrogram_png(&noise, RATE as f32).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    fn stereo(samples: Vec<f32>, releases: Vec<f32>) -> Rendered {
        Rendered {
            right: samples.clone(),
            left: samples,
            sample_rate: RATE,
            limiter_engaged: false,
            max_voices: 1,
            releases,
        }
    }
}
