//! The task that owns the screen and answers the encoders.

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

use embassy_daisy::{Dma2Streams, pins::Pins};
use embassy_executor::Spawner;
use embassy_futures::select::select;
use embassy_stm32::{
    Peri, bind_interrupts, dma,
    gpio::{self, Level, Output, Pull, Speed},
    interrupt::{self, InterruptExt, Priority},
    peripherals,
    spi::{self, Spi},
    time::Hertz,
};
use embassy_time::{Delay, Duration, Ticker, WithTimeout};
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

use synth_prophet::rev2::ControlMessage;
use synth_prophet_rev2_panel::{
    Host, Panel, PatchMirror, SCREEN_HEIGHT, SCREEN_WIDTH, UiStatus,
    encoders::PINS,
    ui::{
        nav::{Buffers, Instrument},
        panel::REFRESH_MILLIS,
        views::{frame::Frame, status_bar::STATUS_BAR_HEIGHT},
    },
};

use crate::{
    audio::ControlQueue,
    model::{LAYERS, NAME},
    program::{ProgramNames, ProgramStorageQueue, ProgramStorageRequest},
    ui::{
        bus::{COMMAND_BYTES, DmaBus},
        encoders::InputQueue,
    },
};

/// 24 MHz is the most SPI1 gives with these clocks.
const SPI_HZ: u32 = 24_000_000;
/// How often the screen looks for changes.
const REFRESH: Duration = Duration::from_millis(REFRESH_MILLIS);
/// Longest wait for a program name; a flash save keeps the store busy.
const NAME_WAIT: Duration = Duration::from_millis(500);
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

type Lcd = Display<
    SpiInterface<ExclusiveDevice<DmaBus, Output<'static>, Delay>, Output<'static>>,
    ILI9341Rgb565,
    Output<'static>,
>;

/// What the screen task shares with the rest of the firmware.
#[derive(Clone, Copy)]
pub struct Links {
    pub status: &'static UiStatus,
    pub mirror: &'static PatchMirror,
    pub inputs: &'static InputQueue,
    pub controls: &'static ControlQueue,
    pub programs: &'static ProgramStorageQueue,
    pub names: &'static ProgramNames,
}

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

/// Runs the screen on the thread-mode executor, below audio and USB.
pub fn spawn(
    spawner: Spawner,
    screen: Screen,
    links: Links,
    voice_capacity: usize,
) -> Result<(), embassy_executor::SpawnError> {
    spawner.spawn(run_task(screen, links, voice_capacity)?);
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
async fn run_task(screen: Screen, links: Links, voice_capacity: usize) {
    let Some((pixels, commands)) = take_buffers() else {
        return;
    };
    let Some((mut lcd, mut backlight)) = open(screen, commands).await else {
        defmt::error!("screen unavailable");
        return;
    };

    // Clear the whole panel before lighting it: it powers up with noise.
    for top in (0..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize) {
        send_band(&mut lcd, top, pixels).await;
    }
    backlight.set_high();

    let mut panel = Panel::new(
        NAME,
        Instrument {
            voices: voice_capacity,
            layers: LAYERS,
        },
    );
    let mut ticker = Ticker::every(REFRESH);
    let mut sent = [None; BANDS];
    let mut host = Queues(links);
    loop {
        // Every refresh, and at once when an encoder moves.
        let woken = select(ticker.next(), links.inputs.ready_to_receive()).await;
        if matches!(woken, embassy_futures::select::Either::First(()))
            && let Some(bar) = panel.tick(links.status)
        {
            let mut band = band_buffer(pixels);
            let Ok(()) = bar.draw(&mut band);
            send_band(&mut lcd, 0, pixels).await;
        }
        // The synth's state first, so that the encoders act on the latest.
        panel.sync(links.mirror, links.status);
        while let Ok(input) = links.inputs.try_receive() {
            panel.handle(input, &mut host);
        }
        while let Some((bank, program)) = panel.missing_name() {
            if links.names.request.try_send((bank, program)).is_err() {
                break;
            }
            let Ok((bank, program, name)) = links.names.reply.wait().with_timeout(NAME_WAIT).await
            else {
                break;
            };
            panel.set_name(bank, program, &name);
        }
        let mut buffers = Buffers::default();
        if let Some(frame) = panel.frame(&mut buffers) {
            send_frame(&mut lcd, &frame, pixels, &mut sent).await;
        }
    }
}

/// The panel's requests go to the tasks that carry them out.
struct Queues(Links);

impl Host for Queues {
    fn control(&mut self, command: ControlMessage) -> bool {
        let accepted = self.0.controls.try_send(command).is_ok();
        if !accepted {
            defmt::warn!("front panel control dropped: queue full");
        }
        accepted
    }

    fn load_program(&mut self, bank: u8, program: u8) -> bool {
        let accepted = self
            .0
            .programs
            .try_send(ProgramStorageRequest::Load { bank, program })
            .is_ok();
        if !accepted {
            defmt::warn!("front panel program load dropped: queue full");
        }
        accepted
    }
}

/// Initialises the panel. The backlight comes back off.
async fn open(
    screen: Screen,
    commands: &'static mut [u8; COMMAND_BYTES],
) -> Option<(Lcd, Output<'static>)> {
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

/// Draws everything below the status bar, a band at a time, and sends the bands
/// that differ from what `sent` says the panel has.
async fn send_frame(
    lcd: &mut Lcd,
    frame: &Frame<'_>,
    pixels: &mut [u8; BAND_BYTES],
    sent: &mut [Option<u32>; BANDS],
) {
    let bands = (STATUS_BAR_HEIGHT..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize);
    for (top, sent) in bands.zip(sent.iter_mut().skip(1)) {
        let mut band = band_buffer(pixels);
        let Ok(()) = frame.draw(&mut band.translated(Point::new(0, -(top as i32))));
        let drawn = hash(pixels);
        if *sent != Some(drawn) {
            send_band(lcd, top, pixels).await;
            *sent = Some(drawn);
        }
    }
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
async fn send_band(lcd: &mut Lcd, top: u32, pixels: &[u8; BAND_BYTES]) {
    if lcd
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
