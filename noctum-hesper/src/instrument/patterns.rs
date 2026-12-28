//! The sequencer patterns of a program, which live apart from its [`Patch`].
//!
//! They are large, so a small device keeps them outside its fast memory and
//! never copies them: the host fills a [`ProgramPatterns`], hands it to
//! [`change_program_with_patterns`], and gets the previous one back from
//! [`take_used_patterns`] once nothing plays it any more.
//!
//! [`Patch`]: crate::instrument::Patch
//! [`change_program_with_patterns`]: crate::instrument::SynthEngineWithMemory::change_program_with_patterns
//! [`take_used_patterns`]: crate::instrument::SynthEngineWithMemory::take_used_patterns

use core::{mem::MaybeUninit, ptr::addr_of_mut};

use noctum_core::sequencer::{KeyEvent, PatternBank};

use crate::instrument::LayerId;

/// A key played on a layer that records, for the host's
/// [`PatternRecorder`](noctum_core::sequencer::PatternRecorder).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedKey {
    pub layer: LayerId,
    pub key: KeyEvent,
}

/// The patterns of each layer, which plays its selected one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProgramPatterns {
    pub layer_a: PatternBank,
    pub layer_b: PatternBank,
}

impl ProgramPatterns {
    /// Makes empty patterns where they stay, without a copy on the stack.
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let this = slot.as_mut_ptr();
        // SAFETY: the pointers are to the fields of `slot`, and both are
        // written before the reference is made.
        unsafe {
            for bank in [addr_of_mut!((*this).layer_a), addr_of_mut!((*this).layer_b)] {
                PatternBank::init_in_place(&mut *bank.cast());
            }
            slot.assume_init_mut()
        }
    }

    pub fn layer(&self, layer: LayerId) -> &PatternBank {
        match layer {
            LayerId::A => &self.layer_a,
            LayerId::B => &self.layer_b,
        }
    }

    pub fn layer_mut(&mut self, layer: LayerId) -> &mut PatternBank {
        match layer {
            LayerId::A => &mut self.layer_a,
            LayerId::B => &mut self.layer_b,
        }
    }

    /// Moves layer A's patterns to `layer` and leaves the other layer without
    /// any.
    pub(crate) fn keep_layer_a_as(&mut self, layer: LayerId) {
        let other = match layer {
            LayerId::A => &mut self.layer_b,
            LayerId::B => {
                core::mem::swap(&mut self.layer_a, &mut self.layer_b);
                &mut self.layer_a
            }
        };
        other.clear();
    }

    /// Whether neither layer has anything in its patterns.
    pub fn is_empty(&self) -> bool {
        self.layer_a.is_empty() && self.layer_b.is_empty()
    }

    /// Makes room for all that edits can add, so that the engine never
    /// allocates memory for them.
    pub fn reserve(&mut self) {
        self.layer_a.reserve();
        self.layer_b.reserve();
    }

    /// Brings every value into range, for patterns from outside.
    pub fn validate(&mut self) {
        self.layer_a.validate();
        self.layer_b.validate();
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::{PatternEdit, RowSettings};

    use super::*;

    #[test]
    fn patterns_made_in_place_are_empty() {
        let mut slot = MaybeUninit::uninit();
        ProgramPatterns::init_in_place(&mut slot);
        // SAFETY: it was made in place above.
        let mut patterns = unsafe { slot.assume_init() };
        assert_eq!(patterns, ProgramPatterns::default());
        assert!(patterns.is_empty());
        patterns
            .layer_mut(LayerId::B)
            .selected_mut()
            .apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            });
        assert!(!patterns.is_empty());
        assert!(patterns.layer(LayerId::A).is_empty());
    }
}
