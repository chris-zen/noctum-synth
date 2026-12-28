//! The instruments were once called otherwise, and so were their folders, the
//! entries of the app's settings and Selkie's patch files. [`migrate`] brings what
//! an older build left to the names of today.

use std::{fs, io, path::Path};

use serde_json::Value;

/// Old and new name of each instrument's folder, which is also what the settings
/// call it.
const INSTRUMENTS: [(&str, &str); 2] = [("prophet-rev2", "hesper"), ("chimera", "selkie")];

const SETTINGS_FILES: [&str; 2] = ["desktop.json", "desktop.backup.json"];

/// Renames what has an old name in the config root `root`. What already has the
/// new name is never written over, and what cannot be renamed stays and is named.
pub fn migrate(root: &Path) {
    for (old, new) in INSTRUMENTS {
        rename(&root.join(old), &root.join(new));
    }
    rename_patches(&root.join("selkie/patches"));
    for name in SETTINGS_FILES {
        let path = root.join(name);
        if let Err(error) = rename_entries(&path) {
            eprintln!("Cannot update {}: {error}", path.display());
        }
    }
}

fn rename(old: &Path, new: &Path) {
    if old.exists()
        && !new.exists()
        && let Err(error) = fs::rename(old, new)
    {
        eprintln!("Cannot rename {}: {error}", old.display());
    }
}

fn rename_patches(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            rename_patches(&path);
        } else if path.extension().is_some_and(|ext| ext == "chimera") {
            rename(&path, &path.with_extension("selkie"));
        }
    }
}

/// The selected instrument, and the MIDI output of each one.
fn rename_entries(path: &Path) -> io::Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    // A file that is not JSON is for the loader to report.
    let Ok(mut settings) = serde_json::from_str::<Value>(&text) else {
        return Ok(());
    };
    let mut changed = false;
    for (old, new) in INSTRUMENTS {
        if let Some(selected) = settings.get_mut("instrument")
            && selected == old
        {
            *selected = new.into();
            changed = true;
        }
        if let Some(outputs) = settings
            .pointer_mut("/midi/outputs")
            .and_then(Value::as_object_mut)
            && !outputs.contains_key(new)
            && let Some(output) = outputs.remove(old)
        {
            outputs.insert(new.to_owned(), output);
            changed = true;
        }
    }
    if changed {
        // Beside it first, so that the file is never half written.
        let partial = path.with_extension("json.tmp");
        fs::write(&partial, serde_json::to_string_pretty(&settings)?)?;
        fs::rename(&partial, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use crate::legacy_names::migrate;

    #[test]
    fn what_an_older_build_left_gets_the_new_names() {
        let root = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("prophet-rev2/patch.json", "rev2");
        write("chimera/patches/Bass/Deep.chimera", "deep");
        let settings = json!({
            "instrument": "chimera",
            "midi": { "outputs": { "prophet-rev2": { "channel": 3 }, "chimera": {} } },
            "from_a_newer_build": 1,
        });
        write("desktop.json", &settings.to_string());

        migrate(root.path());
        migrate(root.path());

        let read = |file: &str| fs::read_to_string(root.path().join(file)).unwrap();
        assert_eq!(read("hesper/patch.json"), "rev2");
        assert_eq!(read("selkie/patches/Bass/Deep.selkie"), "deep");
        assert_eq!(
            serde_json::from_str::<Value>(&read("desktop.json")).unwrap(),
            json!({
                "instrument": "selkie",
                "midi": { "outputs": { "hesper": { "channel": 3 }, "selkie": {} } },
                "from_a_newer_build": 1,
            })
        );
    }

    #[test]
    fn nothing_with_a_new_name_is_written_over() {
        let root = tempfile::tempdir().unwrap();
        for (folder, text) in [("chimera", "old"), ("selkie", "new")] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
            fs::write(root.path().join(folder).join("patch.json"), text).unwrap();
        }

        migrate(root.path());

        let read = |file: &str| fs::read_to_string(root.path().join(file)).unwrap();
        assert_eq!(read("selkie/patch.json"), "new");
        assert_eq!(read("chimera/patch.json"), "old");
    }
}
