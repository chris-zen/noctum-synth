//! Translates the patch files from before the preset format, once. To be
//! deleted after it has run.
//!
//! ```text
//! translate_presets desktop <config folder>
//! translate_presets mini <programs folder>
//! ```
//!
//! It first copies what it will change into a backup beside it, and refuses to
//! run where that backup already is. A file is written only if the program read
//! back from the new form equals the one in the old.

use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

use noctum_hesper::instrument::{PatchFile as HesperOld, Program, preset::json as hesper};
use noctum_selkie::{Multi, PatchFile as SelkieOld, preset::json as selkie};
use noctum_talos::{ProgramFile as TalosOld, preset::json as talos};
use serde_json::{Value, json};

const BACKUP: &str = "backup-before-preset-format";

#[derive(Clone, Copy)]
enum Instrument {
    Hesper,
    Selkie,
    Talos,
}

#[derive(Default)]
struct Report {
    translated: usize,
    already: usize,
    failed: Vec<String>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(what), Some(dir)) = (args.next(), args.next()) else {
        return Err("usage: translate_presets desktop|mini <folder>".into());
    };
    let dir = PathBuf::from(dir);
    let mut report = Report::default();
    match what.as_str() {
        "desktop" => desktop(&dir, &mut report)?,
        "mini" => mini(&dir, &mut report)?,
        _ => return Err("the first argument is desktop or mini".into()),
    }
    println!(
        "{} translated, {} already new, {} left as they were",
        report.translated,
        report.already,
        report.failed.len()
    );
    for failure in &report.failed {
        println!("  {failure}");
    }
    Ok(())
}

fn desktop(root: &Path, report: &mut Report) -> Result<(), Box<dyn Error>> {
    let backup = root.join(BACKUP);
    if backup.exists() {
        return Err(format!("{} is already there", backup.display()).into());
    }
    for (folder, instrument, extension, autosave_version) in [
        ("hesper", Instrument::Hesper, "json", 4),
        ("selkie", Instrument::Selkie, "selkie", 5),
        ("talos", Instrument::Talos, "talos", 2),
    ] {
        let dir = root.join(folder);
        if !dir.is_dir() {
            continue;
        }
        copy(&dir, &backup.join(folder))?;
        for path in files(&dir.join("patches"), extension)? {
            file(&path, report, |old| translate(instrument, old, ""));
        }
        let autosave_path = dir.join("patch.json");
        if autosave_path.exists() {
            file(&autosave_path, report, |old| {
                autosave(instrument, old, autosave_version)
            });
        }
        let history_path = dir.join("history.json");
        if history_path.exists() {
            history(&history_path, instrument, report)?;
        }
    }
    Ok(())
}

fn mini(dir: &Path, report: &mut Report) -> Result<(), Box<dyn Error>> {
    let mut backup = dir.as_os_str().to_owned();
    backup.push("-");
    backup.push(BACKUP);
    let backup = PathBuf::from(backup);
    if backup.exists() {
        return Err(format!("{} is already there", backup.display()).into());
    }
    copy(dir, &backup)?;
    for path in files(dir, "json")? {
        let instrument = if path.parent() == Some(dir) {
            Instrument::Hesper
        } else {
            Instrument::Selkie
        };
        file(&path, report, |old| {
            let name = old["name"].as_str().unwrap_or_default().to_owned();
            translate(instrument, old, &name)
        });
    }
    Ok(())
}

