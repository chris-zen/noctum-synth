//! Proof of concept for the 3.2" ILI9341 SPI screen (LCDWiki MSP3218). No audio.
//!
//! Reads the controller ID, then redraws a test card for ever and logs how long
//! a full frame takes.
//!
//! Wiring: CS D7, RESET D5, DC D6, SDI D10, SCK D8, LED D4, SDO D9, VCC 3V3, GND.
//!
//! Run from `hardware/daisy`: `cargo run --release -p noctum-micro --features screen --bin display-test`
#![no_std]
#![no_main]

use core::{fmt::Write as _, ptr::addr_of};

use embassy_stm32::{
    bind_interrupts, dma,
    gpio::{Level, Output, Speed},
    mode::Async,
    peripherals,
    spi::{self, Spi, mode::Master},
    time::Hertz,
};
use embassy_time::{Delay, Instant, Timer};
use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle, Triangle},
};
use embedded_hal_async::spi::{ErrorType, SpiBus};
use embedded_hal_bus::spi::ExclusiveDevice;
use heapless::String;
use lcd_async::{
    Builder,
    interface::SpiInterface,
    models::ILI9341Rgb565,
    options::{ColorOrder, Orientation, Rotation},
    raw_framebuf::RawFrameBuf,
};
use static_cell::StaticCell;
use u8g2_fonts::{
    FontRenderer, fonts,
    types::{FontColor, HorizontalAlignment, VerticalPosition},
};
use {defmt_rtt as _, panic_probe as _};
// This program cannot link the library, which binds the same interrupts, and
// so takes the start-up code from it: parts of what it calls are in ITCM and D2.
#[path = "../start_up.rs"]
mod start_up;

use embassy_daisy::Board;

/// Pixel clock. Lower it to 12 MHz if the picture is corrupted.
const SPI_HZ: u32 = 24_000_000;
/// Register reads are specified up to about 6 MHz.
const SPI_READ_HZ: u32 = 3_000_000;

/// Change these two if the picture is turned or mirrored.
const ROTATION: Rotation = Rotation::Deg90;
const MIRRORED: bool = true;

const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const BAND_HEIGHT: usize = 40;
const BAND_BYTES: usize = WIDTH * BAND_HEIGHT * 2;
const COMMAND_BYTES: usize = 64;

#[unsafe(link_section = ".sram1_bss")]
static PIXELS: StaticCell<[u8; BAND_BYTES]> = StaticCell::new();
#[unsafe(link_section = ".sram1_bss")]
static COMMANDS: StaticCell<[u8; COMMAND_BYTES]> = StaticCell::new();

bind_interrupts!(struct Irqs {
    DMA2_STREAM0 => dma::InterruptHandler<peripherals::DMA2_CH0>;
    DMA2_STREAM1 => dma::InterruptHandler<peripherals::DMA2_CH1>;
});

