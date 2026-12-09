use std::path::{Path, PathBuf};

use synth_prophet::rev2::{PATCH_SCHEMA_VERSION, Patch, PatchFile};

use synth_desktop_core::config::config_root;

const MODIFIED_SUFFIX: &str = " *";
const FACTORY_BANK_MIN: u8 = 1;
const FACTORY_BANK_MAX: u8 = 6;
const FACTORY_PROGRAM_MIN: u8 = 1;
const FACTORY_PROGRAM_MAX: u8 = 128;

pub struct PatchManager {
    pub save_name: String,
    pub(crate) loaded_name: String,
    pub(crate) baseline: Option<Patch>,
    pub patch_names: Vec<String>,
    pub(crate) config_dir: PathBuf,
    pub(crate) patches_dir: PathBuf,
}

impl PatchManager {
    pub fn new() -> Self {
        let config_dir = config_root().unwrap_or_default();
        let patches_dir = config_dir.join("patches");
        let _ = std::fs::create_dir_all(&patches_dir);
        let patch_names = list_patch_files(&patches_dir);
        Self {
            save_name: String::new(),
            loaded_name: String::new(),
            baseline: None,
            patch_names,
            config_dir,
            patches_dir,
        }
    }

    pub fn restore_autosave_metadata(
        &mut self,
        loaded_name: String,
        baseline: Option<Patch>,
        save_name: String,
    ) {
        self.loaded_name = loaded_name;
        self.baseline = baseline;
        self.save_name = strip_modified_suffix(if save_name.is_empty() {
            self.loaded_name.trim()
        } else {
            save_name.trim()
        })
        .to_string();
    }

    pub fn set_loaded_patch(&mut self, name: &str, patch: &Patch) {
        self.loaded_name = name.to_string();
        self.save_name = name.to_string();
        self.baseline = (!name.is_empty()).then(|| patch.clone());
    }

    pub fn is_program_modified(&self, current: &Patch) -> bool {
        !self.loaded_name.is_empty()
            && self
                .baseline
                .as_ref()
                .is_some_and(|baseline| !patches_equal(baseline, current))
    }

    pub fn canonical_save_name(&self) -> String {
        strip_modified_suffix(self.save_name.trim()).to_string()
    }

    pub fn write_patch(&self, name: &str, patch: &Patch) -> std::io::Result<PathBuf> {
        let path = self.patches_dir.join(format!("{name}.json"));
        let json =
            serde_json::to_string_pretty(&PatchFile::from(patch)).map_err(std::io::Error::other)?;
        std::fs::write(&path, json)?;
        Ok(path)
    }

    pub fn save_program(&mut self, name: &str, patch: &Patch) -> std::io::Result<()> {
        self.write_patch(name, patch)?;
        self.set_loaded_patch(name, patch);
        Ok(())
    }

    pub fn save_program_autosave(&self, patch: &Patch) {
        let file = AutosaveFile {
            schema_version: PATCH_SCHEMA_VERSION,
            patch: PatchFile::from(patch),
            loaded_name: self.loaded_name.clone(),
            baseline: self.baseline.as_ref().map(PatchFile::from),
            save_name: self.save_name.clone(),
        };
        if let Ok(json) = serde_json::to_string_pretty(&file) {
            let _ = std::fs::write(self.config_dir.join("patch.json"), json);
        }
    }

    pub fn load_autosave(&self) -> Option<(Patch, String, Option<Patch>, String)> {
        let contents = std::fs::read_to_string(self.config_dir.join("patch.json")).ok()?;
        let file = serde_json::from_str::<AutosaveFile>(&contents).ok()?;
        if file.schema_version > PATCH_SCHEMA_VERSION {
            return None;
        }
        Some((
            file.patch.into_patch()?,
            file.loaded_name,
            file.baseline.and_then(PatchFile::into_patch),
            file.save_name,
        ))
    }

    pub fn load_patch(&self, name: &str) -> Option<Patch> {
        load_patch_file(&self.patches_dir.join(format!("{name}.json")))
    }

    pub fn refresh(&mut self) {
        self.patch_names = list_patch_files(&self.patches_dir);
    }

    pub fn adjacent_patch_name(&self, delta: isize) -> Option<&str> {
        if self.patch_names.is_empty() {
            return None;
        }
        let index = self
            .patch_names
            .iter()
            .position(|name| name == self.loaded_name.trim())
            .unwrap_or(0);
        let next = (index as isize + delta).rem_euclid(self.patch_names.len() as isize) as usize;
        Some(self.patch_names[next].as_str())
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AutosaveFile {
    schema_version: u8,
    patch: PatchFile,
    #[serde(default)]
    loaded_name: String,
    #[serde(default)]
    baseline: Option<PatchFile>,
    #[serde(default)]
    save_name: String,
}

pub(crate) fn factory_patch_name(bank: u8, program: u8, title: &str) -> Option<String> {
    Some(format!(
        "{}-{}",
        factory_slot_slug(bank, program)?,
        patch_filename(title)
    ))
}

pub(crate) fn factory_slot_slug(bank: u8, program: u8) -> Option<String> {
    if !(FACTORY_BANK_MIN..=FACTORY_BANK_MAX).contains(&bank)
        || !(FACTORY_PROGRAM_MIN..=FACTORY_PROGRAM_MAX).contains(&program)
    {
        return None;
    }
    Some(format!("F{bank}-{program:03}"))
}

/// Whether `name` follows the factory pattern `F<bank 1-6>-<NNN>-...`.
pub(crate) fn is_factory_patch_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 7
        && bytes[0] == b'F'
        && (b'1'..=b'6').contains(&bytes[1])
        && bytes[2] == b'-'
        && bytes[3..6].iter().all(u8::is_ascii_digit)
        && bytes[6] == b'-'
}

pub(crate) fn patch_filename(title: &str) -> String {
    let sanitized = sanitize_filename(title);
    if sanitized.is_empty() {
        "Patch".to_string()
    } else {
        sanitized
    }
}

fn sanitize_filename(name: &str) -> String {
    let mut output = String::with_capacity(name.len());
    let mut separator = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
            output.push(character);
            separator = false;
        } else if !separator && !output.is_empty() {
            output.push('_');
            separator = true;
        }
    }
    output.trim_end_matches('_').to_string()
}

