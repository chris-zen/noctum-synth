//! What the bytes on the MIDI inputs mean to Selkie.

use std::{collections::BTreeMap, sync::Arc};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget},
    midi::nrpn::NrpnDecoder,
    midi::{MidiChannel, clock::MidiRealtimeEvent},
};
use noctum_desktop_core::{
    midi::{InputReceiver, route::Listening},
    midi_learn::{self, Learning},
};
use noctum_selkie::{
    GlobalParam, ParamId,
    midi::{decode, decode_nrpn, default_knob, is_reserved},
};

use crate::{
    engine::EngineControl,
    output::{Output, Wanted, is_own_sysex},
};

/// The controller of each knob, by the knob's parameter key. Those of
/// [`noctum_selkie::midi::CONTROLLERS`] have one from the start, others when
/// they learn it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<String, u8>")]
pub struct CcMap(midi_learn::CcMap);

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
        let knobs = (0..=127).filter_map(|cc| Some((default_knob(cc)?, cc)));
        Self(
            knobs
                .map(|(id, cc)| (id.spec().key.to_owned(), cc))
                .collect(),
        )
    }
}

impl CcMap {
    pub fn controller(&self, id: ParamId) -> Option<u8> {
        self.0.controller(id.spec().key)
    }

    fn knob(&self, controller: u8) -> Option<ParamId> {
        let key = self.0.key_of(controller)?;
        ParamId::ALL.into_iter().find(|id| id.spec().key == key)
    }
}

/// What a controller changed, for the UI to show.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiUpdate {
    /// Of the timbre with this number, or of the one that is edited.
    Param(Option<u8>, ParamId, f32),
    MasterVolume(f32),
    /// A knob learnt a controller or forgot its own.
    MapChanged,
}

#[derive(Default)]
struct Shared {
    map: CcMap,
    learning: Option<ParamId>,
    /// Whether the app has Selkie silenced: a volume that comes in would sound.
    muted: bool,
    updates: Vec<UiUpdate>,
    /// The own MIDI channel of each timbre that plays, from 1, or 0 for none.
    timbre_channels: Vec<u8>,
}

/// What Selkie hears at all the app's MIDI inputs, and the knobs that controllers
/// turn. It lets the inputs reach Selkie, with a [`MidiReceiver`] for each.
#[derive(Clone)]
pub struct MidiInput {
    control: EngineControl,
    /// What an input forwards goes there.
    output: Output,
    shared: Arc<Mutex<Shared>>,
}

impl MidiInput {
    /// A controller of `map` that has got a fixed meaning since it was learnt
    /// is taken from its knob.
    pub(crate) fn new(control: EngineControl, output: Output, mut map: CcMap) -> Self {
        map.0.retain(|controller| !is_reserved(controller));
        Self {
            control,
            output,
            shared: Arc::new(Mutex::new(Shared {
                map,
                ..Shared::default()
            })),
        }
    }

    pub fn receiver(&self) -> MidiReceiver {
        MidiReceiver {
            input: self.clone(),
            nrpn: NrpnDecoder::default(),
        }
    }

    pub(crate) fn map(&self) -> CcMap {
        self.shared.lock().map.clone()
    }

    pub(crate) fn reset_map(&self) {
        let mut shared = self.shared.lock();
        shared.map = CcMap::default();
        shared.learning = None;
    }

    /// The knob that takes the next controller that moves.
    pub(crate) fn learning(&self) -> Option<ParamId> {
        self.shared.lock().learning
    }

    pub(crate) fn learn(&self, id: Option<ParamId>) {
        self.shared.lock().learning = id;
    }

    /// No controller turns the knob of `id` any more.
    pub(crate) fn forget(&self, id: ParamId) {
        let mut shared = self.shared.lock();
        shared.map.0.forget(id.spec().key);
        shared.updates.push(UiUpdate::MapChanged);
    }

    /// What the menu of the knob of `id` shows.
    pub(crate) fn learning_of(&self, id: ParamId) -> Learning {
        let shared = self.shared.lock();
        Learning {
            controller: shared.map.controller(id),
            waiting: shared.learning == Some(id),
            reserved: is_reserved,
        }
    }

    pub(crate) fn set_timbre_channels(&self, channels: impl IntoIterator<Item = u8>) {
        let mut shared = self.shared.lock();
        shared.timbre_channels.clear();
        shared.timbre_channels.extend(channels);
    }

