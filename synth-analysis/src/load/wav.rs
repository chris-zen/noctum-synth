//! WAV decoding and writing.

use std::{fs::File, io::BufReader, path::Path};

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

use crate::{
    audio::Audio,
    error::Error,
    load::{AudioDecoder, SourceInfo},
};

/// Integer PCM of 8 to 32 bits, or 32-bit float.
pub struct WavDecoder {
    reader: WavReader<BufReader<File>>,
}

impl WavDecoder {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let reader = WavReader::open(path).map_err(|error| {
            Error::Unsupported(format!("Cannot decode {}: {error}", path.display()))
        })?;
        if reader.spec().channels == 0 {
            return Err(Error::Unsupported("The file has no channels".to_owned()));
        }
        Ok(Self { reader })
    }
}

impl AudioDecoder for WavDecoder {
    fn info(&self) -> SourceInfo {
        let spec = self.reader.spec();
        SourceInfo {
            sample_rate: spec.sample_rate,
            channels: spec.channels,
            frames: u64::from(self.reader.duration()),
            format: "wav",
            lossy: false,
        }
    }

    fn seek(&mut self, frame: u64) -> Result<(), Error> {
        let frame = u32::try_from(frame)
            .map_err(|_| Error::Invalid("Seek past the end of the file".to_owned()))?;
        self.reader.seek(frame)?;
        Ok(())
    }

    fn read(&mut self, frames: usize, interleaved: &mut Vec<f32>) -> Result<usize, Error> {
        let spec = self.reader.spec();
        let channels = usize::from(spec.channels);
        let wanted = frames * channels;
        let before = interleaved.len();
        let broken = |error: hound::Error| Error::Io(format!("Broken WAV data: {error}"));
        match spec.sample_format {
            SampleFormat::Float => {
                for sample in self.reader.samples::<f32>().take(wanted) {
                    interleaved.push(sample.map_err(broken)?);
                }
            }
            SampleFormat::Int => {
                let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
                for sample in self.reader.samples::<i32>().take(wanted) {
                    interleaved.push(sample.map_err(broken)? as f32 * scale);
                }
            }
        }
        // Drop a trailing partial frame.
        let read = (interleaved.len() - before) / channels;
        interleaved.truncate(before + read * channels);
        Ok(read)
    }
}

/// Writes `audio` as 32-bit float WAV.
pub fn write_wav(path: &Path, audio: &Audio) -> Result<(), Error> {
    let spec = WavSpec {
        channels: audio.channels.len() as u16,
        sample_rate: audio.sample_rate,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let failed =
        |error: hound::Error| Error::Io(format!("Cannot write {}: {error}", path.display()));
    let mut writer = WavWriter::create(path, spec).map_err(failed)?;
    for frame in 0..audio.frames() {
        for channel in &audio.channels {
            writer.write_sample(channel[frame]).map_err(failed)?;
        }
    }
    writer.finalize().map_err(failed)
}
