//! The Rev2's screen task: it draws the panel and answers the encoders.

use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Ticker, WithTimeout};

use synth_prophet::rev2::ControlMessage;
use synth_prophet_rev2_panel::{
    Host, Panel, PatchMirror, UiStatus,
    ui::{
        nav::{Buffers, Instrument},
        panel::REFRESH_MILLIS,
    },
};

use crate::{
    audio::ControlQueue,
    model::{LAYERS, NAME},
    program::{ProgramNames, ProgramStorageQueue, ProgramStorageRequest},
    ui::{
        display::{Lcd, Screen},
        encoders::InputQueue,
    },
};

/// How often the screen looks for changes.
const REFRESH: Duration = Duration::from_millis(REFRESH_MILLIS);
/// Longest wait for a program name; a flash save keeps the store busy.
const NAME_WAIT: Duration = Duration::from_millis(500);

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

#[embassy_executor::task]
async fn run_task(screen: Screen, links: Links, voice_capacity: usize) {
    let Some(mut lcd) = Lcd::open(screen).await else {
        return;
    };
    let mut panel = Panel::new(
        NAME,
        Instrument {
            voices: voice_capacity,
            layers: LAYERS,
        },
    );
    let mut ticker = Ticker::every(REFRESH);
    let mut host = Queues(links);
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
            lcd.send_frame(&frame).await;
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
