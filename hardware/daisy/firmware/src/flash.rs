//! The QSPI flash chip: what is where in it, and what a store needs of it.
//!
//! [`REGIONS`] is the one list of who has which part. The build fails if two of
//! them overlap.

use crate::program::store;

/// The flash as a store sees it: NOR, so that programming only clears bits and
/// erasing sets those of a whole sector.
pub trait ProgramFlash {
    type Error;

    fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), Self::Error>;
    fn erase_sector(&mut self, address: u32) -> Result<(), Self::Error>;
    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error>;
}

#[cfg(target_arch = "arm")]
impl ProgramFlash for embassy_daisy::qspi::QspiFlash {
    type Error = embassy_daisy::qspi::FlashError;

    fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        embassy_daisy::qspi::QspiFlash::read(self, address, output)
    }

    fn erase_sector(&mut self, address: u32) -> Result<(), Self::Error> {
        embassy_daisy::qspi::QspiFlash::erase_sector(self, address)
    }

    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error> {
        embassy_daisy::qspi::QspiFlash::program(self, address, data)
    }
}

pub const SIZE_BYTES: u32 = 8 * 1024 * 1024;
pub const SECTOR_SIZE: usize = 4096;
pub const PAGE_SIZE: usize = 256;

/// The image that the bootloader copies to RAM and starts.
pub const IMAGE_ADDRESS: u32 = 0x0004_0000;
/// Where a bootloader install keeps the code that runs from D2 SRAM, between
/// the program storage and the factory bank.
pub const D2_IMAGE_ADDRESS: u32 = 0x0050_0000;
const D2_IMAGE_CAPACITY: u32 = 256 * 1024;
/// The patches of the Chimera firmware (`crate::chimera::storage`).
pub const CHIMERA_ADDRESS: u32 = 0x0054_0000;
pub const CHIMERA_SECTORS: usize = 144;
/// The Rev2 factory programs for the benchmarks, written by
/// `factory-banks-flash` (`tools-micro`).
pub const FACTORY_BANK_ADDRESS: u32 = SIZE_BYTES - FACTORY_BANK_SECTORS * SECTOR_SIZE as u32;
const FACTORY_BANK_SECTORS: u32 = FACTORY_BANK_SIZE.div_ceil(SECTOR_SIZE as u32);
const FACTORY_BANK_SIZE: u32 = 512 * 2346;

/// A part of the flash, from `start` up to but not including `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub start: u32,
    pub end: u32,
}

impl Region {
    /// Whether all of the `length` bytes from `address` are in it.
    pub const fn contains(&self, address: u32, length: usize) -> bool {
        address >= self.start && address <= self.end && length <= (self.end - address) as usize
    }
}

pub const CHIMERA_REGION: Region = Region {
    start: CHIMERA_ADDRESS,
    end: CHIMERA_ADDRESS + (CHIMERA_SECTORS * SECTOR_SIZE) as u32,
};

/// Every part that is used, in order.
pub const REGIONS: [(&str, Region); 6] = [
    (
        "bootloader",
        Region {
            start: 0,
            end: IMAGE_ADDRESS,
        },
    ),
    (
        "firmware image",
        Region {
            start: IMAGE_ADDRESS,
            end: store::CATALOG_A_ADDRESS,
        },
    ),
    (
        "Rev2 programs",
        Region {
            start: store::CATALOG_A_ADDRESS,
            end: store::STORAGE_END,
        },
    ),
    (
        "D2 code",
        Region {
            start: D2_IMAGE_ADDRESS,
            end: D2_IMAGE_ADDRESS + D2_IMAGE_CAPACITY,
        },
    ),
    ("Chimera patches", CHIMERA_REGION),
    (
        "Rev2 factory bank",
        Region {
            start: FACTORY_BANK_ADDRESS,
            end: SIZE_BYTES,
        },
    ),
];

const _: () = {
    let mut index = 0;
    let mut free_from = 0;
    while index < REGIONS.len() {
        let region = REGIONS[index].1;
        assert!(region.start >= free_from, "two regions overlap");
        assert!(region.end > region.start);
        assert!(region.start.is_multiple_of(SECTOR_SIZE as u32));
        free_from = region.end;
        index += 1;
    }
    assert!(free_from == SIZE_BYTES);
};

#[cfg(target_arch = "arm")]
const _: () = {
    use embassy_daisy::qspi;
    assert!(IMAGE_ADDRESS == qspi::BOOTLOADER_RESERVED_BYTES);
    assert!(store::CATALOG_A_ADDRESS == qspi::APPLICATION_RESERVED_END);
    assert!(SECTOR_SIZE as u32 == qspi::SECTOR_SIZE);
    assert!(PAGE_SIZE == qspi::PAGE_SIZE);
    assert!(SIZE_BYTES == qspi::SIZE_BYTES);
};

/// The CRC-32 of zlib.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.finish()
}

/// [`crc32`] over more than one piece.
pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32 {
    pub const fn new() -> Self {
        Self(!0)
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |crc, &byte| {
            (0..8).fold(crc ^ u32::from(byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1))
            })
        });
    }

    pub const fn finish(self) -> u32 {
        !self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_is_that_of_zlib() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn a_region_contains_only_what_lies_fully_in_it() {
        let Region { start, end } = CHIMERA_REGION;
        assert!(CHIMERA_REGION.contains(start, SECTOR_SIZE));
        assert!(CHIMERA_REGION.contains(end - 1, 1));
        assert!(!CHIMERA_REGION.contains(start - 1, 2));
        assert!(!CHIMERA_REGION.contains(end - 1, 2));
        assert!(!CHIMERA_REGION.contains(end, 1));
        assert!(!CHIMERA_REGION.contains(u32::MAX, 1));
        assert!(!CHIMERA_REGION.contains(start, usize::MAX));
    }

    /// The regions of the Rev2 firmware are those that its tools write to.
    #[test]
    fn the_map_is_that_of_the_linker_script_and_the_tools() {
        assert_eq!(FACTORY_BANK_ADDRESS, tools_micro::BANK_ADDRESS);
        assert_eq!(FACTORY_BANK_SIZE as usize, tools_micro::BANK_SIZE);
        let script = include_str!("../memory-bootloader-sram.x");
        let d2 = script
            .lines()
            .find(|line| line.trim_start().starts_with("D2_CODE"))
            .unwrap();
        assert!(d2.ends_with("LENGTH = 256K"), "{d2}");
        let makefile = include_str!("../../Makefile");
        for address in [IMAGE_ADDRESS, D2_IMAGE_ADDRESS] {
            assert!(makefile.contains(&std::format!("-s {:#010x}", 0x9000_0000 + address)));
        }
        assert_eq!(makefile.matches("dfu-util -a 0 -s").count(), 2);
    }
}
