//! Reading part of a recording.
//!
//! Each format is an [`AudioDecoder`]; [`load_clip`] only needs that, so a new
//! format is one file and one line in [`open`].

pub mod wav;

use std::{fs::File, io::Read, path::Path};

use crate::{
    audio::Audio,
    error::Error,
    resample::resample,
    time::{Region, format_time},
};

/// Longest part that can be asked for.
pub const MAX_REGION_S: f64 = 30.0;
/// Length read when only a start is given.
pub const DEFAULT_REGION_S: f64 = 8.0;
/// Largest file opened.
const MAX_FILE_BYTES: u64 = 1 << 30;
const MIN_SAMPLE_RATE: u32 = 8_000;
const MAX_SAMPLE_RATE: u32 = 192_000;

/// What a file says about itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    pub format: &'static str,
    /// The format discards detail, so the top of the spectrum is not to be trusted.
    pub lossy: bool,
}

impl SourceInfo {
    pub fn duration_s(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate)
    }
}

/// A seekable source of interleaved samples in -1..1.
pub trait AudioDecoder {
    fn info(&self) -> SourceInfo;
    /// Positions the next read at `frame`.
    fn seek(&mut self, frame: u64) -> Result<(), Error>;
    /// Appends up to `frames` frames to `interleaved`; returns how many.
    fn read(&mut self, frames: usize, interleaved: &mut Vec<f32>) -> Result<usize, Error>;
}

/// Which part of a file to read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipRequest {
    pub start_s: Option<f64>,
    pub end_s: Option<f64>,
    /// Extra audio read on each side, as context for analysis.
    pub padding_s: f64,
    /// Rate of the returned audio.
    pub sample_rate: u32,
}

/// Part of a recording.
#[derive(Debug, Clone)]
pub struct Clip {
    /// The region with its padding, at the requested rate.
    pub audio: Audio,
    /// What was asked for, in file time.
    pub region: Region,
    /// Seconds of `audio` before the region starts.
    pub lead_s: f64,
    pub source: SourceInfo,
    pub warnings: Vec<String>,
}

/// Reads the part of `path` that `request` names.
pub fn load_clip(path: &Path, request: &ClipRequest) -> Result<Clip, Error> {
    let mut decoder = open(path)?;
    let source = decoder.info();
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&source.sample_rate) {
        return Err(Error::Unsupported(format!(
            "Sample rate {} Hz is outside {MIN_SAMPLE_RATE} to {MAX_SAMPLE_RATE} Hz",
            source.sample_rate
        )));
    }
    let mut warnings = Vec::new();
    let region = resolve_region(request, source.duration_s(), &mut warnings)?;
    let rate = f64::from(source.sample_rate);
    let first_s = (region.start_s - request.padding_s).max(0.0);
    let last_s = (region.end_s + request.padding_s).min(source.duration_s());
    let first = (first_s * rate).round() as u64;
    let wanted = ((last_s * rate).round() as u64).min(source.frames) - first;

    let channels = usize::from(source.channels);
    let mut interleaved = Vec::with_capacity(wanted as usize * channels);
    decoder.seek(first)?;
    let read = decoder.read(wanted as usize, &mut interleaved)?;
    if (read as u64) < wanted {
        warnings.push("The file ends earlier than its header says".to_owned());
    }
    if read == 0 {
        return Err(Error::Invalid(
            "No audio in that part of the file".to_owned(),
        ));
    }
    if channels > 2 {
        warnings.push(format!("Using the first two of {channels} channels"));
    }
    let mut broken = 0;
    let split: Vec<Vec<f32>> = (0..channels.min(2))
        .map(|channel| {
            interleaved
                .iter()
                .skip(channel)
                .step_by(channels)
                .map(|sample| {
                    if sample.is_finite() {
                        *sample
                    } else {
                        broken += 1;
                        0.0
                    }
                })
                .collect()
        })
        .collect();
    if broken > 0 {
        warnings.push(format!("{broken} invalid samples were silenced"));
    }
    let audio = Audio {
        sample_rate: source.sample_rate,
        channels: split,
    };
    if audio.peak() >= 0.999 {
        warnings.push("The recording reaches full scale and may be clipped".to_owned());
    }
    Ok(Clip {
        audio: resample(&audio, request.sample_rate),
        region,
        lead_s: region.start_s - first as f64 / rate,
        source,
        warnings,
    })
}

/// Opens `path` with the decoder its first bytes call for.
pub fn open(path: &Path) -> Result<Box<dyn AudioDecoder>, Error> {
    // Checked before opening: opening a pipe would block.
    let metadata = std::fs::metadata(path)
        .map_err(|error| Error::Io(format!("Cannot read {}: {error}", path.display())))?;
    if !metadata.is_file() {
        return Err(Error::Invalid(format!("{} is not a file", path.display())));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(Error::Unsupported(
            "Files over 1 GiB are not read".to_owned(),
        ));
    }
    let mut magic = [0u8; 12];
    File::open(path)?.read_exact(&mut magic).ok();
    if &magic[..4] == b"RIFF" && &magic[8..] == b"WAVE" {
        return Ok(Box::new(wav::WavDecoder::open(path)?));
    }
    Err(Error::Unsupported(format!(
        "{} is not a WAV file; only WAV can be read so far",
        path.display()
    )))
}

fn resolve_region(
    request: &ClipRequest,
    duration_s: f64,
    warnings: &mut Vec<String>,
) -> Result<Region, Error> {
    let start_s = request.start_s.unwrap_or(0.0);
    if start_s < 0.0 || start_s >= duration_s {
        return Err(Error::Invalid(format!(
            "The start {} is outside the file, which is {} long",
            format_time(start_s),
            format_time(duration_s)
        )));
    }
    let wanted_end = request.end_s.unwrap_or_else(|| {
        // With neither bound the file itself is the clip.
        if request.start_s.is_some() {
            start_s + DEFAULT_REGION_S
        } else {
            duration_s
        }
    });
    if wanted_end <= start_s {
        return Err(Error::Invalid("The end must be after the start".to_owned()));
    }
    let mut end_s = wanted_end.min(duration_s);
    if request.end_s.is_some_and(|end| end > duration_s) {
        warnings.push(format!("The file ends at {}", format_time(duration_s)));
    }
    if end_s - start_s > MAX_REGION_S {
        end_s = start_s + MAX_REGION_S;
        warnings.push(format!(
            "Only {MAX_REGION_S} s are read, up to {}",
            format_time(end_s)
        ));
    }
    Ok(Region { start_s, end_s })
}
