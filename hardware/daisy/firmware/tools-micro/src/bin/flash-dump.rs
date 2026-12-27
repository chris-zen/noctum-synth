//! Copies the whole QSPI flash to the start of the SDRAM, with its CRC-32 behind
//! it, and ends, so that the debug probe can read it from there: `make
//! flash-dump`. It writes nothing to the flash, not even its status register.
#![no_std]
#![no_main]

use {defmt_rtt as _, panic_probe as _};

use embassy_daisy::{
    Board,
    qspi::{JEDEC_ID, QspiFlash, SIZE_BYTES},
};
use tools_micro::bank_crc32;

#[cortex_m_rt::entry]
fn main() -> ! {
    let mut core = cortex_m::Peripherals::take().expect("Cortex-M peripherals already initialized");
    core.SCB.disable_dcache(&mut core.CPUID);
    core.SCB.enable_icache();

    let parts = Board::take().expect("Daisy board already initialized");
    let mut flash = QspiFlash::new(parts.qspi);
    flash.wake();
    assert_eq!(flash.jedec_id(), JEDEC_ID);
    let mut sdram = parts
        .sdram
        .init(&mut core.MPU, &mut core.SCB, &mut core.CPUID)
        .expect("SDRAM data/address-line test failed");
    let words = sdram
        .allocate_f32(SIZE_BYTES as usize / size_of::<f32>() + 1)
        .expect("SDRAM allocation failed");
    // SAFETY: any bytes are floats and the other way round.
    let (_, bytes, _) = unsafe { words.align_to_mut::<u8>() };
    let (copy, crc) = bytes.split_at_mut(SIZE_BYTES as usize);
    flash.read(0, copy).expect("flash read failed");
    crc.copy_from_slice(&bank_crc32(copy).to_le_bytes());
    // The probe reads past the data cache.
    core.SCB.clean_dcache_by_slice(bytes);
    defmt::info!("flash copied to {:#x}", bytes.as_ptr() as usize);
    cortex_m::asm::delay(100_000_000);
    loop {
        // SAFETY: `SYS_EXIT` with `ADP_Stopped_ApplicationExit`; the debug probe's
        // runner takes the call.
        unsafe { core::arch::asm!("bkpt 0xab", in("r0") 0x18, in("r1") 0x20026) };
    }
}
