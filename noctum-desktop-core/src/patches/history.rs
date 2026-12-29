//! What the live patch went through, so that any earlier state can be got back.
//!
//! The app shows [`History`] the patch once per frame. A change becomes an
//! entry, and changes that continue the previous one merge into it: the same
//! values moved again by the same side (you or the AI), without a pause. An
//! entry holds the whole patch as it was after the change, so the one before it
//! is how the patch was before. Going back to an entry deletes nothing; the next
//! change is added at the end.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::patches::PatchFormat;

/// Entries kept besides the pinned ones.
pub const MAX_UNPINNED: usize = 200;
/// A change this long after the previous one starts a new entry.
const MERGE_WINDOW: Duration = Duration::from_secs(10);
/// A change of more values than this is a patch being replaced.
const BULK_CHANGES: usize = 24;
/// Stop counting differences here.
const DIFF_LIMIT: usize = 64;
const FILE_NAME: &str = "history.json";
const FILE_VERSION: u32 = 1;

/// Who made a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// A knob, the keyboard, a MIDI controller or a menu of the app.
    User,
    /// An MCP tool call, by the tool's name.
    Ai(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// Seconds since the Unix epoch of the latest change merged into this entry.
    pub at: u64,
    pub source: Source,
    /// What changed, e.g. `A filter.cutoff: 900 -> 2400`.
    pub label: String,
    /// A name the user gave it.
    #[serde(default)]
    pub name: Option<String>,
    /// Pinned entries are never dropped.
    #[serde(default)]
    pub pinned: bool,
    /// The patch after the change, as compact patch-file JSON.
    patch: String,
    /// Name of the loaded preset at that moment, as the name field showed it.
    #[serde(default)]
    pub loaded_name: String,
    /// Merging needs the values this entry changed; entries from an earlier run have none.
    #[serde(skip)]
    run: Option<Run>,
}

/// The values a merged run of changes moves.
#[derive(Debug, Clone)]
struct Run {
    paths: Vec<String>,
    /// Value of the first path before the run started.
    first_from: String,
}

/// A state to go back to: the patch and the preset name that went with it.
pub struct Restored<P> {
    pub patch: P,
    pub loaded_name: String,
}

#[derive(Serialize, Deserialize)]
struct HistoryFile {
    version: u32,
    next_id: u64,
    entries: Vec<Entry>,
}

/// What [`History::audition`] was given.
struct Auditioned<P> {
    json: String,
    patch: P,
    loaded_name: String,
}

/// The history of one instrument's live patch.
pub struct History<F: PatchFormat> {
    entries: Vec<Entry>,
    next_id: u64,
    /// Index of the entry the patch was moved back to; `None` at the end.
    cursor: Option<usize>,
    /// The patch as of the last look.
    head: String,
    head_value: Option<Value>,
    last_change: Option<Instant>,
    dirty: bool,
    path: Option<PathBuf>,
    /// A patch loaded to be listened to, not recorded unless it is edited.
    auditioned: Option<Auditioned<F::Patch>>,
}

impl<F: PatchFormat> Default for History<F> {
    fn default() -> Self {
        Self::empty(None)
    }
}

