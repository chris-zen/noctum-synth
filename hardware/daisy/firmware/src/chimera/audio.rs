//! Renders Chimera on an interrupt executor above everything but the DMA and
//! USB interrupts, one block of the codec at a time.

use core::mem::MaybeUninit;

use cortex_m::peripheral::DWT;
use embassy_daisy::audio::{Audio, AudioResources, BLOCK_LENGTH, Block, Error as AudioError};
use embassy_executor::{InterruptExecutor, SpawnError};
use embassy_futures::yield_now;
use embassy_stm32::interrupt;
use embassy_time::Timer;

use synth_chimera::{SynthEngine, delay_memory_len};
use synth_chimera_panel::{Feed, PatchMirror};
use synth_panel::UiStatus;

use crate::{
    audio::{BLOCK_CYCLE_BUDGET, QUEUE_SPACE, SAMPLE_RATE_HZ, copy_output, fade_stereo_to_silence},
    chimera::{
        meter::{BlockReport, Meter},
        player::{BLOCK_SAMPLES, Change, Player},
        program::{Program, Programs},
        queue::EventQueue,
        sequences::FactoryBanks,
        storage::hardware::CAN_WRITE,
    },
    fatal, indicator,
    usb_audio::UsbAudioBuffer,
};

/// Samples of SDRAM that [`init_player`] takes. All of it goes there: the data
/// cache makes up for that, and having the voice's tenth in DTCM gains nothing.
pub const DELAY_SAMPLES: usize = delay_memory_len(SAMPLE_RATE_HZ);

/// What a block may take, events and all: 8,000 cycles a sample of the 10,000 it
/// has. The rest is for the interrupts above this task, USB and the screen.
pub const MOST_CYCLES: u32 = BLOCK_CYCLE_BUDGET / 10 * 8;
/// What rendering takes at its most, with the copies to codec, USB and screen:
/// 236,224 cycles in `bench-chimera` for the dearest case with a full pattern,
/// with both effects on, and about 9,000 for the copies. See PERFORMANCE.md.
const WORST_RENDER_CYCLES: u32 = 245_000;
/// What the events of a block may take before the last of them. Fixed, and not
/// what recent blocks have left: a program or a note among the events can make
/// this very block's rendering several times dearer than theirs was.
const EVENT_CYCLES: u32 = MOST_CYCLES - WORST_RENDER_CYCLES;

static EXECUTOR: InterruptExecutor = InterruptExecutor::new();

pub type HardwarePlayer = Player<'static, &'static mut [f32]>;

/// What the audio task shares with the others.
#[derive(Clone, Copy)]
pub struct Links {
    pub events: &'static EventQueue,
    pub usb_audio: &'static UsbAudioBuffer,
    pub meter: &'static Meter,
    pub indicator: indicator::Sender<'static>,
    /// What the front panel shows, and the copy of the patch for it.
    pub status: &'static UiStatus,
    pub mirror: &'static PatchMirror,
}

/// Builds the player in `slot`. That takes several times its size of stack, so
/// call it early.
#[inline(never)]
pub fn init_player(
    slot: &'static mut MaybeUninit<HardwarePlayer>,
    delay_memory: &'static mut [f32],
    programs: &'static Programs<'static>,
    banks: FactoryBanks,
    program: Program,
) -> &'static mut HardwarePlayer {
    match SynthEngine::new(SAMPLE_RATE_HZ, delay_memory) {
        Ok(engine) => slot.write(Player::new(engine, programs, banks, program)),
        Err(_) => fatal("Chimera's delay memory is too short"),
    }
}

pub fn spawn(
    resources: AudioResources,
    player: &'static mut HardwarePlayer,
    links: Links,
) -> Result<(), SpawnError> {
    EXECUTOR
        .start(interrupt::I2C3_EV)
        .spawn(run_task(resources, player, links)?);
    Ok(())
}

#[embassy_executor::task]
async fn run_task(
    resources: AudioResources,
    player: &'static mut HardwarePlayer,
    links: Links,
) -> ! {
    const { assert!(BLOCK_SAMPLES == 2 * BLOCK_LENGTH) };

    let mut audio = match Audio::output(resources) {
        Ok(audio) => audio,
        Err(error) => unavailable(error).await,
    };
    yield_now().await;

    let mut output: Block = [(0.0, 0.0); BLOCK_LENGTH];
    let mut samples = [0.0; BLOCK_SAMPLES];
    let mut feed = Feed::default();
    if let Err(error) = audio.start(&output).await {
        unavailable(error).await;
    }

    loop {
        if let Err(error) = audio.transfer(&output).await {
            links.meter.xrun();
            links.indicator.notify_xrun();
            fade_stereo_to_silence(&mut output);
            // The first two have set themselves right again.
            if !matches!(
                error,
                AudioError::SaiReceive(_) | AudioError::SaiTransmit(_)
            ) {
                Timer::after_millis(1).await;
            }
            continue;
        }

        let started = DWT::cycle_count();
        let events = player.take_events(
            links.events,
            || DWT::cycle_count().wrapping_sub(started) < EVENT_CYCLES,
            |change| report(change, &mut feed, links.status),
        );
        if events > 0 {
            QUEUE_SPACE.signal(());
        }
        player.render(&mut samples);
        copy_output(&samples, &mut output);
        links.usb_audio.push_block(&output);
        if cfg!(feature = "screen") {
            let engine = player.engine();
            let voices = engine.active_voice_count();
            links.status.set_voices(voices);
            links.status.set_voice_mask((1 << voices.min(31)) - 1);
            links.status.add_output(&output);
            feed.publish(
                links.mirror,
                links.status,
                engine.patch(),
                engine.midi_clock_mode(),
                engine.sequencer_running(),
            );
        }
        if cfg!(feature = "chimera-silent-codec") {
            output.fill((0.0, 0.0));
        }
        let finished = DWT::cycle_count();
        if cfg!(feature = "screen") {
            let cycles = finished.wrapping_sub(started);
            links.status.add_load(cycles, BLOCK_CYCLE_BUDGET);
        }
        links.meter.block(&BlockReport {
            cycles: finished.wrapping_sub(started),
            budget: BLOCK_CYCLE_BUDGET,
            events,
            samples: &samples,
            is_sounding: player.engine().is_sounding(),
            tempo_bpm: player.engine().tempo_bpm(),
        });
    }
}

/// Tells the front panel of a change to the sound.
fn report(change: Change, feed: &mut Feed, status: &UiStatus) {
    match change {
        Change::Control(message) => feed.observe(message, status),
        Change::Patch(program) => {
            feed.program_changed();
            match program {
                Some(program) => status.set_program(program.bank(), program.number()),
                None => status.clear_program(),
            }
        }
        // What plays is now that program. A build that cannot write leaves the
        // slot as it was.
        Change::Saved(slot) => {
            if CAN_WRITE {
                let program = Program::User(slot);
                status.set_program(program.bank(), program.number());
            }
        }
    }
}

async fn unavailable(error: AudioError) -> ! {
    defmt::error!("no audio: {=str}", error.category());
    loop {
        Timer::after_secs(3_600).await;
    }
}

// I2C3 is not used by the Daisy BSP; its event vector runs this executor. The
// Rev2 firmware's are I2C4's.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
unsafe extern "C" fn I2C3_EV() {
    unsafe { EXECUTOR.on_interrupt() }
}
