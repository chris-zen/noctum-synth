//! Code that runs outside the image the bootloader copies to AXI SRAM, and how
//! it gets there. The sections are in `memory-bootloader-sram.x`.

use core::ptr::{addr_of, addr_of_mut, read_volatile};

use cortex_m::peripheral::SCB;
use embassy_daisy::qspi::QspiFlash;

use crate::{program::store::D2_IMAGE_ADDRESS, start_up::D2_SEAL};

unsafe extern "C" {
    static mut __sd2: u32;
    static __ed2: u32;
}

/// First word of the `.d2` section.
const D2_MAGIC: u32 = 0x3244_324E;

/// Makes sure the peripheral code is in D2 SRAM, reading it from QSPI flash
/// if this image was installed through the bootloader. Call it before anything
/// that may be in `.d2`.
pub fn load_d2(qspi: &mut QspiFlash, scb: &mut SCB) -> Result<(), &'static str> {
    let start = addr_of_mut!(__sd2);
    let capacity = addr_of!(__ed2) as usize - start as usize;
    // SAFETY: a static, read volatile because `seal-image` changes it in the
    // binary after the compiler has seen its value.
    let [_, _, length, crc] = unsafe { read_volatile(addr_of!(D2_SEAL)) };
    if length != 0 {
        if length as usize != capacity {
            return Err("sealed image and D2 code are from different builds");
        }
        // SAFETY: `.d2` is `capacity` bytes that nothing else refers to as data,
        // and none of its code runs before this function returns.
        let code = unsafe { core::slice::from_raw_parts_mut(start.cast::<u8>(), capacity) };
        if crc32(code) != crc {
            qspi.read(D2_IMAGE_ADDRESS, code)
                .map_err(|_| "cannot read the D2 code from QSPI")?;
            if crc32(code) != crc {
                return Err("the D2 code in QSPI does not match this image; flash both files");
            }
            scb.clean_dcache_by_address(start as usize, capacity);
            scb.invalidate_icache();
            cortex_m::asm::dsb();
            cortex_m::asm::isb();
            defmt::info!("read {=usize} bytes of D2 code from QSPI", capacity);
        }
    }
    // SAFETY: inside `.d2`, which starts with the magic word.
    if unsafe { read_volatile(start) } != D2_MAGIC {
        return Err("the D2 code is missing");
    }
    Ok(())
}

/// The CRC-32 of zlib, here because the other one is part of what gets loaded.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1))
        })
    })
}
