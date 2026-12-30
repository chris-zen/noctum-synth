//! What the bytes on the MIDI inputs mean to Talos.

use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use noctum_core::{
    ControlMessage, midi::clock::MidiRealtimeEvent, midi::nrpn::NrpnDecoder, sequencer::BankEdit,
};
use noctum_desktop_core::{
    midi::{InputReceiver, route::Listening},
    midi_learn::{self, Learning},
};
use noctum_talos::{
    GlobalParam, ParamId,
    midi::{PatternChange, decode, decode_nrpn, default_knob, is_reserved},
};

use crate::{
    engine::EngineControl,
    output::{Output, Wanted},
};

/// Program Change and Bank Select count this many programs in a bank.
const BANK_SIZE: usize = 128;

/// The controller of each knob, by the knob's parameter key. The levels of the voices
/// have one from the start, others when they learn it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CcMap(midi_learn::CcMap);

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
        ParamId::all().find(|id| id.spec().key == key)
    }
}

/// What came in, for the UI to show or to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiUpdate {
    Param(ParamId, f32),
    MasterVolume(f32),
    /// A knob learnt a controller or forgot its own.
    MapChanged,
    /// A note selected a pattern, which the engine knows already.
    Pattern(BankEdit),
    /// The program with this number, from 0, is to be loaded.
    Program(usize),
}

#[derive(Default)]
struct Shared {
    map: CcMap,
    learning: Option<ParamId>,
    pattern_change: PatternChange,
    /// Whether the app has Talos silenced: a volume that comes in would sound.
    muted: bool,
    updates: Vec<UiUpdate>,
}

/// What Talos hears at all the app's MIDI inputs, and the knobs that controllers
/// turn. It lets the inputs reach Talos, with a [`MidiReceiver`] for each.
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
            banks: [0; 2],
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

    /// When a pattern that a note selects starts.
    pub(crate) fn set_pattern_change(&self, change: PatternChange) {
        self.shared.lock().pattern_change = change;
    }

    pub(crate) fn set_muted(&self, muted: bool) {
        self.shared.lock().muted = muted;
    }

    pub(crate) fn take_updates(&self) -> Vec<UiUpdate> {
        std::mem::take(&mut self.shared.lock().updates)
    }

    fn handle_nrpn(&self, decoder: &mut NrpnDecoder, message: &[u8]) -> bool {
        decode_nrpn(decoder, message, |message| {
            self.shared.lock().updates.extend(ui_update(&message));
            self.control.send(message);
        })
    }

    pub(crate) fn handle(&self, message: &[u8]) {
        let mut shared = self.shared.lock();
        if let [status, controller @ 0..=127, 0..=127] = *message
            && status & 0xf0 == 0xb0
        {
            shared.assign_learnt(controller);
        }
        let knob = |controller| shared.map.knob(controller);
        let Some(message) = decode(message, shared.pattern_change, knob) else {
            return;
        };
        let update = ui_update(&message);
        if shared.muted && matches!(update, Some(UiUpdate::MasterVolume(_))) {
            return;
        }
        shared.updates.extend(update);
        // The queue may have to wait for room.
        drop(shared);
        self.control.send(message);
    }
}

impl Shared {
    /// Gives `controller` to the knob that waits for one.
    fn assign_learnt(&mut self, controller: u8) {
        if !is_reserved(controller)
            && !midi_learn::is_bank_select(controller)
            && let Some(id) = self.learning.take()
        {
            self.map.0.assign(id.spec().key, controller);
            self.updates.push(UiUpdate::MapChanged);
        }
    }
}

