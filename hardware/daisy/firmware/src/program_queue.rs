//! Programs on their way to the audio task, with the pattern memory they need.

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::{Channel, TrySendError};

use noctum_hesper::instrument::{Patch, ProgramPatterns, StoredProgram};

pub const PROGRAM_QUEUE_CAPACITY: usize = 2;
/// Enough for a full queue, a program that waits for the fade-out, and the two
/// that the engine has while it changes from one to the other.
pub const PROGRAM_PATTERNS: usize = PROGRAM_QUEUE_CAPACITY + 3;

/// A program ready for the engine.
pub struct NextProgram {
    pub patch: Patch,
    pub patterns: &'static mut ProgramPatterns,
}

/// The queue to the audio task. A program's sequences become patterns when it
/// is sent, so that the audio task has only a pointer to take.
pub struct ProgramQueue {
    next: Channel<CriticalSectionRawMutex, NextProgram, PROGRAM_QUEUE_CAPACITY>,
    unused: Channel<CriticalSectionRawMutex, &'static mut ProgramPatterns, PROGRAM_PATTERNS>,
}

impl ProgramQueue {
    pub const fn new() -> Self {
        Self {
            next: Channel::new(),
            unused: Channel::new(),
        }
    }

    /// Returns whether there was room for the program.
    pub fn send_stored(&self, program: StoredProgram) -> bool {
        if self.next.is_full() {
            return false;
        }
        let Some(patterns) = self.take_patterns() else {
            return false;
        };
        program.write_patterns(patterns);
        self.send(NextProgram {
            patch: program.patch,
            patterns,
        })
    }

    /// Queues a program whose patterns are from [`Self::take_patterns`], and
    /// returns whether there was room.
    pub fn send(&self, program: NextProgram) -> bool {
        match self.next.try_send(program) {
            Ok(()) => true,
            Err(TrySendError::Full(program)) => {
                self.give_back(program.patterns);
                false
            }
        }
    }

    pub fn try_receive(&self) -> Option<NextProgram> {
        self.next.try_receive().ok()
    }

    pub fn free_capacity(&self) -> usize {
        self.next.free_capacity()
    }

    /// Pattern memory that no program uses. It has the patterns of an earlier
    /// one.
    pub fn take_patterns(&self) -> Option<&'static mut ProgramPatterns> {
        self.unused.try_receive().ok()
    }

    /// Adds pattern memory, or returns what [`Self::take_patterns`] gave.
    pub fn give_back(&self, patterns: &'static mut ProgramPatterns) {
        let _ = self.unused.try_send(patterns);
    }
}

impl Default for ProgramQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::boxed::Box;

    use super::*;

    #[test]
    fn a_full_queue_returns_the_program_and_keeps_all_pattern_memory() {
        let queue = ProgramQueue::new();
        assert!(!queue.send_stored(StoredProgram::default()));
        for _ in 0..PROGRAM_PATTERNS {
            queue.give_back(Box::leak(Box::default()));
        }
        for _ in 0..PROGRAM_QUEUE_CAPACITY {
            assert!(queue.send_stored(StoredProgram::default()));
        }
        assert!(!queue.send_stored(StoredProgram::default()));
        while let Some(program) = queue.try_receive() {
            queue.give_back(program.patterns);
        }
        let patterns = core::iter::from_fn(|| queue.take_patterns()).count();
        assert_eq!(patterns, PROGRAM_PATTERNS);
    }
}
