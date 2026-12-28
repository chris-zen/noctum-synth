//! Hands what the synth is playing from the audio task to the screen.
//!
//! The audio task owns the engine, so the screen works on a copy.

use noctum_core::{ControlMessage, midi::clock::MidiClockMode};
use noctum_panel::{Mirror, UiStatus};
use noctum_selkie::{GlobalParam, Patch};

/// What the screen shows of the synth.
pub struct Snapshot {
    pub patch: Patch,
    /// Whether the tempo comes from MIDI clock.
    pub clock: MidiClockMode,
    /// Whether the sequencer's transport is on.
    pub running: bool,
}

/// The slot with what the screen shows. A [`Feed`] is the audio task's side of
/// it.
pub type PatchMirror = Mirror<Snapshot>;

/// What the audio task remembers for the screen.
pub struct Feed {
    /// Something changed since the last copy.
    dirty: bool,
    /// The clock mode of the last copy. A firmware may change it by itself.
    clock: MidiClockMode,
    /// The transport of the last copy, which MIDI may start and stop.
    running: bool,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            dirty: true,
            clock: MidiClockMode::Off,
            running: false,
        }
    }
}

impl Feed {
    /// Takes note of a command on its way to the engine.
    pub fn observe(&mut self, command: impl Into<ControlMessage>, status: &UiStatus) {
        let command = command.into();
        match command {
            ControlMessage::SetParam { .. }
            | ControlMessage::SetModulation { .. }
            | ControlMessage::SetModulationSource { .. }
            | ControlMessage::SetModulationDestination { .. }
            | ControlMessage::SetModulationAmount { .. } => {
                status.mark_edited();
                self.dirty = true;
            }
            ControlMessage::SetGlobalParam { param, value } => {
                if let Some(GlobalParam::MasterVolume(gain)) = GlobalParam::from_index(param, value)
                {
                    status.set_master_volume(gain);
                }
            }
            _ => {}
        }
    }

    /// A new patch is playing.
    pub fn program_changed(&mut self) {
        self.dirty = true;
    }

    /// Copies the patch into `mirror`, if something changed and the screen has
    /// read the last copy.
    pub fn publish(
        &mut self,
        mirror: &PatchMirror,
        status: &UiStatus,
        patch: &Patch,
        clock: MidiClockMode,
        running: bool,
    ) {
        if !self.dirty && clock == self.clock && running == self.running {
            return;
        }
        status.set_running(running);
        self.clock = clock;
        self.running = running;
        self.dirty = !mirror.write(|slot| {
            *slot = Some(Snapshot {
                patch: *patch,
                clock,
                running,
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::{ControlMessage, control::LayerTarget, midi::clock::MidiClockMode};
    use noctum_panel::UiStatus;
    use noctum_selkie::{ParamId, Patch};

    use crate::mirror::{Feed, PatchMirror};

    #[test]
    fn a_copy_is_made_once_per_change_and_waits_for_the_reader() {
        let (mirror, mut feed, status) = (PatchMirror::new(), Feed::default(), UiStatus::new());
        let mut patch = Patch::DEFAULT;
        let publish = |feed: &mut Feed, patch: &Patch, clock| {
            feed.publish(&mirror, &status, patch, clock, false);
        };
        let read = || {
            let mut read = None;
            mirror.read(|snapshot| read = Some((snapshot.patch.arp.enabled, snapshot.clock)));
            read
        };
        let off = MidiClockMode::Off;
        assert_eq!(read(), None);

        publish(&mut feed, &patch, off);
        patch.arp.enabled = true;
        feed.observe(
            ControlMessage::SetParam {
                target: LayerTarget::Edit,
                param: ParamId::ArpEnabled.index(),
                value: 1.0,
            },
            &status,
        );
        assert!(status.program().edited);
        // The first copy has not been read: the new one waits.
        publish(&mut feed, &patch, off);
        assert_eq!(read(), Some((false, off)));
        publish(&mut feed, &patch, off);
        assert_eq!(read(), Some((true, off)));

        publish(&mut feed, &patch, off);
        assert_eq!(read(), None);
        publish(&mut feed, &patch, MidiClockMode::Slave);
        assert_eq!(read(), Some((true, MidiClockMode::Slave)));
        // So does the transport, which MIDI starts and stops by itself.
        feed.publish(&mirror, &status, &patch, MidiClockMode::Slave, true);
        assert_eq!(read(), Some((true, MidiClockMode::Slave)));
    }
}
