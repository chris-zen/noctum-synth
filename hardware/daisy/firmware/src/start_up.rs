//! What runs before `main`: copying the code that runs from ITCM and D2 SRAM.
//!
//! The library links it. A binary that does not use the library includes this
//! file as a module of its own, or the link fails.

/// Length and CRC-32 of `.d2`, written by `seal-image` into an image for the
/// bootloader. The first two words are how the tool finds them. Zero in the ELF
/// that the debug probe loads, whose `.d2` `__pre_init` has copied already.
#[used]
pub(crate) static D2_SEAL: [u32; 4] = [0x6D75_746E, 0x3264_6C73, 0, 0];

// Copies the audio code to ITCM and the peripheral code to D2 SRAM, whose
// clocks it has to turn on first. Runs before `.data` and `.bss` are set up and
// before any other code of ours, so nothing can call into either while it is
// still empty. A sealed image has no D2 code to copy: `load_d2` reads it.
core::arch::global_asm!(
    ".section .text.__pre_init",
    ".global __pre_init",
    ".type __pre_init, %function",
    ".thumb_func",
    // The linker script asks for this name: without it, the empty default
    // `__pre_init` would be linked and the code never copied.
    ".global __noctum_pre_init",
    ".thumb_func",
    "__noctum_pre_init:",
    "__pre_init:",
    // RCC_AHB2ENR: SRAM1, SRAM2 and SRAM3, read back to let the clock start.
    "ldr r0, =0x580244DC",
    "ldr r1, [r0]",
    "orr r1, r1, #0xE0000000",
    "str r1, [r0]",
    "ldr r1, [r0]",
    "dsb",
    // RCC_CR, D2CKRDY: writes before D2 is awake are lost, or fault.
    "ldr r0, =0x58024400",
    "5:",
    "ldr r1, [r0]",
    "tst r1, #0x8000",
    "beq 5b",
    "ldr r0, =__sitcm",
    "ldr r1, =__eitcm",
    "ldr r2, =__siitcm",
    "1:",
    "cmp r0, r1",
    "bhs 2f",
    "ldr r3, [r2], #4",
    "str r3, [r0], #4",
    "b 1b",
    "2:",
    "ldr r0, ={seal}",
    "ldr r0, [r0, #8]",
    "cmp r0, #0",
    "bne 4f",
    "ldr r0, =__sd2",
    "ldr r1, =__ed2",
    "ldr r2, =__sid2",
    "3:",
    "cmp r0, r1",
    "bhs 4f",
    "ldr r3, [r2], #4",
    "str r3, [r0], #4",
    "b 3b",
    "4:",
    "dsb",
    // ICIALLU: the bootloader may have left the instruction cache on.
    "ldr r0, =0xE000EF50",
    "movs r1, #0",
    "str r1, [r0]",
    "dsb",
    "isb",
    "bx lr",
    seal = sym D2_SEAL,
);
