//! Counts what a thread asks of the memory allocator, for tests of the audio
//! callback, which must neither allocate nor free.
//!
//! The test program makes [`CountingAllocator`] its `#[global_allocator]`, and
//! compares [`on_this_thread`] before and after the callback. Other tests of the
//! program run in threads of their own, so they do not count.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

/// How often this thread allocated or freed so far.
pub fn on_this_thread() -> usize {
    CALLS.get()
}

/// The system allocator, counting the calls of each thread.
pub struct CountingAllocator;

// SAFETY: every call goes on to the system allocator unchanged.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.set(CALLS.get() + 1);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CALLS.set(CALLS.get() + 1);
        unsafe { System.dealloc(ptr, layout) }
    }
}
