//! Shows the logo on the Noctum Mini's screen, from early in the boot until
//! `noctum` starts and takes the screen over. Does nothing, quietly, on a board
//! without the screen's SPI device.
//!
//! Settings are `noctum`'s (`NOCTUM_PANEL*`, from `/etc/noctum-env`).

use std::{io, process::ExitCode};

use noctum::{
    devices::{
        gpio::{OutputPair, parse_line},
        spi::SpiDevice,
    },
    panel::Settings,
    screen::{DEFAULT_DC, DEFAULT_RESET, bus::SpiBus, canvas::Canvas, ili9341::Panel, splash},
};

fn main() -> ExitCode {
    let settings = match Settings::from_env() {
        Ok(Some(settings)) => settings,
        Ok(None) => return ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("splash: {message}");
            return ExitCode::FAILURE;
        }
    };
    match show(&settings) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("splash: {error}");
            ExitCode::FAILURE
        }
    }
}

fn show(settings: &Settings) -> io::Result<()> {
    let spi = SpiDevice::open(&settings.spi, settings.spi_hz)?;
    let lines = OutputPair::open(
        settings.chip.as_deref(),
        parse_line(DEFAULT_DC).map_err(io::Error::other)?,
        false,
        parse_line(DEFAULT_RESET).map_err(io::Error::other)?,
        true,
    )?;
    let mut panel = Panel::new(SpiBus { spi, lines }, settings.rotation, settings.bgr);
    panel.init()?;
    let (width, height) = panel.size();
    let mut canvas = Canvas::new(width, height);
    splash::draw(&mut canvas);
    panel.draw_frame(canvas.bytes())
}
