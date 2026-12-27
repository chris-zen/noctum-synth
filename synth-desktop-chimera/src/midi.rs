//! What the bytes on the MIDI inputs mean to Chimera.

use std::{collections::BTreeMap, sync::Arc};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use synth_chimera::{
    GlobalParam, ParamId,
    midi::{FIRST_KNOB, KNOBS, decode, is_reserved, realtime},
};
use synth_core::ControlMessage;
use synth_desktop_core::midi::InputContext;

use crate::engine::EngineControl;

/// The controller of each knob, by the knob's parameter key. The settings that only
/// one engine has get one when they learn it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<String, u8>")]
pub struct CcMap(BTreeMap<String, u8>);

/// Reads a config from before the resonator had its name: it was the body.
impl From<BTreeMap<String, u8>> for CcMap {
    fn from(map: BTreeMap<String, u8>) -> Self {
        let renamed = |key: String| match key.strip_prefix("body_") {
            Some(knob) => format!("resonator_{knob}"),
            None => key,
        };
        Self(
            map.into_iter()
                .map(|(key, cc)| (renamed(key), cc))
                .collect(),
        )
    }
}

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
        ParamId::ALL
            .into_iter()
            .find(|id| self.controller(*id) == Some(controller))
    }

    /// Gives `controller` to `id`, taking it from any other knob.
    fn assign(&mut self, id: ParamId, controller: u8) {
        self.0.retain(|_, taken| *taken != controller);
        self.0.insert(id.spec().key.to_owned(), controller);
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

    fn handle(&self, message: &[u8]) {
        if let [status, controller, value] = *message
            && status & 0xf0 == 0xb0
            && value <= 127
            && controller <= 127
        {
            self.assign_learnt(controller);
        }
        let knob = |controller| self.shared.lock().map.knob(controller);
        decode(message, knob, |message| {
            if let Some(update) = ui_update(&message) {
                self.shared.lock().updates.push(update);
            }
            self.control.send(message);
        });
    }

    /// Gives `controller` to the knob that waits for one.
    fn assign_learnt(&self, controller: u8) {
        let mut shared = self.shared.lock();
        if !is_reserved(controller)
            && let Some(id) = shared.learning.take()
        {
            shared.map.assign(id, controller);
            shared.updates.push(UiUpdate::Learnt);
        }
    }
}

/// What the UI is to show of `message`.
fn ui_update(message: &ControlMessage) -> Option<UiUpdate> {
    match *message {
        ControlMessage::SetParam { param, value, .. } => {
            ParamId::from_index(param).map(|id| UiUpdate::Param(id, value))
        }
        ControlMessage::SetGlobalParam { param, value } => {
            match GlobalParam::from_index(param, value) {
                Some(GlobalParam::MasterVolume(volume)) => Some(UiUpdate::MasterVolume(volume)),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use synth_chimera::{
        FilterMode, Patch,
        midi::{
            ALL_NOTES_OFF, ALL_SOUND_OFF, LEGATO_PEDAL, MOD_WHEEL, RESET_CONTROLLERS, SUSTAIN_PEDAL,
        },
    };
    use synth_core::{
        control::LayerTarget,
        midi::clock::{MidiClockMode, MidiRealtimeEvent},
    };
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
        midi.learn(Some(ParamId::ResonatorDamping));
        midi.handle(&[0xb0, SUSTAIN_PEDAL, 127]);
        assert_eq!(midi.learning(), Some(ParamId::ResonatorDamping));

        midi.handle(&[0xb0, 70, 0]);

        assert_eq!(midi.learning(), None);
        assert_eq!(midi.map().controller(ParamId::ResonatorDamping), Some(70));
        assert_eq!(midi.map().controller(ParamId::ExciterColour), None);
        assert!(midi.take_updates().contains(&UiUpdate::Learnt));
        assert_eq!(sent(&mut audio).len(), 2);
    }

    /// A setting of an engine learns a controller as a knob does, over its range.
    #[test]
    fn a_setting_of_an_engine_learns_a_controller() {
        let (midi, mut audio) = state();
        midi.learn(Some(ParamId::TubeReed));
        midi.handle(&[0xb0, 90, 0]);
        midi.handle(&[0xb0, 90, 127]);
        let updates = midi.take_updates();
        for value in [-1.0, 1.0] {
            assert!(updates.contains(&UiUpdate::Param(ParamId::TubeReed, value)));
        }
        assert_eq!(sent(&mut audio).len(), 2);
        let saved = serde_json::to_string(&midi.map()).unwrap();
        let map: CcMap = serde_json::from_str(&saved).unwrap();
        assert_eq!(map.controller(ParamId::TubeReed), Some(90));

        // A choice goes through its list.
        midi.learn(Some(ParamId::FilterMode));
        let mut patch = Patch::default();
        for (value, mode) in [
            (0, FilterMode::Low),
            (64, FilterMode::Band),
            (127, FilterMode::High),
        ] {
            midi.handle(&[0xb0, 91, value]);
            let [ControlMessage::SetParam { param, value, .. }] = sent(&mut audio)[..] else {
                panic!("no parameter");
            };
            assert_eq!(param, ParamId::FilterMode.into());
            patch.set_param(ParamId::FilterMode, value);
            assert_eq!(patch.resonator.models.filter.mode, mode);
        }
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
    fn a_saved_map_that_calls_the_resonator_body_keeps_its_controllers() {
        let old = r#"{"body_damping": 21, "body_level": 22, "exciter_shape": 23}"#;
        let map: CcMap = serde_json::from_str(old).unwrap();
        assert_eq!(map.controller(ParamId::ResonatorDamping), Some(21));
        assert_eq!(map.controller(ParamId::ResonatorLevel), Some(22));
        assert_eq!(map.controller(ParamId::ExciterShape), Some(23));
        assert!(!serde_json::to_string(&map).unwrap().contains("body"));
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
        midi.learn(Some(ParamId::ResonatorDamping));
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
        assert_eq!(midi.learning(), Some(ParamId::ResonatorDamping));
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
