//! Pins what `render_preview` reports, so moving the measurements cannot change
//! them unnoticed. Run with `UPDATE_GOLDEN=1` after an intended change.

use std::{f32::consts::TAU, io::Cursor, path::PathBuf};

use serde_json::{Value, json};

use noctum_desktop_core::mcp::analysis::{Rendered, analyse, spectrogram_png};

const RATE: u32 = 48_000;
/// Tiles the spectrogram is averaged over, across and down.
const TILES: (usize, usize) = (24, 12);
/// Numbers may differ by this much, absolutely or relatively, between CPUs.
const TOLERANCE: f64 = 0.02;
/// Tile means (0..255) may differ by this much.
const TILE_TOLERANCE: f64 = 2.0;

#[test]
fn render_measurements_are_unchanged() {
    let rendered = fixture();
    let png = spectrogram_png(&rendered.mono(), RATE as f32).unwrap();
    let actual = json!({
        "report": analyse(&rendered),
        "spectrogram_tiles": tiles(&png),
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/analysis.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&actual).unwrap()).unwrap();
    }
    let expected: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_close("report", &expected["report"], &actual["report"]);
    let expected_tiles = expected["spectrogram_tiles"].as_array().unwrap();
    let actual_tiles = actual["spectrogram_tiles"].as_array().unwrap();
    assert_eq!(expected_tiles.len(), actual_tiles.len());
    for (index, (expected, actual)) in expected_tiles.iter().zip(actual_tiles).enumerate() {
        let difference = (expected.as_f64().unwrap() - actual.as_f64().unwrap()).abs();
        assert!(difference <= TILE_TOLERANCE, "tile {index}: {difference}");
    }
}

/// Four decaying harmonic notes with tremolo and a little noise, wider on the
/// right, so that every section of the report has something to measure.
fn fixture() -> Rendered {
    let frames = RATE as usize * 3;
    let mut noise = 0x2545_f491u32;
    let mut left = vec![0.0f32; frames];
    let mut right = vec![0.0f32; frames];
    let notes = [110.0f32, 164.81, 220.0, 164.81];
    for (step, hz) in notes.iter().enumerate() {
        let start = step * RATE as usize / 2;
        for index in 0..RATE as usize * 2 / 5 {
            let time = index as f32 / RATE as f32;
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let hiss = (noise as f32 / u32::MAX as f32 - 0.5) * 0.01;
            let level = (time / 0.02).min(1.0)
                * (-time * 3.0).exp()
                * (1.0 + 0.2 * (TAU * 6.0 * time).sin());
            let tone = |phase: f32| -> f32 {
                (1..=6)
                    .map(|k| (TAU * hz * k as f32 * time + phase * k as f32).sin() / k as f32)
                    .sum()
            };
            left[start + index] = 0.25 * level * tone(0.0) + hiss;
            right[start + index] = 0.25 * level * tone(0.4) + hiss;
        }
    }
    Rendered {
        left,
        right,
        sample_rate: RATE,
        limiter_engaged: false,
        max_voices: 1,
        releases: vec![0.4, 0.9, 1.4, 1.9],
    }
}

fn tiles(png: &[u8]) -> Vec<f64> {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    let (width, height) = (info.width as usize, info.height as usize);
    let mut sums = vec![0.0; TILES.0 * TILES.1];
    let mut counts = vec![0.0; TILES.0 * TILES.1];
    for y in 0..height {
        for x in 0..width {
            let tile = y * TILES.1 / height * TILES.0 + x * TILES.0 / width;
            for channel in 0..3 {
                sums[tile] += f64::from(pixels[(y * width + x) * 3 + channel]);
                counts[tile] += 1.0;
            }
        }
    }
    sums.iter()
        .zip(counts)
        .map(|(sum, count)| (sum / count * 10.0_f64).round() / 10.0)
        .collect()
}

fn assert_close(path: &str, expected: &Value, actual: &Value) {
    match (expected, actual) {
        (Value::Number(expected), Value::Number(actual)) => {
            let (expected, actual) = (expected.as_f64().unwrap(), actual.as_f64().unwrap());
            let allowed = TOLERANCE.max(expected.abs() * TOLERANCE);
            assert!(
                (expected - actual).abs() <= allowed,
                "{path}: expected {expected}, got {actual}"
            );
        }
        (Value::Array(expected), Value::Array(actual)) => {
            assert_eq!(expected.len(), actual.len(), "{path}: length");
            for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
                assert_close(&format!("{path}[{index}]"), expected, actual);
            }
        }
        (Value::Object(expected), Value::Object(actual)) => {
            let keys: Vec<&String> = expected.keys().collect();
            assert_eq!(keys, actual.keys().collect::<Vec<_>>(), "{path}: keys");
            for (key, expected) in expected {
                assert_close(&format!("{path}.{key}"), expected, &actual[key]);
            }
        }
        _ => assert_eq!(expected, actual, "{path}"),
    }
}
