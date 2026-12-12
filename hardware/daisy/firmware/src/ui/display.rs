//! The task that owns the screen.

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

use embassy_daisy::{Dma2Streams, pins::Pins};
use embassy_executor::Spawner;
use embassy_stm32::{
    Peri, bind_interrupts, dma,
    gpio::{Level, Output, Speed},
    interrupt::{self, InterruptExt, Priority},
    peripherals,
    spi::{self, Spi},
    time::Hertz,
};
use embassy_time::{Delay, Duration, Ticker};
use embedded_graphics::pixelcolor::Rgb565;
use embedded_hal_bus::spi::ExclusiveDevice;
use lcd_async::{
    Builder, Display,
    interface::SpiInterface,
    models::ILI9341Rgb565,
    options::{ColorOrder, Orientation, Rotation},
    raw_framebuf::RawFrameBuf,
};

use synth_micro_ui::{SCREEN_HEIGHT, SCREEN_WIDTH, STATUS_BAR_HEIGHT};

use crate::{
    model::NAME,
    ui::{
        bus::{COMMAND_BYTES, DmaBus},
        status::{StatusReader, UiStatus},
    },
};

/// 24 MHz is the most SPI1 gives with these clocks.
const SPI_HZ: u32 = 24_000_000;
/// How often the screen looks for changes.
const REFRESH: Duration = Duration::from_millis(33);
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

impl Screen {
    /// Takes D4 to D8 and D10, SPI1 and the first DMA2 stream.
    pub fn new(spi: Peri<'static, peripherals::SPI1>, dma: Dma2Streams, pins: Pins) -> Self {
        Self {
            spi,
            dma: dma.ch0,
            backlight: pins.pin_4,
            reset: pins.pin_5,
            dc: pins.pin_6,
            cs: pins.pin_7,
            sck: pins.pin_8,
            mosi: pins.pin_10,
        }
    }
}

/// Runs the screen on the thread-mode executor, below audio and USB.
pub fn spawn(
    spawner: Spawner,
    screen: Screen,
    status: &'static UiStatus,
    voice_capacity: usize,
) -> Result<(), embassy_executor::SpawnError> {
    spawner.spawn(run_task(screen, status, voice_capacity)?);
    Ok(())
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

#[embassy_executor::task]
async fn run_task(screen: Screen, status: &'static UiStatus, voice_capacity: usize) {
    let Some((pixels, commands)) = take_buffers() else {
        return;
    };
    let Some((mut panel, mut backlight)) = open(screen, commands).await else {
        defmt::error!("screen unavailable");
        return;
    };

    // Clear the whole panel before lighting it: it powers up with noise.
    for top in (0..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize) {
        send_band(&mut panel, top, pixels).await;
    }
    backlight.set_high();

    let mut reader = StatusReader::new(NAME, voice_capacity);
    let mut shown = None;
    let mut ticker = Ticker::every(REFRESH);
    loop {
        let bar = reader.read(status);
        if shown != Some(bar) {
            let mut band = RawFrameBuf::<Rgb565, _>::new(
                &mut pixels[..],
                SCREEN_WIDTH as usize,
                STATUS_BAR_HEIGHT as usize,
            );
            let Ok(()) = bar.draw(&mut band);
            send_band(&mut panel, 0, pixels).await;
            shown = Some(bar);
        }
        ticker.next().await;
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
