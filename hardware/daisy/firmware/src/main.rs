#![no_std]
#![no_main]

use embassy_daisy::{Board, PwmChannels, PwmFrequency};
use embassy_stm32::interrupt::{self, InterruptExt, Priority};
use embassy_sync::channel::Channel;
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

use noctum_core::rate_adapter::RateAdapter;
use noctum_hesper::instrument::ProgramPatterns;
use noctum_hesper_panel::{PatchMirror, UiStatus};

#[cfg(feature = "test-pattern")]
use noctum_micro::test_pattern;
use noctum_micro::{
    audio::{self, ControlQueue, HardwareSynth, PerformanceQueue},
    diagnostics, fatal, indicator, midi, program,
    program_queue::{PROGRAM_PATTERNS, ProgramQueue},
    stack, usb_audio,
};

static ENGINE: StaticCell<HardwareSynth> = StaticCell::new();
static CONTROLS: ControlQueue = ControlQueue::new();
static PERFORMANCE: PerformanceQueue = PerformanceQueue::new();
static PROGRAMS: ProgramQueue = ProgramQueue::new();
static PROGRAM_REQUESTS: program::ProgramStorageQueue = Channel::new();
static INDICATOR: indicator::Indicator = indicator::Indicator::new();
static USB_AUDIO: usb_audio::UsbAudioBuffer = usb_audio::UsbAudioBuffer::new();
static UI_STATUS: UiStatus = UiStatus::new();
static PATCH_MIRROR: PatchMirror = PatchMirror::new();
static PROGRAM_NAMES: program::ProgramNames = program::ProgramNames::new();
#[cfg(feature = "screen")]
static ENCODER_INPUTS: noctum_micro::ui::encoders::InputQueue = Channel::new();

