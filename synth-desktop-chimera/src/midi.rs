//! What the bytes on the MIDI inputs mean to Chimera.

use std::{collections::BTreeMap, sync::Arc};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use synth_chimera::ParamId;
use synth_desktop_core::midi::InputContext;

use crate::engine::EngineControl;

const SUSTAIN_PEDAL: u8 = 64;
const VOLUME: u8 = 7;
const ALL_SOUND_OFF: u8 = 120;
const ALL_NOTES_OFF: u8 = 123;
/// Controller of the first knob in the default map, the one many small
/// controllers give their first knob.
const FIRST_KNOB: u8 = 70;

/// The parameters that a controller can turn: the knobs, in the order of the
/// panel.
pub const KNOBS: [ParamId; 8] = [
    ParamId::ExciterColour,
    ParamId::ExciterShape,
    ParamId::ExciterContour,
    ParamId::ExciterLevel,
    ParamId::BodyStructure,
    ParamId::BodyBrightness,
    ParamId::BodyDamping,
    ParamId::BodyLevel,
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
    matches!(controller, VOLUME | SUSTAIN_PEDAL | ALL_SOUND_OFF..=127)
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
    pub fn new(control: EngineControl, map: CcMap) -> Self {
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
        move |_, message| {
            if context.flags.control() && context.flags.accepts_channel(message) {
                state.handle(message);
            }
        }
    }

    fn handle(&self, message: &[u8]) {
        let &[status, first, second] = message else {
            return;
        };
        if first > 127 || second > 127 {
            return;
        }
        match status & 0xf0 {
            0x90 if second > 0 => self.control.note_on(first, f32::from(second) / 127.0),
            0x80 | 0x90 => self.control.note_off(first),
            0xb0 => self.controller(first, second),
            _ => {}
        }
    }

    fn controller(&self, controller: u8, value: u8) {
        let amount = f32::from(value) / 127.0;
        match controller {
            SUSTAIN_PEDAL => self.control.sustain_pedal(value >= 64),
            ALL_SOUND_OFF | ALL_NOTES_OFF => self.control.all_notes_off(),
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
    use synth_core::{ControlMessage, control::LayerTarget};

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
