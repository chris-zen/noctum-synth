//! What the live program went through, so that any earlier state can be got back.
//!
//! The app watches the program once per frame. A change becomes an entry, and
//! changes that continue the previous one merge into it: the same values moved
//! again by the same side (you or the AI), without a pause. An entry holds the
//! whole program as it was after the change, so the one before it is how the
//! program was before. Going back to an entry deletes nothing; the next change
//! is added at the end.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use synth_prophet::rev2::{PatchFile, Program};

/// Entries kept besides the pinned ones.
pub const MAX_UNPINNED: usize = 200;
/// A change this long after the previous one starts a new entry.
const MERGE_WINDOW: Duration = Duration::from_secs(10);
/// A change of more values than this is a program being replaced.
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
    /// The program after the change, as compact patch-file JSON.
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

/// A state to go back to: the program and the preset name that went with it.
pub struct Restored {
    pub patch: Program,
    pub loaded_name: String,
}

impl Entry {
    /// The program as it was after this entry's change.
    pub fn patch(&self) -> Option<Program> {
        serde_json::from_str::<PatchFile>(&self.patch)
            .ok()?
            .into_program()
    }
}

#[derive(Serialize, Deserialize)]
struct HistoryFile {
    version: u32,
    next_id: u64,
    entries: Vec<Entry>,
}

/// What [`History::audition`] was given.
struct Auditioned {
    json: String,
    patch: Program,
    loaded_name: String,
}

pub struct History {
    entries: Vec<Entry>,
    next_id: u64,
    /// Index of the entry the program was moved back to; `None` at the end.
    cursor: Option<usize>,
    /// The program as of the last look.
    head: String,
    head_value: Option<Value>,
    last_change: Option<Instant>,
    dirty: bool,
    path: Option<PathBuf>,
    /// A patch loaded to be listened to, not recorded unless it is edited.
    auditioned: Option<Auditioned>,
}

impl Default for History {
    fn default() -> Self {
        Self::empty(None)
    }
}

impl History {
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

    /// Index of the entry the program is at.
    pub fn current(&self) -> Option<usize> {
        self.cursor
            .or_else(|| self.entries.len().checked_sub(1))
            .filter(|_| !self.entries.is_empty())
    }

    /// Notes that `patch` was loaded to be listened to, as when browsing: the
    /// next looks skip it while it stays as it was loaded. Once edited, it is
    /// recorded as loaded, then as changed. Another audition forgets it.
    pub fn audition(&mut self, patch: &Program, loaded_name: &str) {
        self.auditioned = to_json(patch).map(|json| Auditioned {
            json,
            patch: patch.clone(),
            loaded_name: loaded_name.to_owned(),
        });
        // Loading a patch over its own edits must not merge with them.
        self.last_change = None;
    }

    /// Stops listening: the program as it is now is recorded like any other.
    pub fn settle(&mut self) {
        self.auditioned = None;
    }

    /// Records the program if it differs from the last look.
    pub fn observe(&mut self, patch: &Program, loaded_name: &str, source: Source) -> bool {
        self.observe_labelled(patch, loaded_name, source, None)
    }

