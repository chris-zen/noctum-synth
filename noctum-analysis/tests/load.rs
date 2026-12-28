//! Loading parts of WAV files.

use std::path::{Path, PathBuf};

use hound::{SampleFormat, WavSpec, WavWriter};
use tempfile::TempDir;

use noctum_analysis::{
    audio::Audio,
    load::{ClipRequest, load_clip, wav::write_wav},
    time::parse_time,
};

const RATE: u32 = 8_000;

#[test]
fn every_sample_format_reads_the_same_region() {
    let dir = TempDir::new().unwrap();
    for (bits, format) in [
        (8, SampleFormat::Int),
        (16, SampleFormat::Int),
        (24, SampleFormat::Int),
        (32, SampleFormat::Int),
        (32, SampleFormat::Float),
    ] {
        for channels in [1u16, 2] {
            let path = ramp(dir.path(), bits, format, channels);
            let clip = load_clip(
                &path,
                &request(Some(parse_time("0:03.5").unwrap()), Some(4.0), 0.0),
            )
            .unwrap();
            assert_eq!(clip.audio.frames(), RATE as usize / 2, "{bits} {format:?}");
            assert_eq!(clip.audio.channels.len(), usize::from(channels));
            assert_eq!(clip.source.channels, channels);
            let step = if bits == 8 { 1.0 / 128.0 } else { 1e-4 };
            let expected = value_at(RATE as usize * 7 / 2);
            assert!((clip.audio.left()[0] - expected).abs() <= step);
            if channels == 2 {
                assert!((clip.audio.right()[0] + expected).abs() <= step);
            }
        }
    }
}

#[test]
fn padding_adds_context_without_moving_the_region() {
    let dir = TempDir::new().unwrap();
    let path = ramp(dir.path(), 16, SampleFormat::Int, 1);
    let clip = load_clip(&path, &request(Some(0.5), Some(1.5), 1.0)).unwrap();
    assert_eq!(clip.lead_s, 0.5);
    assert_eq!(clip.audio.frames(), RATE as usize * 5 / 2);
    assert_eq!(clip.region.duration_s(), 1.0);
}

#[test]
fn bounds_default_and_clamp() {
    let dir = TempDir::new().unwrap();
    let path = ramp(dir.path(), 16, SampleFormat::Int, 1);
    let whole = load_clip(&path, &request(None, None, 0.0)).unwrap();
    assert_eq!(whole.region.duration_s(), 10.0);
    let from_start = load_clip(&path, &request(Some(1.0), None, 0.0)).unwrap();
    assert_eq!(from_start.region.end_s, 9.0);
    let past_end = load_clip(&path, &request(Some(9.0), Some(20.0), 0.0)).unwrap();
    assert_eq!(past_end.region.end_s, 10.0);
    assert_eq!(past_end.warnings.len(), 1, "{:?}", past_end.warnings);
    assert!(load_clip(&path, &request(Some(10.0), None, 0.0)).is_err());
    assert!(load_clip(&path, &request(Some(2.0), Some(1.0), 0.0)).is_err());
}

#[test]
fn the_clip_is_resampled_to_the_requested_rate() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("float.wav");
    write_wav(&path, &Audio::mono_from(44_100, vec![0.25; 44_100])).unwrap();
    let clip = load_clip(
        &path,
        &ClipRequest {
            sample_rate: 48_000,
            ..request(None, None, 0.0)
        },
    )
    .unwrap();
    assert_eq!(clip.audio.frames(), 48_000);
    assert!((clip.audio.left()[24_000] - 0.25).abs() < 1e-3);
}

#[test]
fn only_wav_files_are_read() {
    let dir = TempDir::new().unwrap();
    let text = dir.path().join("notes.wav");
    std::fs::write(&text, "not audio at all").unwrap();
    for path in [
        text,
        dir.path().to_path_buf(),
        dir.path().join("missing.wav"),
    ] {
        assert!(
            load_clip(&path, &request(None, None, 0.0)).is_err(),
            "{path:?}"
        );
    }
}

fn request(start_s: Option<f64>, end_s: Option<f64>, padding_s: f64) -> ClipRequest {
    ClipRequest {
        start_s,
        end_s,
        padding_s,
        sample_rate: RATE,
    }
}

/// Ten seconds in which every position has its own value; the right channel is
/// the left inverted.
fn ramp(dir: &Path, bits: u16, format: SampleFormat, channels: u16) -> PathBuf {
    let path = dir.join(format!("{bits}-{format:?}-{channels}.wav"));
    let spec = WavSpec {
        channels,
        sample_rate: RATE,
        bits_per_sample: bits,
        sample_format: format,
    };
    let mut writer = WavWriter::create(&path, spec).unwrap();
    for frame in 0..RATE as usize * 10 {
        for channel in 0..channels {
            let value = if channel == 0 {
                value_at(frame)
            } else {
                -value_at(frame)
            };
            if format == SampleFormat::Float {
                writer.write_sample(value).unwrap();
            } else {
                let full = (1u64 << (bits - 1)) as f32;
                writer
                    .write_sample((value * full).round().min(full - 1.0) as i32)
                    .unwrap();
            }
        }
    }
    writer.finalize().unwrap();
    path
}

fn value_at(frame: usize) -> f32 {
    frame as f32 / (RATE as f32 * 20.0)
}
