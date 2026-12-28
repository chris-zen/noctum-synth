//! The reference sounds being matched and the attempts made at them.
//!
//! Instrument-free: an attempt carries whatever the instrument needs to bring
//! its patch back, as `P`.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::mcp::profile::{MAX_KEPT_AUDIO, Sound};
use noctum_analysis::{
    audio::Audio,
    compare::Comparison,
    time::Region,
    transcribe::{NoteEvent, Transcription},
};

/// References kept; loading another drops the oldest.
pub const MAX_REFERENCES: usize = 16;
/// Audio kept across all references.
pub const MAX_REFERENCE_BYTES: usize = 256 << 20;
/// Attempts kept; recording another drops the oldest.
pub const MAX_ATTEMPTS: usize = 100;

#[derive(Debug, Clone)]
pub struct Reference {
    pub id: String,
    pub path: PathBuf,
    /// The part of the file, in file time.
    pub region: Region,
    pub audio: Arc<Audio>,
    /// What was heard when it was loaded.
    pub heard: Arc<Transcription>,
    /// The notes comparisons play: as heard, or as corrected since.
    pub notes: Vec<NoteEvent>,
    /// Whether a client gave the notes, so they are not second-guessed.
    pub corrected: bool,
}

impl Reference {
    fn bytes(&self) -> usize {
        self.audio.frames() * self.audio.channels.len() * size_of::<f32>()
    }
}

#[derive(Debug, Clone)]
pub struct Attempt<P> {
    pub id: String,
    pub reference_id: String,
    pub label: String,
    pub comparison: Comparison,
    pub patch: P,
    /// What it measured and sounded like, when that was kept.
    pub sound: Option<Sound>,
}

#[derive(Debug)]
pub struct ReferenceStore<P> {
    references: VecDeque<Reference>,
    attempts: VecDeque<Attempt<P>>,
    loaded: u32,
    tried: u32,
}

impl<P> Default for ReferenceStore<P> {
    fn default() -> Self {
        Self {
            references: VecDeque::new(),
            attempts: VecDeque::new(),
            loaded: 0,
            tried: 0,
        }
    }
}

impl<P> ReferenceStore<P> {
    /// Keeps a new reference and returns it with its id.
    pub fn add(
        &mut self,
        path: PathBuf,
        region: Region,
        audio: Audio,
        heard: Transcription,
    ) -> Reference {
        self.loaded += 1;
        let reference = Reference {
            id: format!("ref{}", self.loaded),
            path,
            region,
            audio: Arc::new(audio),
            notes: heard.notes.clone(),
            corrected: false,
            heard: Arc::new(heard),
        };
        self.references.push_back(reference.clone());
        while self.references.len() > MAX_REFERENCES
            || (self.references.len() > 1
                && self.references.iter().map(Reference::bytes).sum::<usize>()
                    > MAX_REFERENCE_BYTES)
        {
            if let Some(dropped) = self.references.pop_front() {
                self.attempts
                    .retain(|attempt| attempt.reference_id != dropped.id);
            }
        }
        reference
    }

    /// The reference called `id`, or the last one loaded.
    pub fn get(&self, id: Option<&str>) -> Result<Reference, String> {
        let found = match id {
            Some(id) => self.references.iter().find(|reference| reference.id == id),
            None => self.references.back(),
        };
        found.cloned().ok_or_else(|| match id {
            Some(id) => format!("No reference {id:?}; describe_audio without arguments lists them"),
            None => "No reference is loaded; call load_reference first".to_owned(),
        })
    }

    pub fn references(&self) -> impl Iterator<Item = &Reference> {
        self.references.iter()
    }

    /// Replaces the notes of a reference.
    pub fn set_notes(&mut self, id: &str, notes: Vec<NoteEvent>) {
        if let Some(reference) = self.references.iter_mut().find(|r| r.id == id) {
            reference.notes = notes;
            reference.corrected = true;
        }
    }

