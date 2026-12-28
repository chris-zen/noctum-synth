//! What the tests of the patch modules share: a small patch format, a player
//! that notes what it is asked and a deck with a patch in its library.

use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::{
    library::{LibraryPath, ui::BrowserSettings},
    patches::{PatchFormat, PatchPlayer, deck::PatchDeck, history::History, store::PatchStore},
};

/// More values than a change can move and still be listed.
pub const LEVELS: usize = 30;

#[derive(Clone, Serialize, Deserialize)]
pub struct TestPatch {
    pub name: String,
    pub cutoff: f32,
    pub resonance: f32,
    pub levels: [f32; LEVELS],
}

impl Default for TestPatch {
    fn default() -> Self {
        Self {
            name: String::new(),
            cutoff: 2000.0,
            resonance: 0.0,
            levels: [0.0; LEVELS],
        }
    }
}

/// A patch that is its own file.
pub enum TestPatches {}

impl PatchFormat for TestPatches {
    type Patch = TestPatch;
    type File = TestPatch;

    const EXTENSION: &'static str = "test";
    const SCHEMA_VERSION: u8 = 1;

    fn to_file(patch: &TestPatch) -> TestPatch {
        patch.clone()
    }

    fn from_file(file: TestPatch) -> Option<TestPatch> {
        Some(file)
    }

    fn title(patch: &TestPatch) -> &str {
        &patch.name
    }

    fn value_name(path: &str) -> String {
        path.to_owned()
    }
}

/// Notes what the deck asks of it.
pub(crate) struct Recorder {
    pub view: u8,
    pub calls: Vec<String>,
}

impl Recorder {
    pub fn new(view: u8) -> Self {
        Self {
            view,
            calls: Vec::new(),
        }
    }
}

impl PatchPlayer<TestPatch> for Recorder {
    type View = u8;

    fn view(&self) -> u8 {
        self.view
    }

    fn play(&mut self, patch: &TestPatch) {
        self.calls.push(format!("play {}", patch.cutoff));
    }

    fn send(&mut self, patch: &TestPatch) {
        self.calls.push(format!("send {}", patch.cutoff));
    }

    fn restore(&mut self, from: &TestPatch, to: &TestPatch) {
        self.calls
            .push(format!("restore {} to {}", from.cutoff, to.cutoff));
    }

    fn revert(&mut self, patch: &TestPatch, view: u8) {
        self.calls
            .push(format!("revert {} view {view}", patch.cutoff));
    }

    fn preview_note(&mut self, on: bool) {
        self.calls.push(format!("preview {on}"));
    }

    fn muted(&self) -> bool {
        false
    }
}

/// A deck on the default patch, with a brighter one in its library.
pub(crate) fn deck() -> (TempDir, PatchDeck<TestPatches, u8>) {
    let root = tempfile::tempdir().unwrap();
    let mut store = PatchStore::open(root.path(), |_, _| {});
    let bright = TestPatch {
        cutoff: 900.0,
        ..TestPatch::default()
    };
    store
        .write_patch(&LibraryPath::parse("Bright").unwrap(), &bright)
        .unwrap();
    let deck = PatchDeck::new(
        store,
        History::default(),
        BrowserSettings::default(),
        TestPatch::default(),
    );
    (root, deck)
}
