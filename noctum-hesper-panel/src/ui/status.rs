//! What the screen reports, written by the real-time tasks.

use core::{
    ops::Deref,
    sync::atomic::{AtomicU32, Ordering},
};

use noctum_hesper::instrument::{
    ControlMessage, GlobalParam, changes_program, master_volume_from_step, master_volume_step,
};
use noctum_panel::status;

use crate::ui::pattern::Playback;

/// Master Volume steps up to here, -24 dB, are shown in the status bar.
const QUIET_STEP: u8 = 31;
const RUNNING: u32 = 1;
/// The step of the first lane, plus one so that zero means none, starts at this bit.
const STEP_SHIFT: u32 = 8;

/// The shared [`UiStatus`](status::UiStatus), with the steps of the sequencer's
/// lanes. Every writer only stores, so none of them ever waits for the screen.
pub struct UiStatus {
    shared: status::UiStatus,
    /// The sequencer of the edit layer: whether it runs and the first lane's
    /// step, in one word so that they belong together.
    playback: AtomicU32,
    /// The steps of the other lanes, a byte each, stored like the first.
    lane_steps: AtomicU32,
}

impl UiStatus {
    pub const fn new() -> Self {
        Self {
            shared: status::UiStatus::new(),
            playback: AtomicU32::new(0),
            lane_steps: AtomicU32::new(0),
        }
    }

    pub fn set_playback(&self, playback: Playback) {
        let [first, others @ ..] = playback.steps;
        let mut bits = u32::from(plus_one(first)) << STEP_SHIFT;
        if playback.running {
            bits |= RUNNING;
        }
        self.playback.store(bits, Ordering::Relaxed);
        self.lane_steps
            .store(u32::from_le_bytes(others.map(plus_one)), Ordering::Relaxed);
        self.shared.set_running(playback.running);
    }

    pub fn playback(&self) -> Playback {
        let bits = self.playback.load(Ordering::Relaxed);
        let first = (bits >> STEP_SHIFT) as u8;
        let [second, third, fourth, fifth] = self.lane_steps.load(Ordering::Relaxed).to_le_bytes();
        Playback {
            running: bits & RUNNING != 0,
            steps: [first, second, third, fourth, fifth].map(|step| step.checked_sub(1)),
        }
    }

    /// Takes note of a command on its way to the engine. Says whether it
    /// changes the patch.
    pub fn observe(&self, command: impl Into<ControlMessage>) -> bool {
        let command = command.into();
        if let Some(GlobalParam::MasterVolume(gain)) = GlobalParam::from_message(&command) {
            self.shared.set_master_volume(gain);
        }
        let changes = changes_program(&command);
        if changes {
            self.shared.mark_edited();
        }
        changes
    }
}

impl Default for UiStatus {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for UiStatus {
    type Target = status::UiStatus;

    fn deref(&self) -> &Self::Target {
        &self.shared
    }
}

/// A step as stored: plus one, so that zero means none.
fn plus_one(step: Option<u8>) -> u8 {
    step.map_or(0, |step| step.saturating_add(1))
}

/// The gain of the step nearest to `gain`, if that is a very low one.
pub(crate) fn quiet_volume(gain: f32) -> Option<f32> {
    Some(master_volume_step(gain))
        .filter(|&step| step <= QUIET_STEP)
        .map(master_volume_from_step)
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::{GlobalParam, master_volume_from_step};
    use noctum_panel::status::StatusReader;

    use crate::ui::{
        pattern::Playback,
        status::{UiStatus, quiet_volume},
    };

    #[test]
    fn only_a_very_low_master_volume_is_shown() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4, quiet_volume);
        assert_eq!(reader.read(&status).quiet_volume, None);
        for (step, shown) in [(32, None), (31, Some(31)), (0, Some(0)), (127, None)] {
            let gain = master_volume_from_step(step);
            status.observe(GlobalParam::MasterVolume(gain));
            let shown = shown.map(master_volume_from_step);
            assert_eq!(reader.read(&status).quiet_volume, shown, "step {step}");
        }
    }

    #[test]
    fn playback_comes_back_as_stored_and_lights_the_icon() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4, quiet_volume);
        assert_eq!(status.playback(), Playback::default());
        assert!(!reader.read(&status).playing);

        let playback = Playback {
            running: true,
            steps: [Some(63), Some(0), None, Some(15), Some(7)],
        };
        status.set_playback(playback);
        assert_eq!(status.playback(), playback);
        assert!(reader.read(&status).playing);
    }
}
