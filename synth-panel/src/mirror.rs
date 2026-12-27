//! Hands what the synth is playing from the audio task to the screen.

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicU8, Ordering},
};

/// Nobody has the slot, and there is nothing in it to read.
const EMPTY: u8 = 0;
/// One side is in the slot.
const BUSY: u8 = 1;
/// Nobody has the slot, and what is in it was not read yet.
const FULL: u8 = 2;

/// One slot that a writer and a reader take turns with, without locks: the
/// audio task fills it when something changed and the screen has read the last
/// copy. A side that finds the slot taken, or that it is not its turn, is told
/// so at once and tries again later.
pub struct Mirror<T> {
    state: AtomicU8,
    slot: UnsafeCell<Option<T>>,
}

// SAFETY: only who moved `state` to `BUSY` touches the slot, until it moves it
// on. The value is then used from another thread, which is what `Send` allows.
unsafe impl<T: Send> Sync for Mirror<T> {}

impl<T> Mirror<T> {
    pub const fn new() -> Self {
        Self {
            state: AtomicU8::new(EMPTY),
            slot: UnsafeCell::new(None),
        }
    }

    /// Calls `read` with a copy that was not read yet, if there is one.
    pub fn read(&self, read: impl FnOnce(&T)) -> bool {
        if !self.claim(FULL) {
            return false;
        }
        // SAFETY: the slot is ours until the store below.
        if let Some(value) = unsafe { &*self.slot.get() } {
            read(value);
        }
        self.state.store(EMPTY, Ordering::Release);
        true
    }

    /// Calls `fill` with the slot, which holds the last copy after the first
    /// time, if that one was read.
    pub fn write(&self, fill: impl FnOnce(&mut Option<T>)) -> bool {
        if !self.claim(EMPTY) {
            return false;
        }
        // SAFETY: the slot is ours until the store below.
        fill(unsafe { &mut *self.slot.get() });
        self.state.store(FULL, Ordering::Release);
        true
    }

    /// Takes the slot, if it is as `expected`.
    fn claim(&self, expected: u8) -> bool {
        self.state
            .compare_exchange(expected, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }
}

impl<T> Default for Mirror<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::thread;

    use crate::mirror::Mirror;

    #[test]
    fn a_copy_is_read_once_and_holds_the_slot_until_then() {
        let mirror = Mirror::new();
        assert!(!mirror.read(|_: &u8| panic!("nothing was written")));

        assert!(mirror.write(|slot| *slot = Some(1)));
        assert!(!mirror.write(|_| panic!("the first was not read")));
        assert!(mirror.read(|&value| assert_eq!(value, 1)));
        assert!(!mirror.read(|_| panic!("it was read already")));

        // The slot still holds the last copy, for the writer to change.
        assert!(mirror.write(|slot| assert_eq!(*slot, Some(1))));
    }

    #[test]
    fn a_slot_in_use_is_refused() {
        let mirror = Mirror::new();
        assert!(mirror.write(|slot| {
            assert!(!mirror.write(|_| panic!("two writers in the slot")));
            assert!(!mirror.read(|_| panic!("a reader while it is written")));
            *slot = Some(1);
        }));
        assert!(mirror.read(|_| {
            assert!(!mirror.read(|_| panic!("two readers in the slot")));
            assert!(!mirror.write(|_| panic!("a writer while it is read")));
        }));
    }

    #[test]
    fn several_threads_never_share_the_slot() {
        const COPIES: u32 = 20_000;
        let mirror = Mirror::new();
        thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let mut written = 0;
                    while written < COPIES {
                        // Both halves are the same, unless two were at it.
                        written += u32::from(mirror.write(|slot| *slot = Some([written; 16])));
                    }
                });
                scope.spawn(|| {
                    let (mut read, mut torn) = (0, false);
                    while read < COPIES {
                        read += u32::from(mirror.read(|copy| {
                            torn |= copy.iter().any(|&number| number != copy[0]);
                        }));
                    }
                    assert!(!torn);
                });
            }
        });
    }
}