#[embassy_executor::main]
async fn main(_spawner: embassy_executor::Spawner) {
    let mut core = cortex_m::Peripherals::take().expect("Cortex-M peripherals already taken");
    // No MPU setup here, so keep the D-cache off: DMA then sees what we write.
    core.SCB.disable_dcache(&mut core.CPUID);
    core.SCB.enable_icache();

    let parts = Board::take().expect("Daisy board already taken");
    let pins = parts.pins;

    let _backlight = Output::new(pins.pin_4, Level::High, Speed::Low);
    let mut reset = Output::new(pins.pin_5, Level::High, Speed::Low);
    let mut dc = Output::new(pins.pin_6, Level::High, Speed::High);
    let mut cs = Output::new(pins.pin_7, Level::High, Speed::High);

    let mut spi = Spi::new(
        parts.spi1,
        pins.pin_8,
        pins.pin_10,
        pins.pin_9,
        parts.dma2.ch0,
        parts.dma2.ch1,
        Irqs,
        spi_config(SPI_READ_HZ),
    );

    reset.set_low();
    Timer::after_millis(1).await;
    reset.set_high();
    Timer::after_millis(150).await;
    let id = read_id(&mut spi, &mut cs, &mut dc);
    defmt::info!("ID4 bytes (expect 00 93 41): {=[u8]:02x}", id);
    if id[1..] != [0x93, 0x41] {
        defmt::warn!("not an ILI9341 answer: check SDO (D9), power and wiring; drawing anyway");
    }

    spi.set_config(&spi_config(SPI_HZ))
        .expect("unsupported SPI frequency");

    let bus = DmaBus {
        spi,
        scratch: COMMANDS.init([0; COMMAND_BYTES]),
    };
    let device = ExclusiveDevice::new(bus, cs, Delay).expect("CS pin");
    let mut orientation = Orientation::new().rotate(ROTATION);
    if MIRRORED {
        orientation = orientation.flip_horizontal();
    }
    let mut display = Builder::new(ILI9341Rgb565, SpiInterface::new(device, dc))
        .reset_pin(reset)
        .display_size(HEIGHT as u16, WIDTH as u16)
        .color_order(ColorOrder::Bgr)
        .orientation(orientation)
        .init(&mut Delay)
        .await
        .expect("display init");
    defmt::info!("display initialised at {} Hz", SPI_HZ);

    let pixels = PIXELS.init([0; BAND_BYTES]);
    let mut frame: u32 = 0;
    loop {
        let mut render_us = 0;
        let mut send_us = 0;
        for top in (0..HEIGHT).step_by(BAND_HEIGHT) {
            let start = Instant::now();
            {
                let mut band = RawFrameBuf::<Rgb565, _>::new(&mut pixels[..], WIDTH, BAND_HEIGHT);
                draw_test_card(
                    &mut band.translated(Point::new(0, -(top as i32))),
                    frame,
                    id,
                );
            }
            let rendered = Instant::now();
            display
                .show_raw_data(0, top as u16, WIDTH as u16, BAND_HEIGHT as u16, &pixels[..])
                .await
                .expect("display write");
            render_us += (rendered - start).as_micros();
            send_us += rendered.elapsed().as_micros();
        }
        if frame % 20 == 0 {
            defmt::info!(
                "frame {}: render {} us, send {} us",
                frame,
                render_us,
                send_us
            );
        }
        frame = frame.wrapping_add(1);
        Timer::after_millis(100).await;
    }
}

/// SPI bus whose writes always leave DMA-reachable memory.
///
/// DMA cannot read DTCM, where the stack is, so command bytes are copied to D2
/// SRAM first. Pixel buffers already live there.
struct DmaBus {
    spi: Spi<'static, Async, Master>,
    scratch: &'static mut [u8; COMMAND_BYTES],
}

impl ErrorType for DmaBus {
    type Error = spi::Error;
}

impl SpiBus for DmaBus {
    async fn read(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        self.spi.blocking_read(words)
    }

