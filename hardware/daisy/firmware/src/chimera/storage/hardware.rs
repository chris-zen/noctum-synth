//! What the store writes to on the board.
//!
//! The firmware may read the owner's flash. It is built to write to it only
//! with the feature `chimera-storage-write`; `check-layout` makes sure that no
//! other build has the code for it. The self-test never does: its store is in
//! SDRAM, as slow as the chip at its slowest.

use embassy_daisy::qspi::{FlashError, JEDEC_ID, QspiFlash, QspiFlashResources};

#[cfg(not(feature = "chimera-self-test"))]
use crate::flash::CHIMERA_REGION;
use crate::{chimera::storage::fence::Fenced, flash::ProgramFlash};

#[cfg(feature = "chimera-self-test")]
type Memory = simulated::SimulatedFlash;
#[cfg(all(feature = "chimera-storage-write", not(feature = "chimera-self-test")))]
type Memory = WritableFlash;
#[cfg(not(any(feature = "chimera-storage-write", feature = "chimera-self-test")))]
type Memory = ReadOnlyFlash;

pub type StoreFlash = Fenced<Memory>;

/// Whether user patches can be stored, as far as the build is concerned.
pub const CAN_WRITE: bool = cfg!(any(
    feature = "chimera-storage-write",
    feature = "chimera-self-test"
));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareError {
    /// This build may not write to the flash.
    ReadOnly,
    Chip(FlashError),
}

/// Wakes the flash chip without writing anything, not even its status register.
pub fn wake(resources: QspiFlashResources) -> Option<QspiFlash> {
    let mut chip = QspiFlash::new(resources);
    chip.wake();
    let id = chip.jedec_id();
    if id != JEDEC_ID {
        defmt::error!("unexpected flash chip {=[u8]:02x}", id);
        return None;
    }
    Some(chip)
}

#[cfg(all(feature = "chimera-storage-write", not(feature = "chimera-self-test")))]
pub fn store_flash(chip: QspiFlash) -> StoreFlash {
    let memory = WritableFlash {
        chip,
        is_unlocked: false,
    };
    Fenced::new(memory, CHIMERA_REGION)
}

#[cfg(not(any(feature = "chimera-storage-write", feature = "chimera-self-test")))]
pub fn store_flash(chip: QspiFlash) -> StoreFlash {
    Fenced::new(ReadOnlyFlash(chip), CHIMERA_REGION)
}

#[cfg(feature = "chimera-self-test")]
pub use simulated::store_flash;

/// The chip without the means to change it.
pub struct ReadOnlyFlash(QspiFlash);

impl ProgramFlash for ReadOnlyFlash {
    type Error = HardwareError;

    fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), HardwareError> {
        self.0.read(address, output).map_err(HardwareError::Chip)
    }

    fn erase_sector(&mut self, _address: u32) -> Result<(), HardwareError> {
        Err(HardwareError::ReadOnly)
    }

    fn program(&mut self, _address: u32, _data: &[u8]) -> Result<(), HardwareError> {
        Err(HardwareError::ReadOnly)
    }
}

#[cfg(feature = "chimera-storage-write")]
pub struct WritableFlash {
    chip: QspiFlash,
    is_unlocked: bool,
}

#[cfg(feature = "chimera-storage-write")]
impl WritableFlash {
    /// The chip's write protection is lifted before the first write and not at
    /// start, since that is a write too.
    fn unlocked(&mut self) -> &mut QspiFlash {
        if !self.is_unlocked {
            self.chip.prepare_storage();
            self.is_unlocked = true;
        }
        &mut self.chip
    }
}

#[cfg(feature = "chimera-storage-write")]
impl ProgramFlash for WritableFlash {
    type Error = HardwareError;

    fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), HardwareError> {
        self.chip.read(address, output).map_err(HardwareError::Chip)
    }

    fn erase_sector(&mut self, address: u32) -> Result<(), HardwareError> {
        self.unlocked()
            .erase_sector(address)
            .map_err(HardwareError::Chip)
    }

    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), HardwareError> {
        self.unlocked()
            .program(address, data)
            .map_err(HardwareError::Chip)
    }
}

#[cfg(feature = "chimera-self-test")]
mod simulated {
    use core::cell::RefCell;

    use embassy_daisy::{qspi::QspiFlash, sdram::Sdram};
    use embassy_time::{Duration, Instant};

    use crate::{
        chimera::storage::{
            fence::Fenced,
            hardware::{HardwareError, StoreFlash},
        },
        flash::{CHIMERA_REGION, CHIMERA_SECTORS, PAGE_SIZE, ProgramFlash, SECTOR_SIZE},
    };

    /// The longest the chip takes, from its data sheet.
    const ERASE_TIME: Duration = Duration::from_millis(300);
    const PROGRAM_TIME: Duration = Duration::from_micros(800);

    /// A flash in SDRAM that starts erased. While it is busy it asks the real
    /// chip for its status, as the driver does.
    pub struct SimulatedFlash {
        bytes: &'static mut [u8],
        chip: &'static RefCell<QspiFlash>,
    }

    pub fn store_flash(chip: &'static RefCell<QspiFlash>, sdram: &mut Sdram) -> StoreFlash {
        let words = CHIMERA_SECTORS * SECTOR_SIZE / size_of::<f32>();
        let Ok(words) = sdram.allocate_f32(words) else {
            crate::fatal("SDRAM allocation for the simulated flash failed");
        };
        // SAFETY: any bytes are floats and the other way round.
        let (_, bytes, _) = unsafe { words.align_to_mut::<u8>() };
        bytes.fill(0xff);
        Fenced::new(SimulatedFlash { bytes, chip }, CHIMERA_REGION)
    }

    impl SimulatedFlash {
        fn part(&mut self, address: u32, length: usize) -> &mut [u8] {
            &mut self.bytes[(address - CHIMERA_REGION.start) as usize..][..length]
        }

        fn be_busy(&self, time: Duration) {
            let end = Instant::now() + time;
            let mut chip = self.chip.borrow_mut();
            while Instant::now() < end {
                chip.read_status_register();
            }
        }
    }

    impl ProgramFlash for SimulatedFlash {
        type Error = HardwareError;

        fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), HardwareError> {
            output.copy_from_slice(self.part(address, output.len()));
            Ok(())
        }

        fn erase_sector(&mut self, address: u32) -> Result<(), HardwareError> {
            self.be_busy(ERASE_TIME);
            self.part(address, SECTOR_SIZE).fill(0xff);
            Ok(())
        }

        fn program(&mut self, address: u32, data: &[u8]) -> Result<(), HardwareError> {
            for _ in 0..data.len().div_ceil(PAGE_SIZE) {
                self.be_busy(PROGRAM_TIME);
            }
            for (old, new) in self.part(address, data.len()).iter_mut().zip(data) {
                *old &= new;
            }
            Ok(())
        }
    }
}