    /// Sets what an NRPN addresses. A timbre with a channel of its own is also
    /// reached on it, as the first one.
    fn handle_nrpn(&self, decoder: &mut NrpnDecoder, message: &[u8]) -> bool {
        let channel = message.first().map_or(0, |status| (status & 0x0f) + 1);
        decode_nrpn(decoder, message, |mut message| {
            let mut shared = self.shared.lock();
            let channels = &shared.timbre_channels;
            if let ControlMessage::SetParam {
                target: LayerTarget::Explicit(LayerIndex(timbre)),
                ..
            } = &mut message
            {
                if *timbre == 0
                    && let Some(own) = channels.iter().position(|&own| own == channel)
                {
                    *timbre = own as u8;
                }
                if usize::from(*timbre) >= channels.len().max(1) {
                    return;
                }
            }
            shared.updates.extend(ui_update(&message));
            drop(shared);
            self.control.send(message);
        })
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        self.shared.lock().muted = muted;
    }

    pub(crate) fn take_updates(&self) -> Vec<UiUpdate> {
        std::mem::take(&mut self.shared.lock().updates)
    }

    pub(crate) fn handle(&self, message: &[u8]) {
        if let [status, controller, value] = *message
            && status & 0xf0 == 0xb0
            && value <= 127
            && controller <= 127
        {
            self.assign_learnt(controller);
        }
        let knob = |controller| self.shared.lock().map.knob(controller);
        let status = message.first().copied().unwrap_or_default();
        decode(message, knob, |message| {
            let update = ui_update(&message);
            let mut shared = self.shared.lock();
            if shared.muted && matches!(update, Some(UiUpdate::MasterVolume(_))) {
                return;
            }
            shared.updates.extend(update);
            drop(shared);
            // A layer may hear one channel only.
            let channel = MidiChannel::from_index(status & 0x0f);
            match message {
                ControlMessage::NoteOn { note, velocity } => {
                    self.control.note_from(channel, note, Some(velocity));
                }
                ControlMessage::NoteOff { note } => self.control.note_from(channel, note, None),
                message => self.control.send(message),
            }
        });
    }

    /// Gives `controller` to the knob that waits for one.
    fn assign_learnt(&self, controller: u8) {
        let mut shared = self.shared.lock();
        if !is_reserved(controller)
            && !midi_learn::is_bank_select(controller)
            && let Some(id) = shared.learning.take()
        {
            shared.map.0.assign(id.spec().key, controller);
            shared.updates.push(UiUpdate::MapChanged);
        }
    }
}

/// Selkie at one MIDI input port. What it hears goes to the engine and, for the UI,
/// to the next [`crate::Selkie::tick`].
pub struct MidiReceiver {
    input: MidiInput,
    nrpn: NrpnDecoder,
}

impl InputReceiver for MidiReceiver {
    type Output = Wanted;

    fn output(&self) -> &Output {
        &self.input.output
    }

    fn listening(&self) -> Listening {
        Listening {
            parts: None,
            is_own_sysex,
        }
    }

    fn clock(&mut self, event: MidiRealtimeEvent) {
        self.input.control.midi_realtime(event);
    }

    /// The app's Selkie has no patches on MIDI.
    fn patches(&mut self, _message: &[u8]) {}

    fn control(&mut self, message: &[u8]) {
        if !self.input.handle_nrpn(&mut self.nrpn, message) {
            self.input.handle(message);
        }
    }
}

