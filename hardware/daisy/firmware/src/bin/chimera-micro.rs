//! The Chimera firmware: a mono synth from USB MIDI to the codec and USB audio.
//!
//! It runs from RAM, started by a debug probe. The image and the programs that
//! are installed in the QSPI flash stay as they are, and the board plays them
//! again after its next power-up. User patches are read from a part of the flash
//! that nothing else uses, and are written there only by a build with the feature
//! `chimera-storage-write`.
#![no_std]
#![no_main]

use core::mem::MaybeUninit;

use embassy_daisy::{Board, PwmChannels, PwmFrequency};
use embassy_stm32::interrupt::{self, InterruptExt, Priority};
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

use synth_chimera_panel::PatchMirror;
use synth_panel::UiStatus;

use noctum_micro::{
    chimera::{
        audio::{self, HardwarePlayer},
        meter::Meter,
        midi,
        program::{Program, Programs},
        queue::EventQueue,
        sequences,
        storage::{self, PatchStore, SLOTS, hardware::StoreFlash},
    },
    fatal, indicator, stack, usb_audio,
};

static PLAYER: StaticCell<HardwarePlayer> = StaticCell::new();
static PROGRAMS: StaticCell<Programs<'static>> = StaticCell::new();
#[cfg(feature = "chimera-self-test")]
static CHIP: StaticCell<core::cell::RefCell<embassy_daisy::qspi::QspiFlash>> = StaticCell::new();
static EVENTS: EventQueue = EventQueue::new();
static METER: Meter = Meter::new();
static INDICATOR: indicator::Indicator = indicator::Indicator::new();
static USB_AUDIO: usb_audio::UsbAudioBuffer = usb_audio::UsbAudioBuffer::new();
/// What the screen shows of the firmware.
static STATUS: UiStatus = UiStatus::new();
/// What the screen shows of the patch.
static MIRROR: PatchMirror = PatchMirror::new();
#[cfg(feature = "screen")]
static INPUTS: noctum_micro::ui::encoders::InputQueue = embassy_sync::channel::Channel::new();

