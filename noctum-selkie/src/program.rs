//! A patch with the patterns of the sequencer.

use core::ops::{Deref, DerefMut};

use noctum_core::sequencer::PatternBank;

use crate::patch::Patch;

/// A patch with its patterns, as a patch file holds them. It is for hosts with plenty of
/// memory: the engine takes the two apart.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    pub patch: Patch,
    pub patterns: PatternBank,
}

impl From<Patch> for Program {
    fn from(patch: Patch) -> Self {
        Self {
            patch,
            patterns: PatternBank::default(),
        }
    }
}

impl Deref for Program {
    type Target = Patch;

    fn deref(&self) -> &Patch {
        &self.patch
    }
}

impl DerefMut for Program {
    fn deref_mut(&mut self) -> &mut Patch {
        &mut self.patch
    }
}
