//! What the bytes on the MIDI inputs mean to Chimera.

use std::{collections::BTreeMap, sync::Arc};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use synth_chimera::ParamId;
use synth_core::midi::clock::MidiRealtimeEvent;
use synth_desktop_core::midi::InputContext;

use crate::engine::EngineControl;

const MOD_WHEEL: u8 = 1;
const SUSTAIN_PEDAL: u8 = 64;
const LEGATO_PEDAL: u8 = 68;
const VOLUME: u8 = 7;
const ALL_SOUND_OFF: u8 = 120;
const RESET_CONTROLLERS: u8 = 121;
const ALL_NOTES_OFF: u8 = 123;
/// Controller of the first knob in the default map, the one many small
/// controllers give their first knob.
const FIRST_KNOB: u8 = 70;

/// The parameters that a controller can turn: the knobs, in the order of the
/// panel.
pub const KNOBS: [ParamId; 10] = [
    ParamId::ExciterColour,
    ParamId::ExciterShape,
    ParamId::ExciterContour,
    ParamId::ExciterLevel,
    ParamId::BodyStructure,
    ParamId::BodyBrightness,
    ParamId::BodyDamping,
    ParamId::BodyLevel,
    ParamId::PlayGlide,
    ParamId::PlayDamper,
];

/// The controller of each knob, by the knob's parameter key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CcMap(BTreeMap<String, u8>);

impl Default for CcMap {
    fn default() -> Self {
        Self(
            KNOBS
                .iter()
                .zip(FIRST_KNOB..)
                .map(|(id, cc)| (id.spec().key.to_owned(), cc))
                .collect(),
        )
    }
}

impl CcMap {
    pub fn controller(&self, id: ParamId) -> Option<u8> {
        self.0.get(id.spec().key).copied()
    }

    fn knob(&self, controller: u8) -> Option<ParamId> {
        KNOBS
            .into_iter()
            .find(|id| self.controller(*id) == Some(controller))
    }

    /// Gives `controller` to `id`, taking it from any other knob.
    fn assign(&mut self, id: ParamId, controller: u8) {
        self.0.retain(|_, taken| *taken != controller);
        self.0.insert(id.spec().key.to_owned(), controller);
    }
}

/// Whether `controller` has a fixed meaning and cannot be learnt.
fn is_reserved(controller: u8) -> bool {
    matches!(
        controller,
        MOD_WHEEL | VOLUME | SUSTAIN_PEDAL | LEGATO_PEDAL | ALL_SOUND_OFF..=127
    )
}

/// The 14 bits of the pitch wheel as -1 to 1, with 0 exactly in the middle.
fn bend_amount(position: i16) -> f32 {
    let offset = f32::from(position - 8_192);
    offset / if offset > 0.0 { 8_191.0 } else { 8_192.0 }
}

/// The MIDI clock or transport message that `message` is, if it is one.
fn realtime(message: &[u8], timestamp_micros: u64) -> Option<MidiRealtimeEvent> {
    match message {
        [0xf8] => Some(MidiRealtimeEvent::TimingClock { timestamp_micros }),
        [0xfa] => Some(MidiRealtimeEvent::Start),
        [0xfb] => Some(MidiRealtimeEvent::Continue),
        [0xfc] => Some(MidiRealtimeEvent::Stop),
        _ => None,
    }
}

/// What a controller changed, for the UI to show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiUpdate {
    Param(ParamId, f32),
    MasterVolume(f32),
    Learnt,
}

#[derive(Default)]
struct Shared {
    map: CcMap,
    learning: Option<ParamId>,
    updates: Vec<UiUpdate>,
}

/// The state every input callback shares with the UI.
#[derive(Clone)]
pub struct MidiState {
    control: EngineControl,
    shared: Arc<Mutex<Shared>>,
}

impl MidiState {
    /// A controller of `map` that has got a fixed meaning since it was learnt
    /// is taken from its knob.
    pub fn new(control: EngineControl, mut map: CcMap) -> Self {
        map.0.retain(|_, controller| !is_reserved(*controller));
        Self {
            control,
            shared: Arc::new(Mutex::new(Shared {
                map,
                ..Shared::default()
            })),
        }
    }

    pub fn map(&self) -> CcMap {
        self.shared.lock().map.clone()
    }

    pub fn reset_map(&self) {
        let mut shared = self.shared.lock();
        shared.map = CcMap::default();
        shared.learning = None;
    }

    /// The knob that takes the next controller that moves.
    pub fn learning(&self) -> Option<ParamId> {
        self.shared.lock().learning
    }

    pub fn learn(&self, id: Option<ParamId>) {
        self.shared.lock().learning = id;
    }

    pub fn take_updates(&self) -> Vec<UiUpdate> {
        std::mem::take(&mut self.shared.lock().updates)
    }