impl<F: PatchFormat> History<F> {
    fn empty(path: Option<PathBuf>) -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            cursor: None,
            head: String::new(),
            head_value: None,
            last_change: None,
            dirty: false,
            path,
            auditioned: None,
        }
    }

    /// Reads the history kept in `dir`; a missing or unreadable file gives an empty one.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE_NAME);
        let mut history = Self::empty(Some(path.clone()));
        let file = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<HistoryFile>(&text).ok())
            .filter(|file| file.version == FILE_VERSION);
        if let Some(file) = file {
            history.next_id = file.next_id.max(1);
            history.entries = file.entries;
            // Labels written before the app font's gaps were known used arrows and dots it cannot draw.
            for entry in &mut history.entries {
                entry.label = entry
                    .label
                    .replace('\u{2192}', "->")
                    .replace('\u{2026}', "...")
                    .replace('\u{2013}', "-");
            }
            if let Some(last) = history.entries.last() {
                history.head = last.patch.clone();
            }
        }
        history
    }

    /// Writes the history if it changed since it was last written.
    pub fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        if !self.dirty {
            return;
        }
        let file = HistoryFile {
            version: FILE_VERSION,
            next_id: self.next_id,
            entries: self.entries.clone(),
        };
        if let Ok(json) = serde_json::to_string(&file)
            && std::fs::write(path, json).is_ok()
        {
            self.dirty = false;
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Index of the entry the patch is at.
    pub fn current(&self) -> Option<usize> {
        self.cursor
            .or_else(|| self.entries.len().checked_sub(1))
            .filter(|_| !self.entries.is_empty())
    }

    /// Notes that `patch` was loaded to be listened to, as when browsing: the
    /// next looks skip it while it stays as it was loaded. Once edited, it is
    /// recorded as loaded, then as changed. Another audition forgets it.
    pub fn audition(&mut self, patch: &F::Patch, loaded_name: &str) {
        self.auditioned = to_json::<F>(patch).map(|json| Auditioned {
            json,
            patch: patch.clone(),
            loaded_name: loaded_name.to_owned(),
        });
        // Loading a patch over its own edits must not merge with them.
        self.last_change = None;
    }

    /// Takes `patch` for the one of the last look, after a change that is not worth
    /// going back to. Nothing may have changed between that look and this change.
    pub fn overlook(&mut self, patch: &F::Patch) {
        let Some(json) = to_json::<F>(patch) else {
            return;
        };
        if let Some(auditioned) = &mut self.auditioned {
            auditioned.json = json;
            auditioned.patch = patch.clone();
        } else if !self.entries.is_empty() {
            self.head = json;
            self.head_value = None;
        }
    }

    /// Stops listening: the patch as it is now is recorded like any other.
    pub fn settle(&mut self) {
        self.auditioned = None;
    }

    /// Records the patch if it differs from the last look.
    pub fn observe(&mut self, patch: &F::Patch, loaded_name: &str, source: Source) -> bool {
        self.observe_labelled(patch, loaded_name, source, None)
    }

    /// As [`Self::observe`], with a label the client gave; such an entry never merges.
    pub fn observe_labelled(
        &mut self,
        patch: &F::Patch,
        loaded_name: &str,
        source: Source,
        label: Option<&str>,
    ) -> bool {
        self.observe_at(
            patch,
            loaded_name,
            source,
            label,
            Instant::now(),
            unix_now(),
        )
    }

    fn observe_at(
        &mut self,
        patch: &F::Patch,
        loaded_name: &str,
        source: Source,
        label_given: Option<&str>,
        now: Instant,
        unix: u64,
    ) -> bool {
        let Some(json) = to_json::<F>(patch) else {
            return false;
        };
        if let Some(auditioned) = &self.auditioned {
            if auditioned.json == json {
                return false;
            }
            // It was edited, so what was loaded is recorded first, as an entry
            // of its own that neither side merges with.
            let loaded = self.auditioned.take().expect("checked above");
            self.last_change = None;
            self.observe_at(
                &loaded.patch,
                &loaded.loaded_name,
                Source::User,
                None,
                now,
                unix,
            );
            self.last_change = None;
        }
        if json == self.head {
            // Saving or loading under another name changes no value.
            if self.cursor.is_none()
                && let Some(last) = self.entries.last_mut()
                && last.loaded_name != loaded_name
            {
                last.loaded_name = loaded_name.to_owned();
                self.dirty = true;
            }
            return false;
        }
        let Ok(value) = serde_json::from_str::<Value>(&json) else {
            return false;
        };
        if self.entries.is_empty() {
            self.head_value = Some(value);
            self.head = json.clone();
            self.push(
                source_for_start(),
                "Program at start".into(),
                json,
                loaded_name,
                unix,
                None,
            );
            self.last_change = Some(now);
            return true;
        }
        let before = match self.head_value.take() {
            Some(before) => before,
            None => serde_json::from_str(&self.head).unwrap_or(Value::Null),
        };
        let mut changes = Vec::new();
        collect_changes(&before, &value, &mut String::new(), &mut changes);
        if changes.is_empty() {
            // An older version wrote the same values in another order.
            self.head = json;
            self.head_value = Some(value);
            return false;
        }
        let was_at_end = self.cursor.is_none();
        self.cursor = None;
        let paths: Vec<String> = changes.iter().map(|change| change.path.clone()).collect();
        let bulk = changes.len() > BULK_CHANGES;
        let recent = self
            .last_change
            .is_some_and(|at| now.duration_since(at) < MERGE_WINDOW);
        let merge = was_at_end
            && label_given.is_none()
            && recent
            && !bulk
            && self.entries.last().is_some_and(|last| {
                !last.pinned
                    && last.source == source
                    && last.run.as_ref().is_some_and(|run| run.paths == paths)
            });
        // A knob moved and brought back to where it started changed nothing.
        let undone =
            merge && self.entries.len() >= 2 && self.entries[self.entries.len() - 2].patch == json;
        if undone {
            self.entries.pop();
        } else if merge {
            let last = self.entries.last_mut().expect("checked above");
            let run = last.run.as_ref().expect("checked above");
            last.label = label_of::<F>(&changes, Some(&run.first_from));
            last.at = unix;
            last.patch = json.clone();
            last.loaded_name = loaded_name.to_owned();
        } else {
            let first_from = changes
                .first()
                .map_or_else(String::new, |change| change.from.clone());
            let label = match label_given {
                Some(given) => given.to_owned(),
                None if bulk => bulk_label::<F>(&self.head, patch),
                None => label_of::<F>(&changes, None),
            };
            let run = (!bulk && label_given.is_none()).then_some(Run { paths, first_from });
            self.push(source, label, json.clone(), loaded_name, unix, run);
        }
        self.head = json;
        self.head_value = Some(value);
        self.last_change = Some(now);
        self.dirty = true;
        true
    }

    fn push(
        &mut self,
        source: Source,
        label: String,
        patch: String,
        loaded_name: &str,
        at: u64,
        run: Option<Run>,
    ) {
        let id = self.next_id;
        self.next_id += 1;
        self.entries.push(Entry {
            id,
            at,
            source,
            label,
            name: None,
            pinned: false,
            patch,
            loaded_name: loaded_name.to_owned(),
            run,
        });
        self.trim();
        self.dirty = true;
    }

    /// Drops the oldest entries that are not pinned once there are too many.
    fn trim(&mut self) {
        let mut unpinned = self.entries.iter().filter(|entry| !entry.pinned).count();
        let mut index = 0;
        while unpinned > MAX_UNPINNED && index < self.entries.len() {
            if self.entries[index].pinned {
                index += 1;
            } else {
                self.entries.remove(index);
                unpinned -= 1;
                if let Some(cursor) = self.cursor.as_mut() {
                    *cursor = cursor.saturating_sub(1);
                }
            }
        }
    }

    /// Moves back (or forward) to the entry `id` and returns its patch to load.
    pub fn go_to(&mut self, id: u64) -> Option<Restored<F::Patch>> {
        let index = self.entries.iter().position(|entry| entry.id == id)?;
        self.go_to_index(index)
    }

    fn go_to_index(&mut self, index: usize) -> Option<Restored<F::Patch>> {
        let entry = self.entries.get(index)?;
        let patch = F::parse(&entry.patch).ok()?;
        self.head = entry.patch.clone();
        self.head_value = None;
        self.cursor = (index + 1 != self.entries.len()).then_some(index);
        self.last_change = None;
        Some(Restored {
            patch,
            loaded_name: entry.loaded_name.clone(),
        })
    }

    /// The patch one entry before the current one.
    pub fn undo(&mut self) -> Option<Restored<F::Patch>> {
        let current = self.current()?;
        self.go_to_index(current.checked_sub(1)?)
    }

    /// The patch one entry after the current one.
    pub fn redo(&mut self) -> Option<Restored<F::Patch>> {
        let current = self.current()?;
        self.go_to_index(current + 1)
    }

    pub fn set_pinned(&mut self, id: u64, pinned: bool) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.pinned = pinned;
            self.dirty = true;
        }
    }

    pub fn set_name(&mut self, id: u64, name: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            let name = name.trim();
            entry.name = (!name.is_empty()).then(|| name.to_owned());
            self.dirty = true;
        }
    }
}

