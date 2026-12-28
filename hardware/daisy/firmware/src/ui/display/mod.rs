//! The screen: its bus, and drawing in bands. No instrument.
//!
//! The task that draws is each instrument's own, since a task cannot be generic.
//! It goes in a module below this one: the linker script puts what is compiled
//! here in D2 SRAM.

mod hesper;
#[cfg(feature = "selkie")]
pub mod selkie;

pub use hesper::{Links, spawn};

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

use embassy_daisy::{Dma2Streams, pins::Pins};
use embassy_stm32::{
    Peri, bind_interrupts, dma,
    gpio::{self, Level, Output, Pull, Speed},
    interrupt::{self, InterruptExt, Priority},
    peripherals,
    spi::{self, Spi},
    time::Hertz,
};
use embassy_time::Delay;
use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::{DrawTargetExt, Point},
};
use embedded_hal_bus::spi::ExclusiveDevice;
use lcd_async::{
    Builder, Display,
    interface::SpiInterface,
    models::ILI9341Rgb565,
    options::{ColorOrder, Orientation, Rotation},
    raw_framebuf::RawFrameBuf,
};

use noctum_panel::{
    SCREEN_HEIGHT, SCREEN_WIDTH,
    draw::canvas::Paint,
    encoders::PINS,
    views::{
        frame::Frame,
        status_bar::{STATUS_BAR_HEIGHT, StatusBar},
    },
};

use crate::ui::bus::{COMMAND_BYTES, DmaBus};

/// 24 MHz is the most SPI1 gives with these clocks.
const SPI_HZ: u32 = 24_000_000;
/// Bands of the panel, the status bar's included.
const BANDS: usize = (SCREEN_HEIGHT / STATUS_BAR_HEIGHT) as usize;
const BAND_BYTES: usize = (SCREEN_WIDTH * STATUS_BAR_HEIGHT) as usize * 2;

#[unsafe(link_section = ".sram1_bss")]
static PIXELS: DmaBytes<BAND_BYTES> = DmaBytes::new();
#[unsafe(link_section = ".sram1_bss")]
static COMMANDS: DmaBytes<COMMAND_BYTES> = DmaBytes::new();
// Not in D2 with the buffers: atomic accesses fault there.
static BUFFERS_TAKEN: AtomicBool = AtomicBool::new(false);

bind_interrupts!(struct Irqs {
    DMA2_STREAM0 => dma::InterruptHandler<peripherals::DMA2_CH0>;
});

type Panel = Display<
    SpiInterface<ExclusiveDevice<DmaBus, Output<'static>, Delay>, Output<'static>>,
    ILI9341Rgb565,
    Output<'static>,
>;

/// The peripherals and pins the screen is wired to.
pub struct Screen {
    spi: Peri<'static, peripherals::SPI1>,
    dma: Peri<'static, peripherals::DMA2_CH0>,
    backlight: Peri<'static, peripherals::PC8>,
    reset: Peri<'static, peripherals::PD2>,
    dc: Peri<'static, peripherals::PC12>,
    cs: Peri<'static, peripherals::PG10>,
    sck: Peri<'static, peripherals::PG11>,
    mosi: Peri<'static, peripherals::PB5>,
}