    /// The handler for one input port.
    pub fn handler(&self, context: InputContext) -> impl FnMut(u64, &[u8]) + Send + 'static {
        let state = self.clone();
        move |timestamp_micros, message| {
            if let Some(event) = realtime(message, timestamp_micros) {
                // Only the port chosen as the clock source, and only while the
                // clock is followed.
                if context.flags.clock() && context.clock_mode.get().receives_clock() {
                    state.control.midi_realtime(event);
                }
            } else if context.flags.control() && context.flags.accepts_channel(message) {
                state.handle(message);
            }
        }
    }

    /// The synth is mono, so polyphonic aftertouch counts as that of the
    /// channel.
    fn handle(&self, message: &[u8]) {
        let (status, first, second) = match *message {
            // Channel aftertouch has one byte of data.
            [status, pressure] if status & 0xf0 == 0xd0 => (status, pressure, 0),
            [status, first, second] if status & 0xf0 != 0xd0 => (status, first, second),
            _ => return,
        };
        if first > 127 || second > 127 {
            return;
        }
        match status & 0xf0 {
            0x90 if second > 0 => self.control.note_on(first, f32::from(second) / 127.0),
            0x80 | 0x90 => self.control.note_off(first),
            0xa0 => self.control.pressure(f32::from(second) / 127.0),
            0xb0 => self.controller(first, second),
            0xd0 => self.control.pressure(f32::from(first) / 127.0),
            0xe0 => {
                let position = i16::from(first) | i16::from(second) << 7;
                self.control.pitch_bend(bend_amount(position));
            }
            _ => {}
        }
    }

    fn controller(&self, controller: u8, value: u8) {
        let amount = f32::from(value) / 127.0;
        match controller {
            MOD_WHEEL => self.control.mod_wheel(amount),
            SUSTAIN_PEDAL => self.control.sustain_pedal(value >= 64),
            LEGATO_PEDAL => {
                let value = f32::from(u8::from(value >= 64));
                self.shared
                    .lock()
                    .updates
                    .push(UiUpdate::Param(ParamId::PlayLegato, value));
                self.control.set_param(ParamId::PlayLegato, value);
            }
            ALL_SOUND_OFF => self.control.all_sound_off(),
            ALL_NOTES_OFF => self.control.all_notes_off(),
            RESET_CONTROLLERS => self.control.reset_controllers(),
            VOLUME => {
                self.control.set_master_volume(amount);
                self.shared
                    .lock()
                    .updates
                    .push(UiUpdate::MasterVolume(amount));
            }
            _ => {
                let mut shared = self.shared.lock();
                if !is_reserved(controller)
                    && let Some(id) = shared.learning.take()
                {
                    shared.map.assign(id, controller);
                    shared.updates.push(UiUpdate::Learnt);
                }
                let Some(id) = shared.map.knob(controller) else {
                    return;
                };
                let spec = id.spec();
                let value = spec.min + amount * (spec.max - spec.min);
                shared.updates.push(UiUpdate::Param(id, value));
                drop(shared);
                self.control.set_param(id, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use synth_core::{ControlMessage, control::LayerTarget, midi::clock::MidiClockMode};
    use synth_desktop_core::midi::{MidiInputEntry, MidiInputFlags, SharedMidiClockMode};

    use super::*;
    use crate::engine::{EngineAudio, create_engine_bridge};

    fn state() -> (MidiState, EngineAudio) {
        let (audio, bridge) = create_engine_bridge();
        (MidiState::new(bridge.control, CcMap::default()), audio)
    }

    fn sent(audio: &mut EngineAudio) -> Vec<ControlMessage> {
        std::iter::from_fn(|| audio.control.pop().ok()).collect()
    }

    #[test]
    fn the_default_map_gives_every_knob_a_controller_in_panel_order() {
        let (midi, mut audio) = state();
        for (id, cc) in KNOBS.into_iter().zip(70..) {
            midi.handle(&[0xb0, cc, 127]);
            assert_eq!(
                sent(&mut audio),
                [ControlMessage::SetParam {
                    target: LayerTarget::Edit,
                    param: id.into(),
                    value: 1.0,
                }]
            );
            assert_eq!(midi.take_updates(), [UiUpdate::Param(id, 1.0)]);
        }
    }

    #[test]
    fn only_the_clock_source_passes_the_clock_on() {
        let (midi, mut audio) = state();
        let entry = MidiInputEntry::new("A");
        for (is_source, mode, passed) in [
            (true, MidiClockMode::Slave, true),
            (false, MidiClockMode::Slave, false),
            (true, MidiClockMode::Off, false),
        ] {
            let mut handler = midi.handler(InputContext {
                port: "A".to_owned(),
                flags: MidiInputFlags::from_entry(&entry, is_source),
                clock_mode: SharedMidiClockMode::new(mode),
            });
            handler(1_000, &[0xf8]);
            let clock = ControlMessage::MidiRealtime(MidiRealtimeEvent::TimingClock {
                timestamp_micros: 1_000,
            });
            let expected: &[_] = if passed { &[clock] } else { &[] };
            assert_eq!(sent(&mut audio), expected, "{is_source} {mode:?}");
        }
    }

    #[test]
    fn a_learnt_controller_moves_to_the_knob() {
        let (midi, mut audio) = state();
        midi.learn(Some(ParamId::BodyDamping));
        midi.handle(&[0xb0, SUSTAIN_PEDAL, 127]);
        assert_eq!(midi.learning(), Some(ParamId::BodyDamping));

        midi.handle(&[0xb0, 70, 0]);

        assert_eq!(midi.learning(), None);
        assert_eq!(midi.map().controller(ParamId::BodyDamping), Some(70));
        assert_eq!(midi.map().controller(ParamId::ExciterColour), None);
        assert!(midi.take_updates().contains(&UiUpdate::Learnt));
        assert_eq!(sent(&mut audio).len(), 2);
    }

    #[test]
    fn the_pitch_wheel_reaches_both_ends_and_rests_in_the_middle() {
        let (midi, mut audio) = state();
        for (bytes, value) in [([0, 0], -1.0), ([0, 64], 0.0), ([127, 127], 1.0)] {
            midi.handle(&[0xe0, bytes[0], bytes[1]]);
            assert_eq!(sent(&mut audio), [ControlMessage::PitchBend { value }]);
        }
    }

    #[test]
    fn the_legato_pedal_switches_legato() {
        let (midi, mut audio) = state();
        midi.handle(&[0xb0, LEGATO_PEDAL, 127]);
        assert_eq!(sent(&mut audio).len(), 1);
        assert_eq!(
            midi.take_updates(),
            [UiUpdate::Param(ParamId::PlayLegato, 1.0)]
        );
    }

    #[test]
    fn a_saved_map_loses_the_controllers_that_are_reserved_by_now() {
        let (_audio, bridge) = create_engine_bridge();
        let map = serde_json::from_str(r#"{"exciter_colour": 68, "exciter_shape": 71}"#).unwrap();
        let midi = MidiState::new(bridge.control, map);
        assert_eq!(midi.map().controller(ParamId::ExciterColour), None);
        assert_eq!(midi.map().controller(ParamId::ExciterShape), Some(71));
    }

    #[test]
    fn a_reset_lets_go_of_the_wheels_the_pressure_and_the_pedal() {
        let (midi, mut audio) = state();
        midi.handle(&[0xb0, RESET_CONTROLLERS, 0]);
        assert_eq!(
            sent(&mut audio),
            [
                ControlMessage::SustainPedal { pressed: false },
                ControlMessage::PitchBend { value: 0.0 },
                ControlMessage::ModWheel { value: 0.0 },
                ControlMessage::Pressure { value: 0.0 },
            ]
        );
    }

    #[test]
    fn the_wheel_and_both_aftertouches_reach_the_engine() {
        let (midi, mut audio) = state();
        midi.learn(Some(ParamId::BodyDamping));
        midi.handle(&[0xb0, MOD_WHEEL, 127]);
        midi.handle(&[0xd3, 127]);
        midi.handle(&[0xa0, 60, 0]);
        // Not messages of these kinds.
        midi.handle(&[0xd0, 127, 0]);
        midi.handle(&[0xa0, 60]);
        midi.handle(&[0xd0, 200]);
        assert_eq!(
            sent(&mut audio),
            [
                ControlMessage::ModWheel { value: 1.0 },
                ControlMessage::Pressure { value: 1.0 },
                ControlMessage::Pressure { value: 0.0 },
            ]
        );
        assert_eq!(midi.learning(), Some(ParamId::BodyDamping));
    }

    #[test]
    fn all_sound_off_cuts_and_all_notes_off_releases() {
        let (midi, mut audio) = state();
        midi.handle(&[0xb0, ALL_SOUND_OFF, 0]);
        midi.handle(&[0xb0, ALL_NOTES_OFF, 0]);
        assert_eq!(
            sent(&mut audio),
            [
                ControlMessage::ControlChange {
                    controller: ALL_SOUND_OFF,
                    value: 0.0
                },
                ControlMessage::AllNotesOff,
            ]
        );
    }

    #[test]
    fn notes_reach_the_engine() {
        let (midi, mut audio) = state();
        midi.handle(&[0x90, 48, 127]);
        midi.handle(&[0x90, 48, 0]);
        midi.handle(&[0x80, 50, 64]);
        assert_eq!(
            sent(&mut audio),
            [
                ControlMessage::NoteOn {
                    note: 48,
                    velocity: 1.0
                },
                ControlMessage::NoteOff { note: 48 },
                ControlMessage::NoteOff { note: 50 },
            ]
        );
    }
}