    /// As [`Self::observe`], with a label the client gave; such an entry never merges.
    pub fn observe_labelled(
        &mut self,
        patch: &Program,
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
        patch: &Program,
        loaded_name: &str,
        source: Source,
        label_given: Option<&str>,
        now: Instant,
        unix: u64,
    ) -> bool {
        let Some(json) = to_json(patch) else {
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
            last.label = label_of(&changes, Some(&run.first_from));
            last.at = unix;
            last.patch = json.clone();
            last.loaded_name = loaded_name.to_owned();
        } else {
            let first_from = changes
                .first()
                .map_or_else(String::new, |change| change.from.clone());
            let label = match label_given {
                Some(given) => given.to_owned(),
                None if bulk => bulk_label(&before, &value),
                None => label_of(&changes, None),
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

    /// Moves back (or forward) to the entry `id` and returns its program to load.
    pub fn go_to(&mut self, id: u64) -> Option<Restored> {
        let index = self.entries.iter().position(|entry| entry.id == id)?;
        self.go_to_index(index)
    }

    fn go_to_index(&mut self, index: usize) -> Option<Restored> {
        let entry = self.entries.get(index)?;
        let patch = entry.patch()?;
        self.head = entry.patch.clone();
        self.head_value = None;
        self.cursor = (index + 1 != self.entries.len()).then_some(index);
        self.last_change = None;
        Some(Restored {
            patch,
            loaded_name: entry.loaded_name.clone(),
        })
    }

    /// The program one entry before the current one.
    pub fn undo(&mut self) -> Option<Restored> {
        let current = self.current()?;
        self.go_to_index(current.checked_sub(1)?)
    }

    /// The program one entry after the current one.
    pub fn redo(&mut self) -> Option<Restored> {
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

fn to_json(patch: &Program) -> Option<String> {
    serde_json::to_string(&PatchFile::from(patch)).ok()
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

/// `layers.a.filter.cutoff` as `A filter.cutoff`.
fn readable(path: &str) -> String {
    match path.strip_prefix("layers.") {
        Some(rest) => match rest.split_once('.') {
            Some((layer, tail)) => format!("{} {tail}", layer.to_ascii_uppercase()),
            None => rest.to_owned(),
        },
        None => path.to_owned(),
    }
}

fn label_of(changes: &[Change], first_from: Option<&str>) -> String {
    match changes {
        [] => "Changed".into(),
        [one] => format!(
            "{}: {} -> {}",
            readable(&one.path),
            first_from.unwrap_or(&one.from),
            one.to
        ),
        many => {
            let names: Vec<String> = many.iter().take(3).map(|c| readable(&c.path)).collect();
            let more = many.len().saturating_sub(3);
            if more == 0 {
                names.join(", ")
            } else {
                format!("{} and {more} more", names.join(", "))
            }
        }
    }
}

fn bulk_label(before: &Value, after: &Value) -> String {
    let name = |value: &Value| {
        value["layers"]["a"]["name"]
            .as_str()
            .map(str::to_owned)
            .filter(|name| !name.is_empty())
    };
    match (name(before), name(after)) {
        (old, Some(new)) if old.as_deref() != Some(new.as_str()) => format!("Loaded {new}"),
        _ => "Program replaced".into(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use synth_core::sequencer::{PatternEdit, PatternName, RowSettings};
    use synth_prophet::rev2::Program;

    use crate::history::{History, MAX_UNPINNED, Source};

    fn with_cutoff(patch: &Program, cutoff: f32) -> Program {
        let mut next = patch.clone();
        next.layer_a.filter.cutoff = cutoff;
        next
    }

    fn observe(history: &mut History, patch: &Program, source: Source, at: Instant, unix: u64) {
        history.observe_at(patch, "", source, None, at, unix);
    }

    #[test]
    fn the_first_look_records_the_program_at_start() {
        let mut history = History::default();
        let patch = Program::default();
        assert!(history.observe(&patch, "", Source::User));
        assert!(!history.observe(&patch, "", Source::User));
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].label, "Program at start");
    }

    #[test]
    fn moving_one_value_again_merges_and_keeps_the_first_value() {
        let mut history = History::default();
        let start = Instant::now();
        let base = Program::default();
        let first_cutoff = base.layer_a.filter.cutoff;
        observe(&mut history, &base, Source::User, start, 100);
        let mut at = start;
        for step in 1..=5 {
            at += Duration::from_millis(30);
            let patch = with_cutoff(&base, 500.0 + step as f32 * 100.0);
            observe(&mut history, &patch, Source::User, at, 101);
        }
        assert_eq!(history.entries().len(), 2);
        let label = &history.entries()[1].label;
        assert!(label.starts_with("A filter.cutoff: "), "{label}");
        assert!(label.contains(&format!("{first_cutoff}")), "{label}");
        assert!(label.ends_with("-> 1000"), "{label}");
    }

    #[test]
    fn undo_and_redo_bring_back_the_patterns() {
        let mut history = History::default();
        let start = Instant::now();
        let empty = Program::default();
        observe(&mut history, &empty, Source::User, start, 1);
        let mut with_row = empty.clone();
        with_row
            .patterns
            .layer_b
            .selected_mut()
            .apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            });
        let later = start + Duration::from_secs(5);
        observe(&mut history, &with_row, Source::User, later, 6);
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.undo().unwrap().patch.patterns, empty.patterns);
        assert_eq!(history.redo().unwrap().patch.patterns, with_row.patterns);
    }

    #[test]
    fn a_change_with_a_label_is_an_entry_of_its_own() {
        let mut history = History::default();
        let now = Instant::now();
        let mut patch = Program::default();
        observe(&mut history, &patch, Source::User, now, 1);
        for (name, label) in [("A", Some("first")), ("B", Some("second")), ("C", None)] {
            for part in PatternName::new(name).parts() {
                let pattern = patch.patterns.layer_a.selected_mut();
                pattern.apply(PatternEdit::SetNamePart(part));
            }
            history.observe_at(&patch, "", Source::User, label, now, 1);
        }
        assert_eq!(history.entries().len(), 4);
        assert_eq!(history.entries()[1].label, "first");
        assert_eq!(history.entries()[2].label, "second");
        let undone = history.undo().unwrap().patch;
        assert_eq!(
            undone.patterns.layer_a.selected().name,
            PatternName::new("B")
        );
    }

    #[test]
    fn a_knob_brought_back_to_where_it_started_leaves_no_entry() {
        let mut history = History::default();
        let start = Instant::now();
        let base = Program::default();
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
        let base = Program::default();
        let moved = with_cutoff(&base, 900.0);
        let mut other = moved.clone();
        other.layer_a.filter.resonance = 0.9;

        let mut history = History::default();
        observe(&mut history, &base, Source::User, start, 1);
        observe(&mut history, &moved, Source::User, start, 1);
        observe(&mut history, &other, Source::User, start, 1);
        assert_eq!(history.entries().len(), 3, "another value");

        let mut history = History::default();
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

        let mut history = History::default();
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
        let base = Program::default();
        let mut history = History::default();
        observe(&mut history, &base, Source::User, start, 1);
        let one = with_cutoff(&base, 800.0);
        observe(&mut history, &one, Source::User, start, 1);
        let mut two = one.clone();
        two.layer_a.filter.resonance = 0.8;
        observe(&mut history, &two, Source::User, start, 1);

        let back = history.undo().expect("an earlier entry");
        let back_patch = back.patch.clone();
        assert_eq!(back_patch.layer_a.filter.cutoff, 800.0);
        assert_eq!(
            back_patch.layer_a.filter.resonance,
            base.layer_a.filter.resonance
        );
        assert_eq!(history.entries().len(), 3);
        assert!(
            !history.observe(&back.patch, "", Source::User),
            "going back is not a change"
        );
        assert_eq!(history.current(), Some(1));

        let redone = history.redo().expect("a later entry");
        assert_eq!(redone.patch.layer_a.filter.resonance, 0.8);
        assert_eq!(history.current(), Some(2));

        history.undo();
        history.undo();
        let mut edited = history
            .undo()
            .map_or_else(|| base.clone(), |restored| restored.patch);
        edited.layer_a.filter.cutoff = 333.0;
        assert!(history.observe(&edited, "", Source::User));
        assert_eq!(history.entries().len(), 4);
        assert_eq!(history.current(), Some(3));
    }

    #[test]
    fn replacing_the_program_is_one_entry_named_after_the_new_patch() {
        let start = Instant::now();
        let base = Program::default();
        let mut history = History::default();
        observe(&mut history, &base, Source::User, start, 1);
        let mut loaded = Program::default();
        let patch = &mut loaded.patch;
        for layer in [&mut patch.layer_a, &mut patch.layer_b] {
            layer.filter.cutoff = 300.0;
            layer.filter.resonance = 0.3;
            layer.filter.eg_attack = 0.4;
            layer.filter.eg_decay = 0.5;
            layer.filter.eg_release = 0.6;
            layer.osc_mix = 0.5;
            layer.sub_osc_level = 0.5;
            layer.noise_level = 0.2;
            layer.program_volume = 0.5;
            for (index, slot) in layer.mod_matrix.free_slots.iter_mut().enumerate() {
                slot.amount = 0.1 + index as f32 * 0.05;
            }
        }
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
    fn the_oldest_unpinned_entries_go_first_and_pinned_ones_stay() {
        let start = Instant::now();
        let base = Program::default();
        let mut history = History::default();
        observe(&mut history, &base, Source::User, start, 1);
        let first = history.entries()[0].id;
        history.set_pinned(first, true);
        for step in 0..(MAX_UNPINNED + 20) {
            let mut patch = base.clone();
            patch.layer_a.filter.cutoff = 100.0 + step as f32;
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
        let base = Program::default();
        let mut history = History::default();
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
        let mut history = History::load(dir.path());
        observe(
            &mut history,
            &Program::default(),
            Source::User,
            Instant::now(),
            1,
        );
        history.entries[0].label = "A filter.cutoff: 1 \u{2192} 2".into();
        history.dirty = true;
        history.save();
        let again = History::load(dir.path());
        assert_eq!(again.entries()[0].label, "A filter.cutoff: 1 -> 2");
    }

    #[test]
    fn an_auditioned_patch_is_recorded_only_once_edited_or_settled_on() {
        let mut history = History::default();
        let start = Program::default();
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
        let base = Program::default();
        let mut history = History::load(dir.path());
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

        let mut again = History::load(dir.path());
        assert_eq!(again.entries().len(), 2);
        assert_eq!(again.entries()[1].name.as_deref(), Some("darker"));
        assert_eq!(again.entries()[1].source, Source::Ai("set_params".into()));
        let restored = again.go_to(id).expect("entry loads");
        assert_eq!(restored.patch.layer_a.filter.cutoff, 700.0);
    }
}
