//! Main-stack high-water mark (thread mode and every interrupt share the MSP).
//!
//! `paint` fills the unused stack with a pattern at boot; `peak_bytes` finds the
//! deepest word that no longer holds it. With flip-link the stack sits at the
//! bottom of DTCM, below `.bss`, and its size is whatever static RAM leaves over.

use core::ptr::{addr_of, read_volatile, write_volatile};

const PAINT: u32 = 0xa5a5_a5a5;
/// Words just below the live stack pointer are left alone while painting.
const PAINT_GUARD_BYTES: usize = 256;

unsafe extern "C" {
    static _stack_start: u32;
    static _stack_end: u32;
}

/// DTCM origin: under flip-link the stack starts here and grows toward it.
const RAM_ORIGIN: usize = 0x2000_0000;

fn bounds() -> (usize, usize) {
    // Linker symbols: only their addresses are used.
    let (end, start) = (
        addr_of!(_stack_end) as usize,
        addr_of!(_stack_start) as usize,
    );
    // flip-link moves static RAM above the stack, leaving `_stack_end` past it.
    (if end < start { end } else { RAM_ORIGIN }, start)
}

/// Stack size in bytes: from the end of static RAM to the top of the stack.
pub fn size_bytes() -> usize {
    let (bottom, top) = bounds();
    top - bottom
}

/// Paints every stack word below the current stack pointer.
pub fn paint() {
    let (bottom, _) = bounds();
    let limit = (cortex_m::register::msp::read() as usize).saturating_sub(PAINT_GUARD_BYTES) & !3;
    let mut address = (bottom + 3) & !3;
    while address < limit {
        // SAFETY: the region lies between the stack limit and the live stack
        // pointer minus a guard, so no live object occupies it.
        unsafe { write_volatile(address as *mut u32, PAINT) };
        address += 4;
    }
}

/// Deepest stack use since `paint`, in bytes from the top.
pub fn peak_bytes() -> usize {
    let (bottom, top) = bounds();
    let mut address = (bottom + 3) & !3;
    // SAFETY: reads stay inside the stack region; words are plain u32 values.
    while address < top && unsafe { read_volatile(address as *const u32) } == PAINT {
        address += 4;
    }
    top - address
}