fn source_for_start() -> Source {
    Source::User
}

fn to_json<F: PatchFormat>(patch: &F::Patch) -> Option<String> {
    serde_json::to_string(&F::to_file(patch)).ok()
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

struct Change {
    path: String,
    from: String,
    to: String,
}

/// Every value that differs between `before` and `after`, by its path.
fn collect_changes(before: &Value, after: &Value, path: &mut String, out: &mut Vec<Change>) {
    if out.len() > DIFF_LIMIT || before == after {
        return;
    }
    match (before, after) {
        (Value::Object(old), Value::Object(new)) => {
            let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
            keys.sort();
            keys.dedup();
            for key in keys {
                let length = path.len();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(key);
                collect_changes(
                    old.get(key).unwrap_or(&Value::Null),
                    new.get(key).unwrap_or(&Value::Null),
                    path,
                    out,
                );
                path.truncate(length);
            }
        }
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            for (index, (old, new)) in old.iter().zip(new).enumerate() {
                let length = path.len();
                path.push_str(&format!("[{index}]"));
                collect_changes(old, new, path, out);
                path.truncate(length);
            }
        }
        _ => out.push(Change {
            path: path.clone(),
            from: show(before),
            to: show(after),
        }),
    }
}

/// A value for a label: short numbers and words, `...` for anything bigger. Plain
/// ASCII, since the app font lacks arrows and the like.
fn show(value: &Value) -> String {
    match value {
        Value::Number(number) => number.as_f64().map_or_else(
            || number.to_string(),
            |value| {
                let text = format!("{value:.4}");
                text.trim_end_matches('0').trim_end_matches('.').to_owned()
            },
        ),
        Value::String(text) => text.clone(),
        Value::Bool(value) => value.to_string(),
        Value::Null => "-".into(),
        _ => "...".into(),
    }
}

