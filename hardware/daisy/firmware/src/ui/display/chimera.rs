//! Chimera's screen task: it draws the panel and answers the encoders.

use core::{
    pin::Pin,
    sync::atomic::{AtomicU32, Ordering},
    task::{Context, Poll},
};

use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Instant, Ticker};

use synth_chimera_panel::{Buffers, Host, Panel, PatchMirror, REFRESH_MILLIS, UiStatus};
use synth_core::ControlMessage;

use crate::{
    chimera::{
        program::{Program, Programs},
        queue::{Event, EventQueue},
        storage::{SLOTS, hardware::CAN_WRITE},
    },
    ui::{
        display::{Lcd, Screen},
        encoders::InputQueue,
    },
};

/// How often the screen looks for changes.
const REFRESH: Duration = Duration::from_millis(REFRESH_MILLIS);
/// The bank of the user's slots, as Bank Select counts it.
const USER_BANK: u8 = 1;

/// Frames sent to the screen since the start, for the self-test.
pub static FRAMES: AtomicU32 = AtomicU32::new(0);
/// The longest a frame took to draw and send, in microseconds. Audio and USB
/// interrupt it, so it is longer than the drawing alone.
pub static WORST_FRAME_MICROS: AtomicU32 = AtomicU32::new(0);

/// What the screen task shares with the rest of the firmware.
#[derive(Clone, Copy)]
pub struct Links {
    pub status: &'static UiStatus,
    pub mirror: &'static PatchMirror,
    pub inputs: &'static InputQueue,
    pub events: &'static EventQueue,
    pub programs: &'static Programs<'static>,
}

/// Runs the screen on the thread-mode executor, below audio and USB.
pub fn spawn(
    spawner: Spawner,
    screen: Screen,
    links: Links,
) -> Result<(), embassy_executor::SpawnError> {
    spawner.spawn(run_task(screen, links)?);
    Ok(())
}

#[embassy_executor::task]
async fn run_task(screen: Screen, links: Links) {
    Placed(run(screen, links)).await;
}

/// Keeps the code of a future in this module, and so in D2 SRAM: the compiler
/// would else put all of the task into the executor's poll function, in AXI.
struct Placed<F>(F);

impl<F: Future> Future for Placed<F> {
    type Output = F::Output;

    #[inline(never)]
    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<F::Output> {
        // SAFETY: the future is pinned with its wrapper, and nothing moves it.
        unsafe { self.map_unchecked_mut(|placed| &mut placed.0) }.poll(context)
    }
}

async fn run(screen: Screen, links: Links) {
    let Some(mut lcd) = Lcd::open(screen).await else {
        return;
    };
    let mut panel = Panel::new("Chimera");
    // A build that only reads the flash has no Save to offer. Init comes with
    // it.
    if CAN_WRITE {
        panel = panel.with_program_actions();
    }
    let mut ticker = Ticker::every(REFRESH);
    let mut host = Queues(links);
    let mut saves = 0;
    loop {
        // Every refresh, and at once when an encoder moves.
        let woken = select(ticker.next(), links.inputs.ready_to_receive()).await;
        if matches!(woken, Either::First(()))
            && let Some(bar) = panel.tick(links.status)
        {
            lcd.send_status_bar(&bar).await;
        }
        // The synth's state first, so that the encoders act on the latest.
        panel.sync(links.mirror, links.status);
        while let Ok(input) = links.inputs.try_receive() {
            panel.handle(input, &mut host);
        }
        // A save has ended, whoever asked for it: names may have changed.
        let finished = links.programs.finished_saves();
        if finished != saves {
            saves = finished;
            for slot in 0..SLOTS as u8 {
                panel.forget_name(USER_BANK, slot);
            }
        }
        while let Some((bank, number)) = panel.missing_name() {
            let name = Program::from_bank(bank, number).and_then(|at| links.programs.name(at));
            panel.set_name(bank, number, name.as_deref().unwrap_or("Empty"));
        }
        let mut buffers = Buffers::default();
        if let Some(frame) = panel.frame(&mut buffers) {
            let started = Instant::now();
            lcd.send_frame(&frame).await;
            let micros = started.elapsed().as_micros() as u32;
            WORST_FRAME_MICROS.fetch_max(micros, Ordering::Relaxed);
            FRAMES.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The panel's requests go into the queue that MIDI uses.
struct Queues(Links);

impl Queues {
    fn send(&self, event: Event) -> bool {
        let accepted = self.0.events.send(event);
        if !accepted {
            defmt::warn!("front panel input dropped: queue full");
        }
        accepted
    }
}

impl Host for Queues {
    fn control(&mut self, command: ControlMessage) -> bool {
        self.send(Event::Control(command))
    }

    fn load_program(&mut self, bank: u8, program: u8) -> bool {
        Program::from_bank(bank, program).is_some_and(|program| self.send(Event::Program(program)))
    }

    fn save_program(&mut self, bank: u8, program: u8) -> bool {
        // The factory's are read-only.
        bank == USER_BANK
            && self
                .0
                .programs
                .ask_for_save(|| self.send(Event::Save(program)))
    }

    fn init_patch(&mut self) -> bool {
        self.send(Event::Init)
    }
}
