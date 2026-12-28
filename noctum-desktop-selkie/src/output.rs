//! Selkie's hardware at the MIDI output, and [`Control`], which plays it together with
//! the engine.
//!
//! The hardware is told by the controllers that `noctum_selkie::midi` gives it: the ten
//! knobs, Legato and the volume. The other parameters have none, so nothing is sent for
//! them. Which controllers the user's own device turns the knobs with here
//! ([`crate::midi::CcMap`]) does not count.

use noctum_core::midi::clock::MidiClockMode;
use noctum_desktop_core::midi::{MidiOutputHandle, MidiOutputState};
use noctum_selkie::{
    Multi, ParamId, Patch,
    midi::{ALL_SOUND_OFF, FIRST_KNOB, KNOBS, LEGATO_PEDAL, VOLUME},
};

use crate::engine::EngineControl;

/// How a System Exclusive message of Selkie begins, in the space for non-commercial use.
const SYSEX: [u8; 4] = [0xf0, 0x7d, b'C', b'H'];

pub(crate) type Output = MidiOutputHandle<Wanted>;

/// What the hardware is to sound like when it connects.
pub struct Wanted {
    patch: Patch,
    volume: f32,
}

/// An output that is not connected.
pub(crate) fn output() -> Output {
    let wanted = Wanted {
        patch: Patch::default(),
        volume: 1.0,
    };
    MidiOutputHandle::new(wanted, |state| {
        let (patch, volume) = (state.ext.patch, state.ext.volume);
        send_patch(state, &patch);
        send_volume(state, volume);
        state.connection.is_some()
    })
}

/// Whether the hardware reads this SysEx message. The one there is stores its sound.
pub(crate) fn is_own_sysex(message: &[u8]) -> bool {
    message.starts_with(&SYSEX)
}

/// Plays Selkie from the app: the engine, and the hardware on the output. What comes
/// from the MIDI inputs goes to an [`EngineControl`] instead, and to the hardware only
/// if the input is forwarded.
#[derive(Clone)]
pub struct Control {
    pub(crate) engine: EngineControl,
    pub(crate) output: Output,
    /// The layer that is edited. The hardware has the sound of the first only.
    pub(crate) edit: usize,
}

impl Control {
    /// The hardware gets the first sound: it has no layers and no sequencer.
    pub fn play_multi(&self, multi: &Multi) {
        self.engine.play_multi(multi);
        self.engine.set_edit_layer(self.edit);
        self.send_patch(&multi.layer(0).program);
    }

    /// Changes the sound of a layer alone, and a pattern plays on.
    pub fn play_patch(&self, layer: usize, patch: &Patch) {
        self.engine.play_patch(layer, patch);
        if layer == 0 {
            self.send_patch(patch);
        }
    }

    /// Tells the hardware alone.
    pub fn send_patch(&self, patch: &Patch) {
        send_patch(&mut self.output.lock(), patch);
    }

    /// Makes `layer` the edited one.
    pub fn select(&mut self, layer: usize) {
        self.edit = layer;
        self.engine.set_edit_layer(layer);
    }

    /// Sets a parameter of the edited layer.
    pub fn set_param(&self, id: ParamId, value: f32) {
        self.set_layer_param(self.edit, id, value);
    }

    pub fn set_layer_param(&self, layer: usize, id: ParamId, value: f32) {
        self.engine.set_param(layer, id, value);
        if layer == 0 || id == ParamId::Bpm {
            send_param(&mut self.output.lock(), id, value);
        }
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.engine.set_master_volume(volume);
        send_volume(&mut self.output.lock(), volume);
    }

    /// As the master, the output gets a clock at the tempo of the patch.
    pub fn set_midi_clock_mode(&self, mode: MidiClockMode) {
        self.engine.set_midi_clock_mode(mode);
        self.output.set_clock_mode(mode);
    }

    pub fn note_on(&self, note: u8, velocity: f32) {
        self.engine.note_on(note, velocity);
        self.output.send_note_on(note, data_byte(velocity));
    }

    pub fn note_off(&self, note: u8) {
        self.engine.note_off(note);
        self.output.send_note_off(note);
    }

    /// Lets go of all that is held and cuts off all that sounds, whoever plays it.
    pub fn stop_all(&self) {
        self.engine.panic();
        self.output.release_all();
        let channel = self.output.lock().channel();
        self.output.send_raw(&[0xb0 | channel, ALL_SOUND_OFF, 0]);
    }

    /// What the hardware gets when it connects from now on, and the tempo of its clock.
    /// It is told nothing.
    pub fn follow(&self, patch: &Patch, volume: f32) {
        let mut state = self.output.lock();
        state.ext.patch = *patch;
        state.ext.volume = volume;
        state.master_bpm = patch.clock.bpm;
    }
}