/// Rewrites one file with what `translate` makes of it.
fn file(
    path: &Path,
    report: &mut Report,
    translate: impl FnOnce(Value) -> Result<Option<Value>, String>,
) {
    let outcome = fs::read_to_string(path)
        .map_err(|error| error.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
        .and_then(translate)
        .and_then(|new| match new {
            Some(new) => serde_json::to_string_pretty(&new)
                .map_err(|error| error.to_string())
                .and_then(|text| fs::write(path, text).map_err(|error| error.to_string()))
                .map(|()| true),
            None => Ok(false),
        });
    match outcome {
        Ok(true) => report.translated += 1,
        Ok(false) => report.already += 1,
        Err(error) => report.failed.push(format!("{}: {error}", path.display())),
    }
}

/// The new form of a patch in the old one, or `None` if it is new already.
/// `name` is that of a Selkie program on the Mini, which its file holds beside
/// the patch.
fn translate(instrument: Instrument, mut old: Value, name: &str) -> Result<Option<Value>, String> {
    if old.get("format").is_some() {
        return Ok(None);
    }
    let error = |error: serde_json::Error| error.to_string();
    let unsupported = || "a version that cannot be read".to_owned();
    let new = match instrument {
        Instrument::Hesper => {
            let file: HesperOld = serde_json::from_value(old).map_err(error)?;
            let program: Program = file.into_program().ok_or_else(unsupported)?;
            let new = serde_json::to_value(hesper::to_file(&program)).map_err(error)?;
            // As the app reads it: from text.
            let text = serde_json::to_string(&new).map_err(error)?;
            let read = serde_json::from_str(&text).map_err(error)?;
            let (read, omissions) =
                hesper::from_file(read).map_err(|error| format!("{error:?}"))?;
            if omissions.any()
                || format!("{:?}", read.patch) != format!("{:?}", program.patch)
                || read.patterns != program.patterns
            {
                return Err("would not come back the same".into());
            }
            new
        }
        Instrument::Selkie => {
            if let Value::Object(entries) = &mut old {
                entries.remove("name");
            }
            let file: SelkieOld = serde_json::from_value(old).map_err(error)?;
            let setup: Multi = file.into_multi().ok_or_else(unsupported)?;
            let new = serde_json::to_value(selkie::to_file(&setup, name)).map_err(error)?;
            let text = serde_json::to_string(&new).map_err(error)?;
            let read = serde_json::from_str(&text).map_err(error)?;
            let (read, _, omissions) =
                selkie::from_file(read).map_err(|error| format!("{error:?}"))?;
            if omissions.any() || read != setup {
                return Err("would not come back the same".into());
            }
            new
        }
        Instrument::Talos => {
            let file: TalosOld = serde_json::from_value(old).map_err(error)?;
            let program = file.into_program().ok_or_else(unsupported)?;
            let new = serde_json::to_value(talos::to_file(&program, "")).map_err(error)?;
            let text = serde_json::to_string(&new).map_err(error)?;
            let read = serde_json::from_str(&text).map_err(error)?;
            let (read, _, omissions) =
                talos::from_file(read).map_err(|error| format!("{error:?}"))?;
            if omissions.any() || read != program {
                return Err("would not come back the same".into());
            }
            new
        }
    };
    Ok(Some(new))
}

/// The live patch as the desktop app keeps it, with what it was loaded as.
fn autosave(instrument: Instrument, mut old: Value, version: u8) -> Result<Option<Value>, String> {
    let mut changed = false;
    for entry in ["patch", "baseline"] {
        if old[entry].is_null() {
            continue;
        }
        if let Some(new) = translate(instrument, old[entry].take(), "")
            .map_err(|error| format!("{entry}: {error}"))?
        {
            old[entry] = new;
            changed = true;
        } else {
            return Ok(None);
        }
    }
    old["schema_version"] = json!(version);
    Ok(changed.then_some(old))
}

/// The history holds each patch as text. An entry that cannot be read is left
/// out of it.
fn history(path: &Path, instrument: Instrument, report: &mut Report) -> Result<(), Box<dyn Error>> {
    let mut history: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    let entries = history["entries"]
        .as_array_mut()
        .ok_or("a history without entries")?;
    let mut lost = 0;
    entries.retain_mut(|entry| {
        let translated = entry["patch"]
            .as_str()
            .ok_or_else(String::new)
            .and_then(|text| serde_json::from_str(text).map_err(|error| error.to_string()))
            .and_then(|old| translate(instrument, old, ""));
        match translated {
            Ok(Some(new)) => entry["patch"] = json!(new.to_string()),
            Ok(None) => {}
            Err(_) => lost += 1,
        }
        !matches!(entry["patch"].as_str(), None | Some(""))
            && serde_json::from_str::<Value>(entry["patch"].as_str().unwrap_or_default())
                .is_ok_and(|patch| patch.get("format").is_some())
    });
    fs::write(path, history.to_string())?;
    report.translated += 1;
    if lost > 0 {
        report.failed.push(format!(
            "{}: {lost} entries could not be read and were left out",
            path.display()
        ));
    }
    Ok(())
}

/// The files with `extension` below `dir`.
fn files(dir: &Path, extension: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if !folder.is_dir() {
            continue;
        }
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|found| found == extension) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
