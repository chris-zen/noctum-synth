#![no_std]
#![no_main]

use embassy_daisy::{Board, PwmChannels, PwmFrequency};
use embassy_stm32::interrupt::{self, InterruptExt, Priority};
use embassy_sync::channel::Channel;
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

use synth_core::{midi::clock::MidiClockMode, rate_adapter::RateAdapter};

use noctum_micro::{
    audio::{self, ControlQueue, HardwareSynth, PatchQueue, PerformanceQueue},
    diagnostics, fatal, indicator, midi,
    model::{CONTROL_DIVISOR, FILTER_OVERSAMPLING, FILTER_TYPE, REVERB, STAGED_TOPOLOGY_COMMIT},
    program, stack,
    ui::UiStatus,
    usb_audio,
};

const SAMPLE_RATE_HZ: f32 = usb_audio::SAMPLE_RATE_HZ as f32;
const FIRMWARE_MIDI_CLOCK_MODE: MidiClockMode = MidiClockMode::Off;

static ENGINE: StaticCell<HardwareSynth> = StaticCell::new();
static CONTROLS: ControlQueue = ControlQueue::new();
static PERFORMANCE: PerformanceQueue = PerformanceQueue::new();
static PATCHES: PatchQueue = Channel::new();
static PROGRAM_REQUESTS: program::ProgramStorageQueue = Channel::new();
static INDICATOR: indicator::Indicator = indicator::Indicator::new();
static USB_AUDIO: usb_audio::UsbAudioBuffer = usb_audio::UsbAudioBuffer::new();
static UI_STATUS: UiStatus = UiStatus::new();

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
    let effects_samples = RateAdapter::internal_sample_rate(SAMPLE_RATE_HZ) as usize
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
    // Before program storage and the screen: parts of both run from D2 SRAM.
    let mut qspi = embassy_daisy::qspi::QspiFlash::new(parts.qspi);
    if let Err(reason) = noctum_micro::memory::load_d2(&mut qspi, &mut core.SCB) {
        fatal(reason);
    }
    let (program_store, last_bank, engine) = bring_up_engine(qspi, effects_memory);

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

    match program::task::run_task(program_store, &PROGRAM_REQUESTS, &PATCHES) {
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
        &PATCHES,
        indicator_tx,
        &USB_AUDIO,
        &UI_STATUS,
    )
    .is_err()
    {
        fatal("failed to spawn audio task");
    }

    if midi::spawn(
        parts.usb,
        &CONTROLS,
        &PERFORMANCE,
        &PATCHES,
        &PROGRAM_REQUESTS,
        last_bank,
        indicator_tx,
        &USB_AUDIO,
        &UI_STATUS,
    )
    .is_err()
    {
        defmt::error!("USB MIDI/audio task unavailable; DAC remains active");
    }

    #[cfg(feature = "screen")]
    {
        use noctum_micro::{model::VOICE_PACKS, ui};

        let screen = ui::Screen::new(parts.spi1, parts.dma2, parts.pins);
        let voice_capacity = synth_core::VOICES_PER_BLOCK * VOICE_PACKS;
        if ui::spawn(spawner, screen, &UI_STATUS, voice_capacity).is_err() {
            defmt::error!("screen task unavailable");
        }
    }

    defmt::info!(
        "initialized; stack peak={} of {} bytes",
        stack::peak_bytes(),
        stack::size_bytes()
    );
    #[cfg(feature = "diagnostics")]
    loop {
        embassy_time::Timer::after_secs(10).await;
        defmt::info!(
            "stack peak={} of {} bytes",
            stack::peak_bytes(),
            stack::size_bytes()
        );
    }
    #[cfg(not(feature = "diagnostics"))]
    core::future::pending().await
}

/// Opens program storage and builds the engine in its static.
///
/// A plain function, not part of the async `main`: the async body keeps every
/// local in its statically allocated future, and the engine and a whole `Patch`
/// would then occupy DTCM for good. Here the patch is a stack temporary, and
/// the engine is built and configured where it lives instead of being copied
/// there.
#[inline(never)]
fn bring_up_engine(
    qspi: embassy_daisy::qspi::QspiFlash,
    effects_memory: &'static mut [f32],
) -> (
    program::store::ProgramStore<embassy_daisy::qspi::QspiFlash>,
    u8,
    &'static mut HardwareSynth,
) {
    let (program_store, initial_patch, last_bank) = program::init(qspi);
    let Some(slot) = ENGINE.try_uninit() else {
        fatal("synth engine already initialized");
    };
    // Built in place: an engine-sized temporary here would add its size to
    // the boot stack peak.
    let Ok(engine) = HardwareSynth::init_in_place(slot, SAMPLE_RATE_HZ, effects_memory) else {
        fatal("invalid synth effects-memory layout");
    };
    engine.set_filter_type(FILTER_TYPE);
    engine.set_filter_oversampling(FILTER_OVERSAMPLING);
    engine.set_midi_clock_mode(FIRMWARE_MIDI_CLOCK_MODE);
    engine.set_control_divisor(CONTROL_DIVISOR);
    engine.set_staged_topology_commit(STAGED_TOPOLOGY_COMMIT);
    engine.set_reverb_algorithm(REVERB);
    defmt::info!("reverb: {}", REVERB.name());
    engine.apply_patch(&initial_patch);
    (program_store, last_bank, engine)
}
