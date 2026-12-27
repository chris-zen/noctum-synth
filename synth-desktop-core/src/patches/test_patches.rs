//! A small patch format for the tests of this module.

use serde::{Deserialize, Serialize};

use crate::patches::PatchFormat;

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