/// Talos at one MIDI input port. What it hears goes to the engine and, for the UI,
/// to the next [`crate::Talos::tick`].
pub struct MidiReceiver {
    input: MidiInput,
    /// The last values of controllers 0 and 32.
    banks: [u8; 2],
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
            is_own_sysex: |_| false,
        }
    }

    fn clock(&mut self, event: MidiRealtimeEvent) {
        self.input.control.midi_realtime(event);
    }

    /// A Bank Select counts for the next Program Change. Devices send the bank with
    /// either controller, or with both, where one is 0.
    fn patches(&mut self, message: &[u8]) {
        match *message {
            [status, controller @ (0 | 32), bank @ 0..=127] if status & 0xf0 == 0xb0 => {
                self.banks[usize::from(controller == 32)] = bank;
            }
            [status, program @ 0..=127] if status & 0xf0 == 0xc0 => {
                let bank = usize::from(self.banks[0].max(self.banks[1]));
                let number = bank * BANK_SIZE + usize::from(program);
                let updates = &mut self.input.shared.lock().updates;
                updates.push(UiUpdate::Program(number));
            }
            _ => {}
        }
    }

    fn control(&mut self, message: &[u8]) {
        if !self.input.handle_nrpn(&mut self.nrpn, message) {
            self.input.handle(message);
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
        ControlMessage::EditPattern { edit, .. } => Some(UiUpdate::Pattern(edit)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::midi::clock::MidiClockMode;
    use noctum_desktop_core::midi::{
        InputContext, MidiInputEntry, MidiInputFlags, Player, SharedMidiClockMode,
    };
    use noctum_talos::{VoiceParam, midi::VOLUME};

    use super::*;
    use crate::{
        engine::{EngineAudio, EngineBridge, EngineCommand},
        output::output,
    };

    const TUNE: ParamId = ParamId::Voice(3, VoiceParam::Tune);

    #[test]
    fn the_default_map_turns_the_levels() {
        let (midi, mut audio) = state();
        for (voice, cc) in (0..8).zip(70..) {
            let level = ParamId::Voice(voice, VoiceParam::Level);
            midi.handle(&[0xb0, cc, 127]);
            assert_eq!(sent(&mut audio), [ControlMessage::edit_param(level, 1.0)]);
            assert_eq!(midi.take_updates(), [UiUpdate::Param(level, 1.0)]);
        }
    }

    #[test]
    fn a_learnt_controller_moves_to_the_knob() {
        let (midi, mut audio) = state();
        midi.learn(Some(TUNE));
        for controller in [0, 32, VOLUME] {
            midi.handle(&[0xb0, controller, 127]);
        }
        assert_eq!(midi.learning(), Some(TUNE));
        sent(&mut audio);

        midi.handle(&[0xb0, 70, 0]);
        assert_eq!(midi.learning(), None);
        assert_eq!(midi.map().controller(TUNE), Some(70));
        let level = ParamId::Voice(0, VoiceParam::Level);
        assert_eq!(midi.map().controller(level), None);
        assert!(midi.take_updates().contains(&UiUpdate::MapChanged));
        let lowest = TUNE.spec().min;
        assert_eq!(sent(&mut audio), [ControlMessage::edit_param(TUNE, lowest)]);
        let saved = serde_json::to_string(&midi.map()).unwrap();
        assert_eq!(serde_json::from_str::<CcMap>(&saved).unwrap(), midi.map());

        midi.forget(TUNE);
        assert_eq!(midi.map().controller(TUNE), None);
        assert_eq!(midi.take_updates(), [UiUpdate::MapChanged]);
    }

    #[test]
    fn a_saved_map_loses_the_controllers_that_are_reserved_by_now() {
        let map = serde_json::from_str(r#"{"voice_1_tune": 7, "voice_2_tune": 71}"#).unwrap();
        let midi = MidiInput::new(EngineBridge::new().control, output(), map);
        let tune = |voice| ParamId::Voice(voice, VoiceParam::Tune);
        assert_eq!(midi.map().controller(tune(0)), None);
        assert_eq!(midi.map().controller(tune(1)), Some(71));
    }

    #[test]
    fn a_low_note_selects_a_pattern_as_the_settings_say() {
        let (midi, mut audio) = state();
        for (change, now) in [(PatternChange::LoopEnd, false), (PatternChange::Now, true)] {
            midi.set_pattern_change(change);
            midi.handle(&[0x90, 2, 100]);
            midi.handle(&[0x80, 2, 0]);
            let edit = BankEdit::Select { pattern: 2, now };
            assert_eq!(midi.take_updates(), [UiUpdate::Pattern(edit)]);
            let sent = sent(&mut audio);
            assert!(
                matches!(sent[..], [ControlMessage::EditPattern { edit: it, .. }] if it == edit)
            );
        }
    }

    #[test]
    fn a_program_is_numbered_with_its_bank() {
        let (midi, mut audio) = state();
        let mut receiver = midi.receiver();
        let mut hear = |message: &[u8]| {
            input(None, true).deliver(&mut receiver, 0, message);
            midi.take_updates()
        };
        assert_eq!(hear(&[0xc0, 5]), [UiUpdate::Program(5)]);
        for bank in [0, 32] {
            assert_eq!(hear(&[0xb0, bank, 1]), []);
            assert_eq!(hear(&[0xc0, 5]), [UiUpdate::Program(133)]);
            hear(&[0xb0, bank, 0]);
            assert_eq!(hear(&[0xc0, 5]), [UiUpdate::Program(5)]);
        }
        assert_eq!(sent(&mut audio), []);
    }

    /// What an input does not play, by its channel and its switches, does not come.
    #[test]
    fn an_input_plays_on_its_channel_only() {
        let (midi, mut audio) = state();
        for (control, message, plays) in [
            (true, [0x91, 48, 100], true),
            (true, [0x90, 48, 100], false),
            (false, [0x91, 48, 100], false),
        ] {
            input(Some(1), control).deliver(&mut midi.receiver(), 0, &message);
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

    fn input(channel: Option<u8>, control: bool) -> InputContext {
        let mut entry = MidiInputEntry::new("A");
        entry.channel = channel;
        entry.control = control;
        entry.patches = true;
        InputContext {
            port: "A".to_owned(),
            player: Player::input(0),
            flags: MidiInputFlags::from_entry(&entry, false),
            clock_mode: SharedMidiClockMode::new(MidiClockMode::Off),
        }
    }

    fn sent(audio: &mut EngineAudio) -> Vec<ControlMessage> {
        std::iter::from_fn(|| audio.commands.pop().ok())
            .map(|command| match command {
                EngineCommand::Control(message) => message,
                command => panic!("{command:?}"),
            })
            .collect()
    }
}
