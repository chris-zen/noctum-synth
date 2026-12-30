//! Talos's hardware at the MIDI output, and [`Control`], which plays it together with
//! the engine.
//!
//! The hardware is told by the controllers that `noctum_talos::midi` gives it: the
//! levels of the voices and the volume. The other parameters have none, so nothing is
//! sent for them. Which controllers the user's own device turns the knobs with here
//! ([`crate::midi::CcMap`]) does not count.

use noctum_core::midi::clock::MidiClockMode;
use noctum_core::midi::nrpn::ParamSend;
use noctum_desktop_core::midi::{MidiOutputHandle, MidiOutputState};
use noctum_talos::midi::param_messages;
use noctum_talos::{
    Kit, ParamId, Program, VOICES, VoiceParam,
    midi::{ALL_SOUND_OFF, FIRST_KNOB, VOLUME},
};

use crate::engine::EngineControl;

pub(crate) type Output = MidiOutputHandle<Wanted>;

/// What the hardware is to sound like when it connects, and what it holds.
pub struct Wanted {
    kit: Kit,
    volume: f32,
    /// The note that each pad started, as the voice may have another one by its end.
    pads: [Option<u8>; VOICES],
    /// How a change in the app is sent.
    send: ParamSend,
}

/// An output that is not connected.
pub(crate) fn output() -> Output {
    let wanted = Wanted {
        kit: Kit::default(),
        volume: 1.0,
        pads: [None; VOICES],
        send: ParamSend::default(),
    };
    MidiOutputHandle::new(wanted, |state| {
        let (kit, volume) = (state.ext.kit, state.ext.volume);
        send_kit(state, &kit);
        send_volume(state, volume);
        state.connection.is_some()
    })
}

/// Plays Talos from the app: the engine, and the hardware on the output. What comes
/// from the MIDI inputs goes to an [`EngineControl`] instead, and to the hardware only
/// if the input is forwarded.
#[derive(Clone)]
pub struct Control {
    pub(crate) engine: EngineControl,
    pub(crate) output: Output,
}

impl Control {
    /// The hardware gets the levels: no message has patterns.
    pub fn play_program(&self, program: &Program) {
        self.engine.play_program(program);
        self.send_kit(&program.kit);
    }

    /// Changes the kit alone, and a pattern plays on.
    pub fn play_kit(&self, kit: &Kit) {
        self.engine.play_kit(kit);
        self.send_kit(kit);
    }

    /// Tells the hardware alone.
    pub fn send_kit(&self, kit: &Kit) {
        send_kit(&mut self.output.lock(), kit);
    }

    pub fn set_param(&self, id: ParamId, value: f32) {
        self.engine.set_param(id, value);
        let mut state = self.output.lock();
        let (send, channel) = (state.ext.send, state.channel());
        param_messages(send, channel, id, value, |message| {
            state.send(&message);
        });
    }

    /// How a change in the app is sent from now on.
    pub fn set_param_send(&self, send: ParamSend) {
        self.output.lock().ext.send = send;
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.engine.set_master_volume(volume);
        send_volume(&mut self.output.lock(), volume);
    }

    /// As the master, the output gets a clock at the tempo of the kit.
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

    /// Hits a pad. The output gets the note of its voice in `kit`.
    pub fn press(&self, kit: &Kit, voice: usize, velocity: f32) {
        let Some(settings) = kit.voices.get(voice) else {
            return;
        };
        self.release(voice);
        self.engine.pad(voice, Some(velocity));
        self.output.lock().ext.pads[voice] = Some(settings.note);
        self.output.send_note_on(settings.note, data_byte(velocity));
    }

    pub fn release(&self, voice: usize) {
        let mut state = self.output.lock();
        let held = state.ext.pads.get_mut(voice).and_then(Option::take);
        drop(state);
        if let Some(note) = held {
            self.engine.pad(voice, None);
            self.output.send_note_off(note);
        }
    }

    /// Stops the pattern and cuts off all that sounds, whoever plays it.
    pub fn stop_all(&self) {
        self.engine.panic();
        self.output.release_all();
        let mut state = self.output.lock();
        state.ext.pads = [None; VOICES];
        let channel = state.channel();
        drop(state);
        self.output.send_raw(&[0xb0 | channel, ALL_SOUND_OFF, 0]);
    }

