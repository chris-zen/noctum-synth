/* Official Daisy bootloader BOOT_SRAM-compatible execution layout. */
MEMORY
{
    /* AXI SRAM. The bootloader copies an image of at most 480 KiB here and keeps
       the final 32 KiB; the debug probe can load all 512 KiB, which is where the
       D2 code travels (see the assertion below). */
    FLASH  (RX)  : ORIGIN = 0x24000000, LENGTH = 512K
    ITCM   (RWX) : ORIGIN = 0x00000000, LENGTH = 64K
    RAM    (RWX) : ORIGIN = 0x20000000, LENGTH = 128K
    /* D2 SRAM: the first 32 KiB are uncached, for DMA buffers; the rest holds
       peripheral code. `embassy-daisy` sets up the matching MPU regions. */
    RAM_D2 (RWX) : ORIGIN = 0x30000000, LENGTH = 32K
    D2_CODE (RX) : ORIGIN = 0x30008000, LENGTH = 256K
}

SECTIONS
{
    .sram1_bss (NOLOAD) : ALIGN(32)
    {
        . = ALIGN(32);
        __sram1_bss_start__ = .;
        *(.sram1_bss)
        *(.sram1_bss.*)
        . = ALIGN(32);
        __sram1_bss_end__ = .;
    } > RAM_D2
}

/* The code with an audio deadline runs from ITCM, the fastest memory and not
   subject to cache misses. It is part of the loaded image and `__pre_init`
   (src/start_up.rs) copies it. A function gets here by being marked
   `#[audio_rate]` or `#[control_rate]` in its source (the `synth-placement`
   crate), so renaming or moving it changes nothing here. The link fails if the
   64 KiB overflow. */
SECTIONS
{
    /* Nothing at address zero. */
    .itcm 0x00000020 : ALIGN(8)
    {
        __sitcm = .;
        *(.itcm .itcm.*)
        *(.text.audio_rate.*)
        *(.text.control_rate.*)
        /* Third-party code the above calls, which cannot be marked. */
        *(.text.*micromath*)
        *(.text.*compiler_builtins3mem*)
        *(.text.__aeabi_mem* .text.memcpy .text.memset .text.memmove .text.memcmp)
        . = ALIGN(8);
        __eitcm = .;
    } > ITCM AT> FLASH
    __siitcm = LOADADDR(.itcm);
} INSERT AFTER .rodata;

/* Code that does not run in the audio deadline: the screen, SysEx and program
   storage. It runs from D2 SRAM. It is loaded after the image proper, so that a
   bootloader install can leave it out: the debug probe loads it into AXI SRAM
   and `__pre_init` copies it (the probe cannot write D2 right after a reset,
   when D2's clocks are off), and the bootloader path keeps it in QSPI flash,
   from where `memory::load_d2` reads it. */
SECTIONS
{
    .d2 : ALIGN(32)
    {
        __sd2 = .;
        LONG(0x3244324E) /* "N2D2": the section is present */
        *(.d2 .d2.*)
        /* Screen. `synth_panel` is what the panels of all instruments share. Its
           `status` and `mirror` are not here, nor are the ones of
           `synth_prophet_rev2_panel::ui`: the audio task calls them. */
        *(.text.*synth_panel4draw* .text.*synth_panel..draw..*)
        *(.text.*synth_panel7widgets* .text.*synth_panel..widgets..*)
        *(.text.*synth_panel3nav* .text.*synth_panel..nav..*)
        *(.text.*synth_panel5views* .text.*synth_panel..views..*)
        *(.text.*synth_prophet_rev2_panel2ui3nav* .text.*synth_prophet_rev2_panel..ui..nav..*)
        *(.text.*synth_prophet_rev2_panel2ui5views* .text.*synth_prophet_rev2_panel..ui..views..*)
        *(.text.*synth_chimera_panel8drawings* .text.*synth_chimera_panel..drawings..* .text.*synth_chimera_panel5graph* .text.*synth_chimera_panel..graph..* .text.*synth_chimera_panel5knobs* .text.*synth_chimera_panel..knobs..* .text.*synth_chimera_panel6matrix* .text.*synth_chimera_panel..matrix..* .text.*synth_chimera_panel5pages* .text.*synth_chimera_panel..pages..* .text.*synth_chimera_panel5panel* .text.*synth_chimera_panel..panel..* .text.*synth_chimera_panel8programs* .text.*synth_chimera_panel..programs..* .text.*synth_chimera_panel2ui* .text.*synth_chimera_panel..ui..*)
        *(.text.*noctum_micro2ui7display* .text.*noctum_micro..ui..display*)
        *(.text.*u8g2_fonts*)
        *(.text.*embedded_graphics*)
        *(.text.*lcd_async*)
        /* Program storage and SysEx. */
        *(.text.*noctum_micro7program* .text.*noctum_micro..program*)
        *(.text.*synth_prophet10prophet_084midi*)
        *(.text.*synth_prophet4rev24midi*)
        *(.text.*synth_prophet4rev213patch_storage*)
        . = ALIGN(4);
        __ed2 = .;
    } > D2_CODE AT> FLASH
    __sid2 = LOADADDR(.d2);
    /* Not after `.data`: the runtime's `__edata` follows it, and would move to
       the end of D2. */
} INSERT AFTER .gnu.sgstubs;

ASSERT(LOADADDR(.data) + SIZEOF(.data) <= 0x24000000 + 480K,
       "the image without the D2 code must fit the bootloader's 480 KiB")

ASSERT(DEFINED(__noctum_pre_init),
       "nothing copies the ITCM and D2 code: this binary needs src/start_up.rs, from the noctum_micro library or as a module")