pub(crate) fn load_factory_slot(bank: u8, program: u8) -> Option<Patch> {
    let dir = config_root()
        .map(|dir| dir.join("patches"))
        .unwrap_or_else(|| PathBuf::from("patches"));
    load_factory_slot_from_dir(&dir, bank, program)
}

fn load_factory_slot_from_dir(dir: &Path, bank: u8, program: u8) -> Option<Patch> {
    let slug = factory_slot_slug(bank, program)?;
    let prefix = format!("{slug}-");
    let path = std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        let stem = path.file_stem()?.to_str()?;
        (path.extension().and_then(|ext| ext.to_str()) == Some("json")
            && (stem == slug || stem.starts_with(&prefix)))
        .then_some(path)
    })?;
    load_patch_file(&path)
}

fn load_patch_file(path: &Path) -> Option<Patch> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|contents| serde_json::from_str::<PatchFile>(&contents).ok())
        .and_then(PatchFile::into_patch)
}

fn strip_modified_suffix(name: &str) -> &str {
    name.strip_suffix(MODIFIED_SUFFIX).unwrap_or(name)
}

fn patches_equal(a: &Patch, b: &Patch) -> bool {
    serde_json::to_string(a).ok() == serde_json::to_string(b).ok()
}

fn list_patch_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()?.to_str()? == "json")
                .then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use synth_prophet::rev2::{LayerMode, Patch};

    use crate::patch_store::{
        PatchManager, factory_patch_name, load_factory_slot_from_dir, patch_filename, patches_equal,
    };

    #[test]
    fn manager_tracks_the_full_program_baseline() {
        let mut manager = PatchManager {
            save_name: "preset".into(),
            loaded_name: "preset".into(),
            baseline: None,
            patch_names: vec!["preset".into()],
            config_dir: PathBuf::new(),
            patches_dir: PathBuf::new(),
        };
        let baseline = Patch::default();
        manager.set_loaded_patch("preset", &baseline);
        let mut changed = baseline.clone();
        changed.layer_b.filter.resonance = 0.75;
        assert!(manager.is_program_modified(&changed));
    }

    #[test]
    fn adjacent_patch_navigation_wraps() {
        let manager = PatchManager {
            save_name: "a".into(),
            loaded_name: "a".into(),
            baseline: None,
            patch_names: vec!["a".into(), "b".into(), "c".into()],
            config_dir: PathBuf::new(),
            patches_dir: PathBuf::new(),
        };
        assert_eq!(manager.adjacent_patch_name(-1), Some("c"));
        assert_eq!(manager.adjacent_patch_name(1), Some("b"));
    }

    #[test]
    fn save_load_and_autosave_preserve_full_program_state() {
        let root =
            std::env::temp_dir().join(format!("noctum-store-roundtrip-{}", std::process::id()));
        let patches = root.join("patches");
        std::fs::create_dir_all(&patches).unwrap();
        let mut manager = PatchManager {
            save_name: "draft".into(),
            loaded_name: String::new(),
            baseline: None,
            patch_names: Vec::new(),
            config_dir: root.clone(),
            patches_dir: patches,
        };
        let mut patch = Patch {
            mode: LayerMode::Split,
            split_point: 48,
            ..Patch::default()
        };
        patch.layer_b.filter.cutoff = 8_000.0;

        manager.save_program("roundtrip", &patch).unwrap();
        assert!(patches_equal(
            &manager.load_patch("roundtrip").unwrap(),
            &patch
        ));
        manager.save_program_autosave(&patch);
        let (restored, loaded_name, baseline, save_name) = manager.load_autosave().unwrap();
        assert!(patches_equal(&restored, &patch));
        assert_eq!(loaded_name, "roundtrip");
        assert!(patches_equal(&baseline.unwrap(), &patch));
        assert_eq!(save_name, "roundtrip");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn factory_slot_files_are_found_by_bank_and_program() {
        let root = std::env::temp_dir().join(format!("noctum-store-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let manager = PatchManager {
            save_name: String::new(),
            loaded_name: String::new(),
            baseline: None,
            patch_names: Vec::new(),
            config_dir: root.clone(),
            patches_dir: root.clone(),
        };
        let patch = Patch {
            mode: LayerMode::Stack,
            ..Default::default()
        };
        let name = factory_patch_name(1, 1, "Init").unwrap();
        manager.write_patch(&name, &patch).unwrap();
        assert_eq!(
            load_factory_slot_from_dir(&root, 1, 1).unwrap().mode,
            LayerMode::Stack
        );
        assert_eq!(patch_filename(""), "Patch");
        std::fs::remove_dir_all(root).unwrap();
    }
}