    /// What the hardware gets when it connects from now on, and the tempo of its clock.
    /// It is told nothing.
    pub fn follow(&self, kit: &Kit, volume: f32) {
        let mut state = self.output.lock();
        state.ext.kit = *kit;
        state.ext.volume = volume;
        state.master_bpm = kit.bpm;
    }
}

/// Tells the hardware the levels of the voices.
fn send_kit(state: &mut MidiOutputState<Wanted>, kit: &Kit) {
    for voice in 0..VOICES as u8 {
        let level = kit.param(ParamId::Voice(voice, VoiceParam::Level));
        send_controller(state, FIRST_KNOB + voice, data_byte(level));
    }
}

fn send_volume(state: &mut MidiOutputState<Wanted>, volume: f32) {
    send_controller(state, VOLUME, data_byte(volume));
}

fn send_controller(state: &mut MidiOutputState<Wanted>, controller: u8, value: u8) {
    let status = 0xb0 | state.channel();
    state.send(&[status, controller, value]);
}

/// From 0 to 1, as a data byte.
fn data_byte(amount: f32) -> u8 {
    (amount.clamp(0.0, 1.0) * 127.0).round() as u8
}

#[cfg(test)]
mod tests {
    use noctum_core::ControlMessage;
    use noctum_desktop_core::midi::offline::{OfflinePorts, PortEvent};
    use noctum_talos::midi::{PatternChange, decode, default_knob};

    use crate::engine::EngineBridge;

    use noctum_talos::{KitParam, midi::controller_of};

    use super::*;

    const HARDWARE: &str = "Talos Mini";

    /// The hardware makes of the bytes what was sent, as close as a controller can say.
    #[test]
    fn the_hardware_understands_the_levels_and_a_change_is_sent() {
        let (control, ports) = connected();
        let mut kit = Kit::default();
        for (step, voice) in kit.voices.iter_mut().enumerate() {
            voice.level = step as f32 / 8.0;
        }
        control.play_kit(&kit);
        let mut heard = Kit::default();
        let messages = sent(&ports);
        assert_eq!(messages.len(), VOICES);
        for message in messages {
            let message = decode(&message, PatternChange::LoopEnd, default_knob);
            let Some(ControlMessage::SetParam { param, value, .. }) = message else {
                panic!("{message:?}");
            };
            heard.set_param(ParamId::from_index(param).unwrap(), value);
        }
        for (heard, kit) in heard.voices.iter().zip(&kit.voices) {
            assert!((heard.level - kit.level).abs() < 0.005);
        }
        for id in ParamId::all() {
            control.set_param(id, id.spec().max);
            let expected = if controller_of(id).is_some() { 1 } else { 4 };
            assert_eq!(sent(&ports).len(), expected, "{id:?}");
        }
        control.set_param_send(ParamSend::Off);
        control.set_param(ParamId::Kit(KitParam::Drive), 1.0);
        assert_eq!(sent(&ports), [[0; 3]; 0]);
    }

    #[test]
    fn it_gets_the_levels_and_the_volume_once_when_it_connects() {
        let ports = OfflinePorts::install();
        ports.plug(HARDWARE);
        let control = control();
        let mut kit = Kit::default();
        kit.voices[0].level = 1.0;
        control.play_kit(&kit);
        control.follow(&kit, 0.0);
        control.output.lock().set_channel(2);
        assert_eq!(sent(&ports), [[0; 3]; 0]);

        control.output.connect(Some(HARDWARE));
        let sent = sent(&ports);
        assert_eq!(sent.len(), VOICES + 1);
        assert_eq!(sent[0], [0xb2, 70, 127]);
        assert_eq!(sent[VOICES], [0xb2, 7, 0]);
    }

    /// Also if the voice got another one in between.
    #[test]
    fn a_pad_ends_the_note_that_it_started() {
        let (control, ports) = connected();
        let mut kit = Kit::default();
        control.press(&kit, 0, 1.0);
        kit.voices[0].note = 60;
        control.release(0);
        control.release(0);
        assert_eq!(sent(&ports), [[0x90, 36, 127], [0x80, 36, 0]]);
        control.press(&kit, 1, 0.5);
        control.stop_all();
        control.release(1);
        assert_eq!(
            sent(&ports),
            [[0x90, 38, 64], [0x80, 38, 0], [0xb0, 120, 0]]
        );
    }

    fn control() -> Control {
        Control {
            engine: EngineBridge::new().control,
            output: output(),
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