/// What the UI is to show of `message`.
fn ui_update(message: &ControlMessage) -> Option<UiUpdate> {
    match *message {
        ControlMessage::SetParam {
            target,
            param,
            value,
        } => {
            let timbre = match target {
                LayerTarget::Edit => None,
                LayerTarget::Explicit(LayerIndex(index)) => Some(index),
            };
            ParamId::from_index(param).map(|id| UiUpdate::Param(timbre, id, value))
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
    use noctum_core::{
        control::{LayerIndex, LayerTarget},
        midi::clock::{MidiClockMode, MidiRealtimeEvent},
        midi::nrpn,
    };
    use noctum_desktop_core::midi::{
        InputContext, InputReceiver, MidiInputEntry, MidiInputFlags, Player, SharedMidiClockMode,
    };
    use noctum_selkie::{
        FilterMode, Patch,
        midi::{
            ALL_NOTES_OFF, ALL_SOUND_OFF, KNOBS, LEGATO_PEDAL, MOD_WHEEL, RESET_CONTROLLERS,
            SUSTAIN_PEDAL, VOLUME, nrpn_number,
        },
    };

    use super::*;
    use crate::{
        engine::{EngineAudio, EngineBridge, EngineCommand},
        output::output,
    };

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
            assert_eq!(midi.take_updates(), [UiUpdate::Param(None, id, 1.0)]);
        }
    }

    #[test]
    fn an_nrpn_reaches_the_timbre_it_addresses_or_that_owns_its_channel() {
        let (midi, mut audio) = state();
        midi.set_timbre_channels([0, 2]);
        let mut receiver = midi.receiver();
        let id = ParamId::ResonatorDamping;
        for (channel, timbre, reached) in [
            (0, 0, Some(0)),
            (0, 1, Some(1)),
            (1, 0, Some(1)),
            (0, 2, None),
        ] {
            let number = nrpn_number(timbre, id);
            for message in nrpn::messages(channel, number, nrpn::MAX) {
                receiver.control(&message);
            }
            let expected: Vec<_> = reached
                .map(|timbre| ControlMessage::SetParam {
                    target: LayerTarget::Explicit(LayerIndex(timbre)),
                    param: id.into(),
                    value: 1.0,
                })
                .into_iter()
                .collect();
            assert_eq!(sent(&mut audio), expected, "{channel} {timbre}");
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
            let context = InputContext {
                port: "A".to_owned(),
                player: Player::input(0),
                flags: MidiInputFlags::from_entry(&entry, is_source),
                clock_mode: SharedMidiClockMode::new(mode),
            };
            context.deliver(&mut midi.receiver(), 1_000, &[0xf8]);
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
        assert!(midi.take_updates().contains(&UiUpdate::MapChanged));
        assert_eq!(sent(&mut audio).len(), 2);
    }

    /// The app reads them as Bank Select, so they would turn nothing.
    #[test]
    fn a_knob_does_not_learn_a_bank_select_and_forgets_its_controller() {
        let (midi, _audio) = state();
        midi.learn(Some(ParamId::ResonatorDamping));
        for controller in [0, 32] {
            midi.handle(&[0xb0, controller, 1]);
        }
        assert_eq!(midi.learning(), Some(ParamId::ResonatorDamping));
        assert_eq!(midi.map().controller(ParamId::ResonatorDamping), Some(76));

        midi.forget(ParamId::ResonatorDamping);
        assert_eq!(midi.map().controller(ParamId::ResonatorDamping), None);
        assert_eq!(midi.map().controller(ParamId::ExciterColour), Some(70));
        assert_eq!(midi.take_updates(), [UiUpdate::MapChanged]);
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
            assert!(updates.contains(&UiUpdate::Param(None, ParamId::TubeReed, value)));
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
            [UiUpdate::Param(None, ParamId::PlayLegato, 1.0)]
        );
    }

    #[test]
    fn a_saved_map_loses_the_controllers_that_are_reserved_by_now() {
        let map = serde_json::from_str(r#"{"exciter_colour": 68, "exciter_shape": 71}"#).unwrap();
        let midi = MidiInput::new(EngineBridge::new().control, output(), map);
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

    /// What an input does not play, by its channel and its switches, does not come.
    #[test]
    fn an_input_plays_on_its_channel_only() {
        let (midi, mut audio) = state();
        let mut entry = MidiInputEntry::new("A");
        entry.channel = Some(1);
        for (control, message, plays) in [
            (true, [0x91, 48, 100], true),
            (true, [0x90, 48, 100], false),
            (false, [0x91, 48, 100], false),
        ] {
            entry.control = control;
            let context = InputContext {
                port: "A".to_owned(),
                player: Player::input(0),
                flags: MidiInputFlags::from_entry(&entry, false),
                clock_mode: SharedMidiClockMode::new(MidiClockMode::Off),
            };
            context.deliver(&mut midi.receiver(), 0, &message);
            assert_eq!(sent(&mut audio).len(), usize::from(plays), "{message:?}");
        }
    }

    #[test]
    fn a_volume_that_comes_in_while_muted_changes_nothing() {
        let (midi, mut audio) = state();
        midi.set_muted(true);
        midi.handle(&[0xb0, VOLUME, 100]);
        assert_eq!(sent(&mut audio), []);
        assert_eq!(midi.take_updates(), []);

        midi.set_muted(false);
        midi.handle(&[0xb0, VOLUME, 127]);
        assert_eq!(sent(&mut audio), [GlobalParam::MasterVolume(1.0).into()]);
        assert_eq!(midi.take_updates(), [UiUpdate::MasterVolume(1.0)]);
    }

    fn state() -> (MidiInput, EngineAudio) {
        let bridge = EngineBridge::new();
        let audio = bridge.rebind();
        (
            MidiInput::new(bridge.control, output(), CcMap::default()),
            audio,
        )
    }

    fn sent(audio: &mut EngineAudio) -> Vec<ControlMessage> {
        std::iter::from_fn(|| audio.commands.pop().ok())
            .map(|command| match command {
                EngineCommand::Control(message) => message,
                EngineCommand::Note(_, note, velocity) => match velocity {
                    Some(velocity) => ControlMessage::NoteOn { note, velocity },
                    None => ControlMessage::NoteOff { note },
                },
                _ => panic!("a patch"),
            })
            .collect()
    }
}