    /// Keeps an attempt and returns its id.
    pub fn record(
        &mut self,
        reference_id: &str,
        label: String,
        comparison: Comparison,
        patch: P,
    ) -> String {
        self.tried += 1;
        let id = format!("try{}", self.tried);
        self.attempts.push_back(Attempt {
            id: id.clone(),
            reference_id: reference_id.to_owned(),
            label,
            comparison,
            patch,
            sound: None,
        });
        while self.attempts.len() > MAX_ATTEMPTS {
            self.attempts.pop_front();
        }
        id
    }

    /// Keeps what attempt `id` sounded like; only the newest attempts keep their audio.
    pub fn set_sound(&mut self, id: &str, sound: Sound) {
        if let Some(attempt) = self.attempts.iter_mut().find(|attempt| attempt.id == id) {
            attempt.sound = Some(sound);
        }
        let kept = self
            .attempts
            .iter()
            .filter(|attempt| attempt.sound.as_ref().is_some_and(|s| s.audio.is_some()))
            .count();
        for attempt in self
            .attempts
            .iter_mut()
            .filter(|attempt| attempt.sound.as_ref().is_some_and(|s| s.audio.is_some()))
            .take(kept.saturating_sub(MAX_KEPT_AUDIO))
        {
            if let Some(sound) = &mut attempt.sound {
                sound.audio = None;
            }
        }
    }

    /// Attempts at a reference, oldest first.
    pub fn attempts<'a>(&'a self, reference_id: &'a str) -> impl Iterator<Item = &'a Attempt<P>> {
        self.attempts
            .iter()
            .filter(move |attempt| attempt.reference_id == reference_id)
    }

    pub fn attempt(&self, id: &str) -> Result<&Attempt<P>, String> {
        self.attempts
            .iter()
            .find(|attempt| attempt.id == id)
            .ok_or_else(|| format!("No attempt {id:?}; list_attempts shows them"))
    }

    /// The highest scoring attempt at a reference.
    pub fn best(&self, reference_id: &str) -> Option<&Attempt<P>> {
        self.attempts
            .iter()
            .filter(|attempt| attempt.reference_id == reference_id)
            .max_by(|a, b| a.comparison.score.total_cmp(&b.comparison.score))
    }
}

/// Turns what a client asked for into a file that may be read.
///
/// A name without a folder is looked up in `folder`. With `restricted` set,
/// which is for clients on the network, nothing outside `folder` can be read,
/// and the answer does not say whether such a file exists.
pub fn resolve_audio_path(
    asked: &str,
    folder: Option<&Path>,
    restricted: bool,
) -> Result<PathBuf, String> {
    let asked = asked.trim();
    let mut path = match asked.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME")
            .map(|home| Path::new(&home).join(rest))
            .ok_or("There is no home folder to expand ~ with")?,
        None => PathBuf::from(asked),
    };
    if path.is_relative() {
        path = folder.ok_or("Give the full path of the file")?.join(path);
    }
    let outside = || match folder {
        Some(folder) => format!(
            "While network access is on, only files inside {} can be loaded",
            folder.display()
        ),
        None => "Files cannot be loaded while network access is on".to_owned(),
    };
    let is_wav = |path: &Path| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
    };
    if !is_wav(&path) {
        return Err("Only .wav files can be loaded so far".to_owned());
    }
    // Resolving links first stops a name inside the folder from leading out.
    let real = path.canonicalize();
    if restricted {
        let folder = folder
            .and_then(|folder| folder.canonicalize().ok())
            .ok_or_else(outside)?;
        return real
            .ok()
            .filter(|real| real.starts_with(&folder) && is_wav(real) && real.is_file())
            .ok_or_else(outside);
    }
    let real = real.map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    if !real.is_file() || !is_wav(&real) {
        return Err(format!("{} is not a WAV file", path.display()));
    }
    Ok(real)
}

#[cfg(test)]
mod tests {
    use noctum_analysis::{
        audio::Audio, compare::Comparison, time::Region, transcribe::Transcription,
    };

    use crate::mcp::references::{
        MAX_ATTEMPTS, MAX_REFERENCES, ReferenceStore, resolve_audio_path,
    };