    async fn write(&mut self, words: &[u8]) -> Result<(), Self::Error> {
        let pixels = addr_of!(PIXELS) as usize;
        let start = words.as_ptr() as usize;
        if start >= pixels && start < pixels + size_of_val(&PIXELS) {
            return self.spi.write(words).await;
        }
        for chunk in words.chunks(COMMAND_BYTES) {
            self.scratch[..chunk.len()].copy_from_slice(chunk);
            self.spi.write(&self.scratch[..chunk.len()]).await?;
        }
        Ok(())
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

fn spi_config(hz: u32) -> spi::Config {
    let mut config = spi::Config::default();
    config.frequency = Hertz(hz);
    config.gpio_speed = Speed::High;
    config
}

/// Reads command 0xD3 one parameter at a time, selected with register 0xD9.
/// A plain multi-byte read is shifted by the controller's dummy clock.
fn read_id(spi: &mut Spi<'static, Async, Master>, cs: &mut Output, dc: &mut Output) -> [u8; 3] {
    let mut id = [0; 3];
    for (index, byte) in id.iter_mut().enumerate() {
        cs.set_low();
        dc.set_low();
        let _ = spi.blocking_write(&[0xd9_u8]);
        dc.set_high();
        let _ = spi.blocking_write(&[0x11 + index as u8]);
        dc.set_low();
        let _ = spi.blocking_write(&[0xd3_u8]);
        dc.set_high();
        let mut answer = [0_u8];
        let _ = spi.blocking_read(&mut answer);
        cs.set_high();
        *byte = answer[0];
    }
    id
}

/// Draws the whole 320×240 card; the caller's target clips it to one band.
fn draw_test_card<D>(target: &mut D, frame: u32, id: [u8; 3])
where
    D: DrawTarget<Color = Rgb565>,
{
    const BARS: [(&str, Rgb565); 6] = [
        ("RED", Rgb565::RED),
        ("GREEN", Rgb565::GREEN),
        ("BLUE", Rgb565::BLUE),
        ("YELLOW", Rgb565::YELLOW),
        ("CYAN", Rgb565::CYAN),
        ("WHITE", Rgb565::WHITE),
    ];
    let small = FontRenderer::new::<fonts::u8g2_font_helvR10_tr>();
    let large = FontRenderer::new::<fonts::u8g2_font_helvB24_tr>();
    let text = |font: &FontRenderer, target: &mut D, string: &str, x, y, align, color| {
        let _ = font.render_aligned(
            string,
            Point::new(x, y),
            VerticalPosition::Top,
            align,
            FontColor::Transparent(color),
            target,
        );
    };
    let fill = |target: &mut D, x, y, w, h, color| {
        let _ = Rectangle::new(Point::new(x, y), Size::new(w, h))
            .into_styled(PrimitiveStyle::with_fill(color))
            .draw(target);
    };

    fill(target, 0, 0, WIDTH as u32, HEIGHT as u32, Rgb565::BLACK);
    // One-pixel frame on the outermost pixels: a missing side means an offset.
    let _ = Rectangle::new(Point::zero(), Size::new(WIDTH as u32, HEIGHT as u32))
        .into_styled(PrimitiveStyle::with_stroke(Rgb565::WHITE, 1))
        .draw(target);

    use HorizontalAlignment::{Center, Left, Right};
    text(&small, target, "TOP LEFT", 6, 6, Left, Rgb565::WHITE);
    text(&small, target, "TOP RIGHT", 314, 6, Right, Rgb565::WHITE);
    text(&small, target, "BOTTOM LEFT", 6, 220, Left, Rgb565::WHITE);
    text(
        &small,
        target,
        "BOTTOM RIGHT",
        314,
        220,
        Right,
        Rgb565::WHITE,
    );
    let _ = Triangle::new(Point::new(160, 6), Point::new(150, 22), Point::new(170, 22))
        .into_styled(PrimitiveStyle::with_fill(Rgb565::WHITE))
        .draw(target);
    text(&large, target, "NOCTUM", 160, 34, Center, Rgb565::WHITE);

    for (index, (name, color)) in BARS.into_iter().enumerate() {
        let x = 10 + 50 * index as i32;
        fill(target, x, 76, 48, 60, color);
        text(&small, target, name, x + 24, 140, Center, color);
    }
    // Grey ramp, black to white.
    for step in 0..30 {
        let level = step as u8;
        let grey = Rgb565::new(
            level + level / 29,
            level * 2 + level / 7,
            level + level / 29,
        );
        fill(target, 10 + 10 * step, 160, 10, 16, grey);
    }

    let mut line: String<64> = String::new();
    let _ = write!(
        line,
        "ID {:02x} {:02x} {:02x}   {} MHz   frame {}",
        id[0],
        id[1],
        id[2],
        SPI_HZ / 1_000_000,
        frame
    );
    text(&small, target, &line, 160, 182, Center, Rgb565::WHITE);
    // Moving block: shows that the screen keeps updating.
    fill(
        target,
        10 + (frame * 6 % 290) as i32,
        202,
        10,
        10,
        Rgb565::WHITE,
    );
}
