//! Writes to the flash, below everything that has a deadline: audio, USB and
//! their interrupts go on while the chip is busy. The other tasks of the thread
//! wait meanwhile, for up to a third of a second.

use embassy_futures::select::{Either3, select3};
use embassy_time::{Duration, Instant, Timer};

use noctum_panel::UiStatus;

use crate::{
    audio::QUEUE_SPACE,
    selkie::{
        program::{Program, Programs},
        storage::{
            PatchStore,
            hardware::{CAN_WRITE, StoreFlash},
        },
    },
};

/// How long a program has to stay before it is remembered for the next start,
/// so that stepping through many does not wear the flash.
const SETTLE_TIME: Duration = Duration::from_secs(2);
/// What the other tasks of the thread get between two saves: time to draw a
/// frame and to take the encoders' inputs.
const PAUSE: Duration = Duration::from_millis(50);

/// Without a store, since the chip did not answer, it only turns saves down.
#[embassy_executor::task]
pub async fn run_task(
    mut store: Option<&'static mut PatchStore<StoreFlash>>,
    programs: &'static Programs<'static>,
    status: &'static UiStatus,
) -> ! {
    let mut unsettled: Option<(Program, Instant)> = None;
    loop {
        let settled = async {
            match unsettled {
                Some((program, due)) => {
                    Timer::at(due).await;
                    program
                }
                None => core::future::pending().await,
            }
        };
        match select3(programs.wait_for_save(), programs.chosen.wait(), settled).await {
            Either3::First(()) => {
                let started = Instant::now();
                match programs.store_next_shown(store.as_deref_mut(), status) {
                    Some((slot, Ok(()))) => defmt::info!(
                        "saved user patch {} in {} ms",
                        slot,
                        started.elapsed().as_millis()
                    ),
                    Some((slot, Err(error))) => defmt::error!(
                        "user patch {} not saved: {}",
                        slot,
                        defmt::Debug2Format(&error)
                    ),
                    None => {}
                }
                // The USB reader may be waiting for room for one more.
                QUEUE_SPACE.signal(());
                // The next one may be waiting already.
                Timer::after(PAUSE).await;
            }
            Either3::Second(program) => {
                unsettled = CAN_WRITE.then(|| (program, Instant::now() + SETTLE_TIME));
            }
            Either3::Third(program) => {
                unsettled = None;
                // A save that failed leaves an empty slot empty: what was
                // remembered before stays.
                let store = store.as_mut().filter(|_| programs.contains(program));
                if let Some(Err(error)) = store.map(|store| store.choose(program)) {
                    defmt::error!(
                        "program for the next start not kept: {}",
                        defmt::Debug2Format(&error)
                    );
                }
            }
        }
    }
}