fn send_patch(state: &mut MidiOutputState<Wanted>, patch: &Patch) {
    for id in KNOBS.into_iter().chain([ParamId::PlayLegato]) {
        send_param(state, id, patch.param(id));
    }
}

fn send_param(state: &mut MidiOutputState<Wanted>, id: ParamId, value: f32) {
    if let Some(controller) = controller(id) {
        let spec = id.spec();
        let value = data_byte((value - spec.min) / (spec.max - spec.min));
        send_controller(state, controller, value);
    }
}

fn send_volume(state: &mut MidiOutputState<Wanted>, volume: f32) {
    send_controller(state, VOLUME, data_byte(volume));
}

fn send_controller(state: &mut MidiOutputState<Wanted>, controller: u8, value: u8) {
    let status = 0xb0 | state.channel();
    state.send(&[status, controller, value]);
}

/// What the hardware turns `id` with.
fn controller(id: ParamId) -> Option<u8> {
    if id == ParamId::PlayLegato {
        return Some(LEGATO_PEDAL);
    }
    let knob = KNOBS.iter().position(|knob| *knob == id)?;
    Some(FIRST_KNOB + knob as u8)
}

/// From 0 to 1, as a data byte.
fn data_byte(amount: f32) -> u8 {
    (amount.clamp(0.0, 1.0) * 127.0).round() as u8
}

#[cfg(test)]
mod tests {
    use noctum_core::ControlMessage;
    use noctum_desktop_core::midi::offline::{OfflinePorts, PortEvent};
    use noctum_selkie::midi::{decode, default_knob};

    use crate::engine::EngineBridge;

    use super::*;

    const HARDWARE: &str = "Selkie Micro";

    /// The hardware makes of the bytes what was sent, as close as a controller can say.
    #[test]
    fn the_hardware_understands_every_controller_that_is_sent() {
        let (control, ports) = connected();
        let mut patch = Patch::default();
        for (step, id) in KNOBS.into_iter().enumerate() {
            patch.set_param(id, step as f32 / 10.0);
        }
        patch.play.legato = true;
        control.play_patch(0, &patch);
        let mut heard = Patch::default();
        let sent = sent(&ports);
        assert_eq!(sent.len(), 11);
        for message in sent {
            decode(&message, default_knob, |message| {
                let ControlMessage::SetParam { param, value, .. } = message else {
                    panic!("{message:?}");
                };
                heard.set_param(ParamId::from_index(param).unwrap(), value);
            });
        }
        for id in ParamId::ALL {
            let difference = (heard.param(id) - patch.param(id)).abs();
            assert!(difference < 0.005, "{id:?}: {difference}");
        }
    }

    #[test]
    fn a_parameter_without_a_controller_is_not_sent() {
        let (control, ports) = connected();
        for id in ParamId::ALL {
            control.set_param(id, id.spec().max);
            let known = KNOBS.contains(&id) || id == ParamId::PlayLegato;
            assert_eq!(sent(&ports).len(), usize::from(known), "{id:?}");
        }
    }

    #[test]
    fn it_gets_the_patch_and_the_volume_once_when_it_connects() {
        let ports = OfflinePorts::install();
        ports.plug(HARDWARE);
        let control = control();
        let mut patch = Patch::default();
        patch.exciter.colour = 1.0;
        control.play_patch(0, &patch);
        control.follow(&patch, 0.0);
        control.output.lock().set_channel(2);
        assert_eq!(sent(&ports), [[0; 3]; 0]);

        control.output.connect(Some(HARDWARE));
        let sent = sent(&ports);
        assert_eq!(sent.len(), 12);
        assert_eq!(sent[0], [0xb2, 70, 127]);
        assert_eq!(sent[10..], [[0xb2, 68, 0], [0xb2, 7, 0]]);
    }

    #[test]
    fn stop_all_ends_notes_and_cuts_off_what_sounds() {
        let (control, ports) = connected();
        control.note_on(48, 0.5);
        control.note_on(50, 1.0);
        control.note_off(48);
        control.stop_all();
        control.note_off(50);
        assert_eq!(
            sent(&ports),
            [
                [0x90, 48, 64],
                [0x90, 50, 127],
                [0x80, 48, 0],
                [0x80, 50, 0],
                [0xb0, 120, 0],
            ]
        );
    }

    fn control() -> Control {
        Control {
            engine: EngineBridge::new().control,
            output: output(),
            edit: 0,
        }
    }

    /// With all told that it is told at first.
    fn connected() -> (Control, OfflinePorts) {
        let ports = OfflinePorts::install();
        ports.plug(HARDWARE);
        let control = control();
        assert!(control.output.connect(Some(HARDWARE)));
        ports.take_events();
        (control, ports)
    }

    fn sent(ports: &OfflinePorts) -> Vec<Vec<u8>> {
        let events = ports.take_events().into_iter();
        events
            .filter_map(|event| match event {
                PortEvent::Sent(_, message) => Some(message),
                _ => None,
            })
            .collect()
    }
}
