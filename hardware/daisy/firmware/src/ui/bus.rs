//! The SPI bus as the screen driver uses it, safe for DMA.

use embassy_stm32::{
    mode::Async,
    spi::{self, Spi, mode::Master},
};
use embedded_hal_async::spi::{ErrorType, SpiBus};

pub(crate) const COMMAND_BYTES: usize = 64;

/// The start of D2 SRAM: non-cached and reachable by DMA. The rest of D2 holds
/// cached code.
const D2_SRAM: core::ops::Range<usize> = 0x3000_0000..0x3000_8000;

/// Writes straight from D2 SRAM, and copies anything else there first.
///
/// DMA cannot read DTCM, where the stack is, and the driver builds its command
/// bytes on the stack. Pixel buffers already live in D2.
pub(crate) struct DmaBus {
    pub(crate) spi: Spi<'static, Async, Master>,
    /// Must be in D2 SRAM.
    pub(crate) scratch: &'static mut [u8; COMMAND_BYTES],
}

impl ErrorType for DmaBus {
    type Error = spi::Error;
}

impl SpiBus for DmaBus {
    async fn write(&mut self, words: &[u8]) -> Result<(), Self::Error> {
        if D2_SRAM.contains(&(words.as_ptr() as usize)) {
            return self.spi.write(words).await;
        }
        for chunk in words.chunks(COMMAND_BYTES) {
            self.scratch[..chunk.len()].copy_from_slice(chunk);
            self.spi.write(&self.scratch[..chunk.len()]).await?;
        }
        Ok(())
    }

    // The screen is only written, never read.
    async fn read(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        self.spi.blocking_read(words)
    }

    async fn transfer(&mut self, read: &mut [u8], write: &[u8]) -> Result<(), Self::Error> {
        self.spi.blocking_transfer(read, write)
    }

    async fn transfer_in_place(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        self.spi.blocking_transfer_in_place(words)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}
