//! The Noctum Mini's screen: the ILI9341 controller and the pictures drawn for it.

pub mod bus;
pub mod canvas;
pub mod ili9341;
pub mod mirror;
pub mod splash;

use crate::screen::ili9341::Rotation;

/// The screen's SPI device: SPI1, chip select 0.
pub const DEFAULT_SPI: &str = "/dev/spidev1.0";
/// Data/command line, header pin 18.
pub const DEFAULT_DC: &str = "PH4";
/// Reset line, header pin 22.
pub const DEFAULT_RESET: &str = "PI6";
/// The SPI clock the panel and `display-test` start at. 40 MHz is half the clock
/// where the prototype wiring starts to fail (about 90 MHz), which leaves room
/// for the carrier PCB and heat. A full frame takes about 33 ms at this clock.
pub const DEFAULT_SPI_HZ: u32 = 40_000_000;
/// Landscape, as the screen is mounted.
pub const DEFAULT_ROTATION: Rotation = Rotation::Deg270;
/// Most ILI9341 modules take blue, green, red.
pub const DEFAULT_BGR: bool = true;