/// Takes the front panel's pins: D4 to D8 and D10 for the screen, with SPI1 and
/// the first DMA2 stream, and D0 and D15 to D28 for the encoders, in the order
/// [`run_task`](crate::ui::encoders::run_task) takes them.
pub fn wire(
    spi: Peri<'static, peripherals::SPI1>,
    dma: Dma2Streams,
    pins: Pins,
) -> (Screen, [gpio::Input<'static>; PINS]) {
    let screen = Screen {
        spi,
        dma: dma.ch0,
        backlight: pins.pin_4,
        reset: pins.pin_5,
        dc: pins.pin_6,
        cs: pins.pin_7,
        sck: pins.pin_8,
        mosi: pins.pin_10,
    };
    let input = |pin: Peri<'static, gpio::AnyPin>| gpio::Input::new(pin, Pull::Up);
    let encoders = [
        input(pins.pin_15.into()),
        input(pins.pin_16.into()),
        input(pins.pin_17.into()),
        input(pins.pin_18.into()),
        input(pins.pin_19.into()),
        input(pins.pin_20.into()),
        input(pins.pin_21.into()),
        input(pins.pin_22.into()),
        input(pins.pin_23.into()),
        input(pins.pin_24.into()),
        input(pins.pin_25.into()),
        input(pins.pin_26.into()),
        input(pins.pin_27.into()),
        input(pins.pin_28.into()),
        input(pins.pin_0.into()),
    ];
    (screen, encoders)
}

/// Bytes that DMA can read.
#[repr(C, align(32))]
struct DmaBytes<const N: usize>(UnsafeCell<[u8; N]>);

impl<const N: usize> DmaBytes<N> {
    const fn new() -> Self {
        Self(UnsafeCell::new([0; N]))
    }
}

// SAFETY: `take_buffers` hands out the only reference, once.
unsafe impl<const N: usize> Sync for DmaBytes<N> {}

fn take_buffers() -> Option<(
    &'static mut [u8; BAND_BYTES],
    &'static mut [u8; COMMAND_BYTES],
)> {
    BUFFERS_TAKEN
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()?;
    // SAFETY: the flag makes these the only references, and the two statics are
    // distinct. The BSP zeroed their section.
    unsafe { Some((&mut *PIXELS.0.get(), &mut *COMMANDS.0.get())) }
}

/// The screen, switched on.
pub(crate) struct Lcd {
    panel: Panel,
    /// Dropping it would turn the light off.
    _backlight: Output<'static>,
    pixels: &'static mut [u8; BAND_BYTES],
    /// Hashes of the bands that the panel has.
    sent: [Option<u32>; BANDS],
}

impl Lcd {
    /// Takes the screen and clears it. `None` if it does not answer, or was
    /// taken before.
    pub(crate) async fn open(screen: Screen) -> Option<Self> {
        let (pixels, commands) = take_buffers()?;
        let Some((mut panel, mut backlight)) = open(screen, commands).await else {
            defmt::error!("screen unavailable");
            return None;
        };
        // Clear the whole panel before lighting it: it powers up with noise.
        for top in (0..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize) {
            send_band(&mut panel, top, pixels).await;
        }
        backlight.set_high();
        Some(Self {
            panel,
            _backlight: backlight,
            pixels,
            sent: [None; BANDS],
        })
    }

    pub(crate) async fn send_status_bar(&mut self, bar: &StatusBar) {
        let Ok(()) = bar.draw(&mut band_buffer(self.pixels));
        send_band(&mut self.panel, 0, self.pixels).await;
    }

    /// Draws everything below the status bar, a band at a time, and sends the
    /// bands that differ from what the panel has.
    pub(crate) async fn send_frame<G: Paint, S: Paint>(&mut self, frame: &Frame<'_, G, S>) {
        let bands = (STATUS_BAR_HEIGHT..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize);
        for (top, sent) in bands.zip(self.sent.iter_mut().skip(1)) {
            let mut band = band_buffer(self.pixels);
            let Ok(()) = frame.draw(&mut band.translated(Point::new(0, -(top as i32))));
            let drawn = hash(self.pixels);
            if *sent != Some(drawn) {
                send_band(&mut self.panel, top, self.pixels).await;
                *sent = Some(drawn);
            }
        }
    }
}

/// Initialises the panel. The backlight comes back off.
async fn open(
    screen: Screen,
    commands: &'static mut [u8; COMMAND_BYTES],
) -> Option<(Panel, Output<'static>)> {
    let backlight = Output::new(screen.backlight, Level::Low, Speed::Low);
    let mut config = spi::Config::default();
    config.frequency = Hertz(SPI_HZ);
    config.gpio_speed = Speed::High;
    let spi = Spi::new_txonly(
        screen.spi,
        screen.sck,
        screen.mosi,
        screen.dma,
        Irqs,
        config,
    );
    // The default priority is the audio DMA's: keep the screen's far below.
    interrupt::DMA2_STREAM0.set_priority(Priority::P7);

    let bus = DmaBus {
        spi,
        scratch: commands,
    };
    let cs = Output::new(screen.cs, Level::High, Speed::High);
    let device = ExclusiveDevice::new(bus, cs, Delay).ok()?;
    let interface = SpiInterface::new(device, Output::new(screen.dc, Level::High, Speed::High));
    let panel = Builder::new(ILI9341Rgb565, interface)
        .reset_pin(Output::new(screen.reset, Level::High, Speed::Low))
        // The panel is portrait; turn it to 320×240.
        .display_size(SCREEN_HEIGHT as u16, SCREEN_WIDTH as u16)
        .color_order(ColorOrder::Bgr)
        .orientation(Orientation::new().rotate(Rotation::Deg90).flip_horizontal())
        .init(&mut Delay)
        .await
        .ok()?;
    Some((panel, backlight))
}

fn band_buffer(pixels: &mut [u8; BAND_BYTES]) -> RawFrameBuf<Rgb565, &mut [u8]> {
    RawFrameBuf::new(
        &mut pixels[..],
        SCREEN_WIDTH as usize,
        STATUS_BAR_HEIGHT as usize,
    )
}

/// FNV-1a, over words.
fn hash(pixels: &[u8; BAND_BYTES]) -> u32 {
    let (words, _) = pixels.as_chunks::<4>();
    words.iter().fold(0x811c_9dc5, |hash, &word| {
        (hash ^ u32::from_le_bytes(word)).wrapping_mul(0x0100_0193)
    })
}

/// Sends the first [`STATUS_BAR_HEIGHT`] rows of `pixels` to the rows at `top`.
async fn send_band(panel: &mut Panel, top: u32, pixels: &[u8; BAND_BYTES]) {
    if panel
        .show_raw_data(
            0,
            top as u16,
            SCREEN_WIDTH as u16,
            STATUS_BAR_HEIGHT as u16,
            &pixels[..],
        )
        .await
        .is_err()
    {
        defmt::warn!("screen write failed");
    }
}