    #[test]
    fn old_references_and_their_attempts_are_dropped() {
        let mut store = ReferenceStore::<u32>::default();
        assert!(store.get(None).is_err());
        let first = add(&mut store);
        store.record(&first, "a".into(), comparison(50.0), 1);
        for _ in 0..MAX_REFERENCES {
            add(&mut store);
        }
        assert_eq!(store.references().count(), MAX_REFERENCES);
        assert!(store.get(Some(&first)).is_err());
        assert!(store.attempt("try1").is_err());
        assert_eq!(store.get(None).unwrap().id, "ref17");
    }

    #[test]
    fn only_the_newest_attempts_keep_their_audio() {
        use crate::mcp::profile::{MAX_KEPT_AUDIO, Profile, Sound};
        let profile = Profile {
            attack_s: None,
            centroid_hz: 0.0,
            upper_harmonics_db: None,
            crest_db: 0.0,
            rms_db: 0.0,
            peak_db: 0.0,
        };
        let mut store = ReferenceStore::<u32>::default();
        let reference = add(&mut store);
        let total = MAX_KEPT_AUDIO + 3;
        for index in 0..total {
            let id = store.record(&reference, String::new(), comparison(1.0), index as u32);
            let audio = Some(std::sync::Arc::new(Audio::mono_from(48_000, vec![0.0; 4])));
            store.set_sound(
                &id,
                Sound {
                    profile,
                    reference: profile,
                    audio,
                },
            );
        }
        let kept: Vec<bool> = (1..=total)
            .map(|n| {
                store
                    .attempt(&format!("try{n}"))
                    .unwrap()
                    .sound
                    .as_ref()
                    .unwrap()
                    .audio
                    .is_some()
            })
            .collect();
        assert_eq!(kept.iter().filter(|kept| **kept).count(), MAX_KEPT_AUDIO);
        assert!(!kept[0] && kept[total - 1]);
    }

    #[test]
    fn attempts_are_capped_and_the_best_is_found() {
        let mut store = ReferenceStore::<u32>::default();
        let reference = add(&mut store);
        for index in 0..=MAX_ATTEMPTS {
            let score = if index == 5 { 90.0 } else { 10.0 };
            store.record(&reference, String::new(), comparison(score), index as u32);
        }
        assert_eq!(store.attempts(&reference).count(), MAX_ATTEMPTS);
        assert!(store.attempt("try1").is_err());
        assert_eq!(store.best(&reference).unwrap().patch, 5);
    }

    #[test]
    fn network_clients_stay_inside_the_references_folder() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("references");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("in.wav"), b"x").unwrap();
        std::fs::write(root.path().join("out.wav"), b"x").unwrap();
        std::fs::write(folder.join("notes.txt"), b"x").unwrap();

        assert!(resolve_audio_path("in.wav", Some(&folder), true).is_ok());
        let outside = root.path().join("out.wav");
        let outside = outside.to_str().unwrap();
        assert!(resolve_audio_path(outside, Some(&folder), false).is_ok());
        let refused = resolve_audio_path(outside, Some(&folder), true).unwrap_err();
        // A file that does not exist is refused in the same words.
        let missing = resolve_audio_path("../absent.wav", Some(&folder), true).unwrap_err();
        assert_eq!(refused, missing);
        assert!(resolve_audio_path("../out.wav", Some(&folder), true).is_err());
        assert!(resolve_audio_path("notes.txt", Some(&folder), false).is_err());
        assert!(resolve_audio_path("in.wav", None, true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_cannot_lead_out_of_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("references");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(root.path().join("out.wav"), b"x").unwrap();
        std::os::unix::fs::symlink(root.path().join("out.wav"), folder.join("link.wav")).unwrap();
        assert!(resolve_audio_path("link.wav", Some(&folder), true).is_err());
    }

    fn add(store: &mut ReferenceStore<u32>) -> String {
        let region = Region {
            start_s: 0.0,
            end_s: 1.0,
        };
        let audio = Audio::mono_from(48_000, vec![0.0; 16]);
        store
            .add("a.wav".into(), region, audio, Transcription::default())
            .id
    }

    fn comparison(score: f32) -> Comparison {
        Comparison {
            score,
            distances: Vec::new(),
            differences: Vec::new(),
            notes_compared: 1,
        }
    }
}
