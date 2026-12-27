//! Keeps a store inside its region, whatever it does.

use crate::flash::{ProgramFlash, Region, SECTOR_SIZE};

/// A flash of which only one region can be touched.
pub struct Fenced<F> {
    flash: F,
    region: Region,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FenceError<E> {
    /// Some of it is outside the region; nothing was done.
    Outside,
    Flash(E),
}

impl<F: ProgramFlash> Fenced<F> {
    pub const fn new(flash: F, region: Region) -> Self {
        Self { flash, region }
    }

    fn check(&self, address: u32, length: usize) -> Result<(), FenceError<F::Error>> {
        if self.region.contains(address, length) {
            Ok(())
        } else {
            Err(FenceError::Outside)
        }
    }
}

impl<F: ProgramFlash> ProgramFlash for Fenced<F> {
    type Error = FenceError<F::Error>;

    fn read(&mut self, address: u32, output: &mut [u8]) -> Result<(), Self::Error> {
        self.check(address, output.len())?;
        self.flash.read(address, output).map_err(FenceError::Flash)
    }

    fn erase_sector(&mut self, address: u32) -> Result<(), Self::Error> {
        // The chip erases the whole sector that the address is in.
        self.check(address - address % SECTOR_SIZE as u32, SECTOR_SIZE)?;
        self.flash.erase_sector(address).map_err(FenceError::Flash)
    }

    fn program(&mut self, address: u32, data: &[u8]) -> Result<(), Self::Error> {
        self.check(address, data.len())?;
        self.flash.program(address, data).map_err(FenceError::Flash)
    }
}

#[cfg(test)]
mod tests {
    use crate::{chimera::storage::test_flash::TestFlash, flash::CHIMERA_REGION};

    use super::*;

    #[test]
    fn nothing_outside_the_region_can_be_touched() {
        let Region { start, end } = CHIMERA_REGION;
        let sector = SECTOR_SIZE as u32;
        let flash = TestFlash::new();
        let mut fenced = Fenced::new(flash.clone(), CHIMERA_REGION);
        for address in [0, start - sector, start - 1, end, end + sector, u32::MAX] {
            assert_eq!(fenced.erase_sector(address), Err(FenceError::Outside));
            assert_eq!(fenced.program(address, &[0]), Err(FenceError::Outside));
            assert_eq!(fenced.read(address, &mut [0]), Err(FenceError::Outside));
        }
        assert_eq!(fenced.program(end - 1, &[0, 0]), Err(FenceError::Outside));
        assert_eq!(fenced.program(start - 1, &[0, 0]), Err(FenceError::Outside));
        assert_eq!(flash.changes(), 0);

        assert_eq!(fenced.program(end - 1, &[0]), Ok(()));
        assert_eq!(fenced.erase_sector(end - sector), Ok(()));
        assert_eq!(fenced.program(start, &[0]), Ok(()));
        assert_eq!(flash.changes(), 3);
    }
}
