//! The screen's wires: an SPI device, with DC and RESET on GPIO lines.

use std::io;

use crate::{
    devices::{gpio::OutputPair, spi::SpiDevice},
    screen::ili9341::Bus,
};

const RESET_LOW_MS: u64 = 10;
const RESET_HIGH_MS: u64 = 120;

/// Commands and data over SPI; DC is line `a` of `lines` and RESET is line `b`.
pub struct SpiBus {
    pub spi: SpiDevice,
    pub lines: OutputPair,
}

impl Bus for SpiBus {
    fn reset(&mut self) -> io::Result<()> {
        self.lines.set_b(false)?;
        self.delay_ms(RESET_LOW_MS);
        self.lines.set_b(true)?;
        self.delay_ms(RESET_HIGH_MS);
        Ok(())
    }

    fn command(&mut self, command: u8) -> io::Result<()> {
        self.lines.set_a(false)?;
        self.spi.write_all(&[command])
    }

    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.lines.set_a(true)?;
        self.spi.write_all(bytes)
    }
}
