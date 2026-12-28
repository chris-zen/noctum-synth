//! WAV files of offline renders, for the user to listen to.

use std::path::{Path, PathBuf};

use crate::mcp::analysis::Rendered;

/// Captures kept on disk; older ones are deleted.
const KEPT_CAPTURES: usize = 20;

/// Saves `rendered` as a 32-bit float WAV in `dir`. `name` ends the file name,
/// so it has to be usable as part of one.
pub fn save_wav(rendered: &Rendered, dir: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let path = dir.join(format!("{stamp}-{name}.wav"));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rendered.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).map_err(|error| error.to_string())?;
    for (left, right) in rendered.left.iter().zip(&rendered.right) {
        writer
            .write_sample(*left)
            .map_err(|error| error.to_string())?;
        writer
            .write_sample(*right)
            .map_err(|error| error.to_string())?;
    }
    writer.finalize().map_err(|error| error.to_string())?;
    prune(dir);
    Ok(path)
}

fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut wavs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "wav"))
        .collect();
    // Names start with a millisecond timestamp, so they sort oldest first.
    wavs.sort();
    let excess = wavs.len().saturating_sub(KEPT_CAPTURES);
    for path in &wavs[..excess] {
        let _ = std::fs::remove_file(path);
    }
}