#[embassy_executor::main]
async fn main(spawner: embassy_executor::Spawner) {
    stack::paint();
    defmt::info!("initializing Daisy Seed 1.1");

    diagnostics::init();

    let Some(mut core) = cortex_m::Peripherals::take() else {
        fatal("Cortex-M peripherals already initialized");
    };
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    // Do not inherit cache state from whichever bootloader version launched
    // us. SDRAM initialization tests physical memory before the BSP installs
    // its own MPU regions and re-enables D-cache.
    core.SCB.disable_dcache(&mut core.CPUID);
    core.SCB.enable_icache();

    let parts = match Board::take() {
        Ok(parts) => parts,
        Err(_) => fatal("Daisy board already initialized"),
    };
    let mut sdram = match parts
        .sdram
        .init(&mut core.MPU, &mut core.SCB, &mut core.CPUID)
    {
        Ok(sdram) => sdram,
        Err(_) => fatal("SDRAM data/address-line test failed"),
    };
    // One second of float delay history per stereo channel at the internal DSP
    // rate, which is below the output rate in the downsampling builds. The
    // buffer remains a shared pool because only one effect is active per layer.
    let effects_samples = RateAdapter::internal_sample_rate(audio::SAMPLE_RATE_HZ) as usize
        * 2
        * noctum_micro::model::LAYERS;
    let effects_memory = match sdram.allocate_f32(effects_samples) {
        Ok(memory) => memory,
        Err(_) => fatal("SDRAM effects allocation failed"),
    };
    defmt::info!(
        "initialized SDRAM; reserved {} effect samples",
        effects_samples
    );
    for _ in 0..PROGRAM_PATTERNS {
        let Ok(slot) = sdram.allocate() else {
            fatal("SDRAM pattern allocation failed");
        };
        PROGRAMS.give_back(ProgramPatterns::init_in_place(slot));
    }
    // Before program storage and the screen: parts of both run from D2 SRAM.
    let mut qspi = embassy_daisy::qspi::QspiFlash::new(parts.qspi);
    // The bootloader may leave the flash chip asleep or protected.
    qspi.prepare_storage();
    if let Err(reason) = noctum_micro::memory::load_d2(&mut qspi, &mut core.SCB) {
        fatal(reason);
    }
    let (program_store, last_bank, engine) = bring_up_engine(qspi, effects_memory);
    #[cfg(feature = "test-pattern")]
    test_pattern::start(engine, &PROGRAMS);

    let pwm_channels = PwmChannels::new(parts.tim3, PwmFrequency::khz(1));
    let status_led = parts.user_led_pin.into_pwm_led(pwm_channels.ch2);
    let (indicator_tx, indicator_rx) = INDICATOR.split();
    match indicator::run_task(status_led, indicator_rx) {
        Ok(task) => spawner.spawn(task),
        Err(_) => defmt::error!("status LED task unavailable"),
    }
    #[cfg(feature = "diagnostics")]
    match diagnostics::run_task() {
        Ok(task) => spawner.spawn(task),
        Err(_) => defmt::error!("diagnostics task unavailable"),
    }

    match program::task::run_task(
        program_store,
        &PROGRAM_REQUESTS,
        &PROGRAMS,
        &PROGRAM_NAMES,
        &UI_STATUS,
    ) {
        Ok(task) => spawner.spawn(task),
        Err(_) => fatal("program storage task unavailable"),
    }

    // Hardware DMA/USB handlers stay at P0. Audio rendering runs at P1, and
    // USB class/packet work runs at P2 so both preempt thread-mode diagnostics.
    interrupt::I2C4_EV.set_priority(Priority::P1);
    interrupt::I2C4_ER.set_priority(Priority::P2);
    if audio::spawn(
        parts.audio,
        engine,
        &CONTROLS,
        &PERFORMANCE,
        &PROGRAMS,
        indicator_tx,
        &USB_AUDIO,
        &UI_STATUS,
        &PATCH_MIRROR,
    )
    .is_err()
    {
        fatal("failed to spawn audio task");
    }

    // Its executor runs the encoders too, above the screen.
    let usb_spawner = midi::spawn(
        parts.usb,
        &CONTROLS,
        &PERFORMANCE,
        &PROGRAMS,
        &PROGRAM_REQUESTS,
        last_bank,
        indicator_tx,
        &USB_AUDIO,
        &UI_STATUS,
    );
    if usb_spawner.is_err() {
        defmt::error!("USB MIDI/audio task unavailable; DAC remains active");
    }

    #[cfg(feature = "screen")]
    {
        use noctum_micro::{model::VOICE_PACKS, ui};

        let (screen, encoder_pins) = ui::wire(parts.spi1, parts.dma2, parts.pins);
        let encoders = usb_spawner.ok().and_then(|spawner| {
            let task = ui::encoders::run_task(encoder_pins, &ENCODER_INPUTS).ok()?;
            spawner.spawn(task);
            Some(())
        });
        if encoders.is_none() {
            defmt::error!("encoders unavailable");
        }
        let links = ui::Links {
            status: &UI_STATUS,
            mirror: &PATCH_MIRROR,
            inputs: &ENCODER_INPUTS,
            controls: &CONTROLS,
            programs: &PROGRAM_REQUESTS,
            names: &PROGRAM_NAMES,
        };
        let voice_capacity = noctum_core::VOICES_PER_BLOCK * VOICE_PACKS;
        if ui::spawn(spawner, screen, links, voice_capacity).is_err() {
            defmt::error!("screen task unavailable");
        }
    }

    defmt::info!(
        "initialized; stack peak={} of {} bytes",
        stack::peak_bytes(),
        stack::size_bytes()
    );
    // From here on the peak is that of playing, not of the start-up.
    #[cfg(feature = "test-pattern")]
    cortex_m::interrupt::free(|_| stack::paint());
    #[cfg(any(feature = "diagnostics", feature = "test-pattern"))]
    loop {
        embassy_time::Timer::after_secs(10).await;
        #[cfg(feature = "test-pattern")]
        test_pattern::queue_program(&PROGRAMS);
        defmt::info!(
            "stack peak={} of {} bytes",
            stack::peak_bytes(),
            stack::size_bytes()
        );
    }
    #[cfg(not(any(feature = "diagnostics", feature = "test-pattern")))]
    core::future::pending().await
}

/// Builds the engine in its static, and then opens program storage.
///
/// A plain function, not part of the async `main`: the async body keeps every
/// local in its statically allocated future, and the engine and a whole `Patch`
/// would then occupy DTCM for good. Both steps need much stack, so the first is
/// over before the second starts.
#[inline(never)]
fn bring_up_engine(
    qspi: embassy_daisy::qspi::QspiFlash,
    effects_memory: &'static mut [f32],
) -> (
    program::store::ProgramStore<embassy_daisy::qspi::QspiFlash>,
    u8,
    &'static mut HardwareSynth,
) {
    let Some(slot) = ENGINE.try_uninit() else {
        fatal("synth engine already initialized");
    };
    let engine = audio::init_engine(slot, effects_memory);
    let Some(patterns) = PROGRAMS.take_patterns() else {
        fatal("no pattern memory");
    };
    let (program_store, last_bank) = program::init(qspi, engine, patterns);
    (program_store, last_bank, engine)
}