#[embassy_executor::main]
async fn main(spawner: embassy_executor::Spawner) {
    stack::paint();
    defmt::info!("Chimera on Daisy Seed 1.1");

    let Some(mut core) = cortex_m::Peripherals::take() else {
        fatal("Cortex-M peripherals already initialized");
    };
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    // Whatever ran before may have left the caches on; the SDRAM's
    // initialization tests the memory itself, and turns the data cache on.
    core.SCB.disable_dcache(&mut core.CPUID);
    core.SCB.enable_icache();

    let Ok(parts) = Board::take() else {
        fatal("Daisy board already initialized");
    };
    let Ok(mut sdram) = parts
        .sdram
        .init(&mut core.MPU, &mut core.SCB, &mut core.CPUID)
    else {
        fatal("SDRAM data/address-line test failed");
    };
    let Ok(delay_memory) = sdram.allocate_f32(audio::DELAY_SAMPLES) else {
        fatal("SDRAM delay allocation failed");
    };
    let Ok(user_patches) = sdram.allocate() else {
        fatal("SDRAM user patch allocation failed");
    };
    let user_patches = user_patches.write([const { None }; SLOTS]);
    let programs = &*PROGRAMS.init(Programs::new(user_patches));

    let chip = storage::hardware::wake(parts.qspi);
    #[cfg(feature = "chimera-self-test")]
    let chip = chip.map(|chip| &*CHIP.init(core::cell::RefCell::new(chip)));
    #[cfg(feature = "chimera-self-test")]
    let flash = chip.map(|chip| storage::hardware::store_flash(chip, &mut sdram));
    #[cfg(not(feature = "chimera-self-test"))]
    let flash = chip.map(storage::hardware::store_flash);
    let Ok(store) = sdram.allocate() else {
        fatal("SDRAM patch store allocation failed");
    };
    let mut store = flash.and_then(|flash| open_store(flash, store));
    let program = load_user_patches(store.as_deref_mut(), programs);

    let Some(slot) = PLAYER.try_uninit() else {
        fatal("player already initialized");
    };
    let banks = core::array::from_fn(|number| {
        let Ok(bank) = sdram.allocate() else {
            fatal("SDRAM pattern allocation failed");
        };
        Some(sequences::build(bank, number))
    });
    let player = audio::init_player(slot, delay_memory, programs, banks, program);
    STATUS.set_program(program.bank(), program.number());

    let pwm_channels = PwmChannels::new(parts.tim3, PwmFrequency::khz(1));
    let status_led = parts.user_led_pin.into_pwm_led(pwm_channels.ch2);
    let (indicator_tx, indicator_rx) = INDICATOR.split();
    match indicator::run_task(status_led, indicator_rx) {
        Ok(task) => spawner.spawn(task),
        Err(_) => defmt::error!("status LED task unavailable"),
    }
    // The parts shared with the Rev2 firmware report here.
    #[cfg(feature = "diagnostics")]
    match noctum_micro::diagnostics::run_task() {
        Ok(task) => spawner.spawn(task),
        Err(_) => defmt::error!("diagnostics task unavailable"),
    }

    // The DMA and USB interrupts stay above both.
    interrupt::I2C3_EV.set_priority(Priority::P1);
    interrupt::I2C3_ER.set_priority(Priority::P2);
    let links = audio::Links {
        events: &EVENTS,
        usb_audio: &USB_AUDIO,
        meter: &METER,
        indicator: indicator_tx,
        status: &STATUS,
        mirror: &MIRROR,
    };
    if audio::spawn(parts.audio, player, links).is_err() {
        fatal("failed to spawn audio task");
    }
    // Its executor runs the encoders too, above the screen.
    let usb_spawner = midi::spawn(
        parts.usb,
        &EVENTS,
        programs,
        indicator_tx,
        &USB_AUDIO,
        &STATUS,
    );
    if usb_spawner.is_err() {
        defmt::error!("USB MIDI/audio task unavailable");
    }
    match storage::task::run_task(store, programs, &STATUS) {
        Ok(task) => spawner.spawn(task),
        Err(_) => defmt::error!("storage task unavailable"),
    }
    #[cfg(feature = "screen")]
    {
        use noctum_micro::ui;

        let (screen, encoder_pins) = ui::wire(parts.spi1, parts.dma2, parts.pins);
        let encoders = usb_spawner.ok().and_then(|spawner| {
            let task = ui::encoders::run_task(encoder_pins, &INPUTS).ok()?;
            spawner.spawn(task);
            Some(())
        });
        if encoders.is_none() {
            defmt::error!("encoders unavailable");
        }
        let links = ui::chimera::Links {
            status: &STATUS,
            mirror: &MIRROR,
            inputs: &INPUTS,
            events: &EVENTS,
            programs,
        };
        if ui::chimera::spawn(spawner, screen, links).is_err() {
            defmt::error!("screen task unavailable");
        }
    }

    defmt::info!(
        "initialized; player {} bytes, stack peak {} of {} bytes",
        size_of::<HardwarePlayer>(),
        stack::peak_bytes(),
        stack::size_bytes()
    );

    #[cfg(feature = "chimera-self-test")]
    noctum_micro::chimera::self_test::SelfTest::new(&EVENTS, programs, &METER, indicator_tx, chip)
        .run(
            #[cfg(feature = "screen")]
            &INPUTS,
        )
        .await;
    #[cfg(all(feature = "diagnostics", not(feature = "chimera-self-test")))]
    loop {
        embassy_time::Timer::after_secs(10).await;
        let window = METER.take();
        noctum_micro::chimera::meter::log("last 10 s", &window);
        defmt::info!(
            "stack peak {} of {} bytes",
            stack::peak_bytes(),
            stack::size_bytes()
        );
    }
    #[cfg(not(any(feature = "diagnostics", feature = "chimera-self-test")))]
    core::future::pending().await
}

/// Without a store the synth plays the factory patches: it needs no flash.
#[inline(never)]
fn open_store(
    flash: StoreFlash,
    slot: &'static mut MaybeUninit<PatchStore<StoreFlash>>,
) -> Option<&'static mut PatchStore<StoreFlash>> {
    match PatchStore::open(flash) {
        Ok(store) => Some(slot.write(store)),
        Err(error) => {
            defmt::error!("no user patches: {}", defmt::Debug2Format(&error));
            None
        }
    }
}

/// Reads the user patches into RAM and returns the program to start with: the
/// one chosen last, if it is still there.
#[inline(never)]
fn load_user_patches(
    store: Option<&mut PatchStore<StoreFlash>>,
    programs: &Programs<'_>,
) -> Program {
    let first = Program::Factory(0);
    let Some(store) = store else {
        return first;
    };
    let (loaded, failed) = programs.load_all(store);
    defmt::info!("{} user patches, {} unreadable", loaded, failed);
    let chosen = store.chosen();
    chosen
        .filter(|program| programs.contains(*program))
        .unwrap_or(first)
}