fn label_of<F: PatchFormat>(changes: &[Change], first_from: Option<&str>) -> String {
    match changes {
        [] => "Changed".into(),
        [one] => format!(
            "{}: {} -> {}",
            F::value_name(&one.path),
            first_from.unwrap_or(&one.from),
            one.to
        ),
        many => {
            let names: Vec<String> = many
                .iter()
                .take(3)
                .map(|c| F::value_name(&c.path))
                .collect();
            let more = many.len().saturating_sub(3);
            if more == 0 {
                names.join(", ")
            } else {
                format!("{} and {more} more", names.join(", "))
            }
        }
    }
}

/// For a change too large to list, from the patch file `before` to `after`.
fn bulk_label<F: PatchFormat>(before: &str, after: &F::Patch) -> String {
    let before = F::parse(before).ok();
    let new = F::title(after);
    if !new.is_empty() && before.as_ref().map(F::title) != Some(new) {
        format!("Loaded {new}")
    } else {
        "Program replaced".into()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use crate::patches::{
        history::{History, MAX_UNPINNED, Source},
        test_patches::{LEVELS, TestPatch, TestPatches},
    };

    #[test]
    fn the_first_look_records_the_program_at_start() {
        let mut history = History::<TestPatches>::default();
        let patch = TestPatch::default();
        assert!(history.observe(&patch, "", Source::User));
        assert!(!history.observe(&patch, "", Source::User));
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].label, "Program at start");
    }

    #[test]
    fn moving_one_value_again_merges_and_keeps_the_first_value() {
        let mut history = History::<TestPatches>::default();
        let start = Instant::now();
        let base = TestPatch::default();
        let first_cutoff = base.cutoff;
        observe(&mut history, &base, Source::User, start, 100);
        let mut at = start;
        for step in 1..=5 {
            at += Duration::from_millis(30);
            let patch = with_cutoff(&base, 500.0 + step as f32 * 100.0);
            observe(&mut history, &patch, Source::User, at, 101);
        }
        assert_eq!(history.entries().len(), 2);
        let label = &history.entries()[1].label;
        assert!(label.starts_with("cutoff: "), "{label}");
        assert!(label.contains(&format!("{first_cutoff}")), "{label}");
        assert!(label.ends_with("-> 1000"), "{label}");
    }

    #[test]
    fn a_change_with_a_label_is_an_entry_of_its_own() {
        let mut history = History::<TestPatches>::default();
        let now = Instant::now();
        let base = TestPatch::default();
        observe(&mut history, &base, Source::User, now, 1);
        for (cutoff, label) in [(1.0, Some("first")), (2.0, Some("second")), (3.0, None)] {
            let patch = with_cutoff(&base, cutoff);
            history.observe_at(&patch, "", Source::User, label, now, 1);
        }
        assert_eq!(history.entries().len(), 4);
        assert_eq!(history.entries()[1].label, "first");
        assert_eq!(history.entries()[2].label, "second");
        assert_eq!(history.undo().unwrap().patch.cutoff, 2.0);
    }

    #[test]
    fn a_knob_brought_back_to_where_it_started_leaves_no_entry() {
        let mut history = History::<TestPatches>::default();
        let start = Instant::now();
        let base = TestPatch::default();
        observe(&mut history, &base, Source::User, start, 100);
        observe(
            &mut history,
            &with_cutoff(&base, 900.0),
            Source::User,
            start,
            101,
        );
        assert_eq!(history.entries().len(), 2);
        let later = start + Duration::from_millis(30);
        observe(&mut history, &base, Source::User, later, 101);
        assert_eq!(history.entries().len(), 1);
        // The next change starts a fresh entry from the program as it is.
        let again = start + Duration::from_millis(60);
        observe(
            &mut history,
            &with_cutoff(&base, 700.0),
            Source::User,
            again,
            102,
        );
        assert_eq!(history.entries().len(), 2);
        assert!(history.entries()[1].label.ends_with("-> 700"));
    }

    #[test]
    fn another_value_another_source_or_a_pause_starts_a_new_entry() {
        let start = Instant::now();
        let base = TestPatch::default();
        let moved = with_cutoff(&base, 900.0);
        let mut other = moved.clone();
        other.resonance = 0.9;

        let mut history = History::<TestPatches>::default();
        observe(&mut history, &base, Source::User, start, 1);
        observe(&mut history, &moved, Source::User, start, 1);
        observe(&mut history, &other, Source::User, start, 1);
        assert_eq!(history.entries().len(), 3, "another value");

        let mut history = History::<TestPatches>::default();
        observe(&mut history, &base, Source::User, start, 1);
        observe(&mut history, &moved, Source::User, start, 1);
        let again = with_cutoff(&base, 1200.0);
        observe(
            &mut history,
            &again,
            Source::Ai("set_params".into()),
            start,
            1,
        );
        assert_eq!(history.entries().len(), 3, "another source");

        let mut history = History::<TestPatches>::default();
        observe(&mut history, &base, Source::User, start, 1);
        observe(&mut history, &moved, Source::User, start, 1);
        observe(
            &mut history,
            &again,
            Source::User,
            start + Duration::from_secs(11),
            1,
        );
        assert_eq!(history.entries().len(), 3, "a pause");
    }

    #[test]
    fn going_back_keeps_later_entries_and_the_next_change_goes_at_the_end() {
        let start = Instant::now();
        let base = TestPatch::default();
        let mut history = History::<TestPatches>::default();
        observe(&mut history, &base, Source::User, start, 1);
        let one = with_cutoff(&base, 800.0);
        observe(&mut history, &one, Source::User, start, 1);
        let mut two = one.clone();
        two.resonance = 0.8;
        observe(&mut history, &two, Source::User, start, 1);

        let back = history.undo().expect("an earlier entry");
        let back_patch = back.patch.clone();
        assert_eq!(back_patch.cutoff, 800.0);
        assert_eq!(back_patch.resonance, base.resonance);
        assert_eq!(history.entries().len(), 3);
        assert!(
            !history.observe(&back.patch, "", Source::User),
            "going back is not a change"
        );
        assert_eq!(history.current(), Some(1));

        let redone = history.redo().expect("a later entry");
        assert_eq!(redone.patch.resonance, 0.8);
        assert_eq!(history.current(), Some(2));

        history.undo();
        history.undo();
        let mut edited = history
            .undo()
            .map_or_else(|| base.clone(), |restored| restored.patch);
        edited.cutoff = 333.0;
        assert!(history.observe(&edited, "", Source::User));
        assert_eq!(history.entries().len(), 4);
        assert_eq!(history.current(), Some(3));
    }

    #[test]
    fn replacing_the_program_is_one_entry_named_after_the_new_patch() {
        let start = Instant::now();
        let base = TestPatch::default();
        let mut history = History::<TestPatches>::default();
        observe(&mut history, &base, Source::User, start, 1);
        let loaded = TestPatch {
            levels: [0.5; LEVELS],
            ..TestPatch::default()
        };
        observe(
            &mut history,
            &loaded,
            Source::Ai("load_patch".into()),
            start,
            1,
        );
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.entries()[1].source, Source::Ai("load_patch".into()));
        assert_eq!(history.entries()[1].label, "Program replaced");
    }

    #[test]
    fn a_patch_replaced_by_one_of_another_name_is_named_after_it() {
        let start = Instant::now();
        let mut history = History::<TestPatches>::default();
        observe(&mut history, &TestPatch::default(), Source::User, start, 1);
        let mut brass = TestPatch {
            name: "Brass".into(),
            levels: [0.5; LEVELS],
            ..TestPatch::default()
        };
        observe(&mut history, &brass, Source::User, start, 1);
        assert_eq!(history.entries()[1].label, "Loaded Brass");
        // The same name again is not news.
        brass.levels = [0.7; LEVELS];
        observe(&mut history, &brass, Source::User, start, 1);
        assert_eq!(history.entries()[2].label, "Program replaced");
    }

    #[test]
    fn the_oldest_unpinned_entries_go_first_and_pinned_ones_stay() {
        let start = Instant::now();
        let base = TestPatch::default();
        let mut history = History::<TestPatches>::default();
        observe(&mut history, &base, Source::User, start, 1);
        let first = history.entries()[0].id;
        history.set_pinned(first, true);
        for step in 0..(MAX_UNPINNED + 20) {
            let mut patch = base.clone();
            patch.cutoff = 100.0 + step as f32;
            let at = start + Duration::from_secs(20 * (step as u64 + 1));
            observe(&mut history, &patch, Source::User, at, 1);
        }
        let unpinned = history
            .entries()
            .iter()
            .filter(|entry| !entry.pinned)
            .count();
        assert_eq!(unpinned, MAX_UNPINNED);
        assert_eq!(history.entries()[0].id, first);
    }

    #[test]
    fn an_entry_keeps_the_preset_name_that_was_loaded_with_it() {
        let start = Instant::now();
        let base = TestPatch::default();
        let mut history = History::<TestPatches>::default();
        history.observe_at(&base, "Deep", Source::User, None, start, 1);
        history.observe_at(
            &with_cutoff(&base, 800.0),
            "Deep",
            Source::User,
            None,
            start,
            1,
        );
        // Saved under another name: no value changes, the name does.
        history.observe_at(
            &with_cutoff(&base, 800.0),
            "Deep2",
            Source::User,
            None,
            start,
            1,
        );
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.entries()[1].loaded_name, "Deep2");
        let back = history.undo().unwrap();
        assert_eq!(back.loaded_name, "Deep");
    }

    #[test]
    fn labels_from_older_files_lose_the_glyphs_the_font_lacks() {
        let dir = tempfile::tempdir().unwrap();
        let mut history = History::<TestPatches>::load(dir.path());
        observe(
            &mut history,
            &TestPatch::default(),
            Source::User,
            Instant::now(),
            1,
        );
        history.entries[0].label = "cutoff: 1 \u{2192} 2".into();
        history.dirty = true;
        history.save();
        let again = History::<TestPatches>::load(dir.path());
        assert_eq!(again.entries()[0].label, "cutoff: 1 -> 2");
    }

    #[test]
    fn an_auditioned_patch_is_recorded_only_once_edited_or_settled_on() {
        let mut history = History::<TestPatches>::default();
        let start = TestPatch::default();
        let now = Instant::now();
        observe(&mut history, &start, Source::User, now, 0);
        let first = with_cutoff(&start, 500.0);
        let second = with_cutoff(&start, 900.0);

        for patch in [&first, &second] {
            history.audition(patch, "Bass");
            observe(&mut history, patch, Source::User, now, 1);
        }
        assert_eq!(history.entries().len(), 1);

        history.settle();
        observe(&mut history, &second, Source::User, now, 2);
        assert_eq!(history.entries().len(), 2);

        history.audition(&first, "Bass");
        observe(&mut history, &first, Source::User, now, 3);
        let edited = with_cutoff(&first, 600.0);
        observe(&mut history, &edited, Source::User, now, 4);
        assert_eq!(history.entries().len(), 4);
    }

    #[test]
    fn the_history_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let base = TestPatch::default();
        let mut history = History::<TestPatches>::load(dir.path());
        observe(&mut history, &base, Source::User, start, 1);
        observe(
            &mut history,
            &with_cutoff(&base, 700.0),
            Source::Ai("set_params".into()),
            start,
            2,
        );
        let id = history.entries()[1].id;
        history.set_name(id, "darker");
        history.save();

        let mut again = History::<TestPatches>::load(dir.path());
        assert_eq!(again.entries().len(), 2);
        assert_eq!(again.entries()[1].name.as_deref(), Some("darker"));
        assert_eq!(again.entries()[1].source, Source::Ai("set_params".into()));
        let restored = again.go_to(id).expect("entry loads");
        assert_eq!(restored.patch.cutoff, 700.0);
    }

    fn with_cutoff(patch: &TestPatch, cutoff: f32) -> TestPatch {
        let mut next = patch.clone();
        next.cutoff = cutoff;
        next
    }

    fn observe(
        history: &mut History<TestPatches>,
        patch: &TestPatch,
        source: Source,
        at: Instant,
        unix: u64,
    ) {
        history.observe_at(patch, "", source, None, at, unix);
    }
}
