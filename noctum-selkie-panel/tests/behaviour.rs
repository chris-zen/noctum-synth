//! What the inputs ask of the synth.

use noctum_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    midi::clock::MidiClockMode,
};
use noctum_selkie::{DelaySync, GlobalParam, ParamId, Patch};
use noctum_selkie_panel::{Buffers, Feed, Host, Input, Panel, PatchMirror, UiStatus};

const PLAY: i8 = 2;
const ENV: i8 = 3;
const LFO: i8 = 4;
const ARP: i8 = 7;
const CLOCK: i8 = 8;
const DELAY: i8 = 9;
const REVERB: i8 = 10;
const MISC: i8 = 11;

#[test]
fn the_model_key_lists_the_exciters_and_a_turn_takes_one() {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.push(0);
    stage.input(Input::Turn(1));
    let next = Patch::DEFAULT.param(ParamId::ExciterEngine) + 1.0;
    assert_eq!(stage.sent(), [set(ParamId::ExciterEngine, next)]);
}

#[test]
fn clk_sync_of_the_delay_brings_the_note_back() {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.tab(DELAY);
    stage.push(1);
    let dotted_eighth = DelaySync::ALL
        .iter()
        .position(|note| note.name() == "1/8 Dot")
        .unwrap() as f32;
    assert_eq!(stage.sent(), [set(ParamId::DelaySync, dotted_eighth)]);
    // The second knob chooses the note, and never Off.
    stage.input(Input::ValueTurn(1, 127));
    let last = (DelaySync::ALL.len() - 1) as f32;
    assert_eq!(stage.sent(), [set(ParamId::DelaySync, last)]);
    stage.push(1);
    assert_eq!(stage.sent(), [set(ParamId::DelaySync, 0.0)]);
    stage.push(1);
    assert_eq!(stage.sent(), [set(ParamId::DelaySync, last)]);
}

#[test]
fn a_synced_lfo_turns_its_length() {
    let mut patch = Patch::DEFAULT;
    patch.set_param(ParamId::LfoClockSync, 1.0);
    let mut stage = Stage::new(patch);
    stage.tab(LFO);
    stage.input(Input::ValueTurn(1, 1));
    let next = patch.param(ParamId::LfoSyncDivision) + 1.0;
    assert_eq!(stage.sent(), [set(ParamId::LfoSyncDivision, next)]);
}

#[test]
fn the_clock_source_and_the_master_volume_are_the_synths_own() {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.tab(CLOCK);
    stage.input(Input::ValueTurn(2, 1));
    let follow = ControlMessage::from(GlobalParam::MidiClockMode(MidiClockMode::Slave));
    assert_eq!(stage.sent(), [follow]);

    stage.tab(MISC);
    stage.input(Input::ValueTurn(1, -10));
    let [sent] = stage.sent()[..] else {
        panic!("one command");
    };
    let ControlMessage::SetGlobalParam { value, .. } = sent else {
        panic!("{sent:?}");
    };
    assert!(value < 1.0);
    // A report from before the turn leaves the knob where it is.
    stage.status.set_master_volume(1.0);
    stage.show();
    stage.input(Input::ValueTurn(1, 1));
    let [ControlMessage::SetGlobalParam { value: next, .. }] = stage.sent()[..] else {
        panic!("one command");
    };
    assert!(next > value && next < 1.0);
}

#[test]
fn midi_ch_turns_once_the_host_said_its_channel() {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.tab(MISC);
    stage.input(Input::ValueTurn(0, 2));
    assert_eq!(stage.host.channel, None);
    stage.panel.set_midi_channel(0);
    stage.input(Input::ValueTurn(0, 2));
    assert_eq!(stage.host.channel, Some(2));
}

#[test]
fn clear_empties_the_route_under_the_cursor() {
    let mut patch = Patch::DEFAULT;
    patch.set_param(ParamId::Mod2Source, 3.0);
    patch.set_param(ParamId::Mod2Destination, 4.0);
    patch.set_param(ParamId::Mod2Amount, 0.5);
    let mut stage = Stage::new(patch);
    stage.input(Input::Shift(true));
    stage.input(Input::ValuePress(2));
    stage.input(Input::Shift(false));
    stage.input(Input::Turn(1));
    stage.push(3);
    let mut cleared = stage.sent();
    cleared.sort_by_key(|command| format!("{command:?}"));
    let mut expected = vec![
        set(ParamId::Mod2Source, 0.0),
        set(ParamId::Mod2Destination, 0.0),
        set(ParamId::Mod2Amount, 0.0),
    ];
    expected.sort_by_key(|command| format!("{command:?}"));
    assert_eq!(cleared, expected);
}

#[test]
fn arp_and_legato_are_switches_of_the_play_page() {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.tab(PLAY);
    stage.push(0);
    stage.push(1);
    assert_eq!(
        stage.sent(),
        [set(ParamId::PlayLegato, 1.0), set(ParamId::ArpEnabled, 1.0)]
    );
}

#[test]
fn every_value_encoder_of_every_page_changes_its_parameter() {
    use ParamId::*;
    let pages: [(i8, &[ParamId]); 8] = [
        (
            0,
            &[ExciterColour, ExciterShape, ExciterContour, ExciterLevel],
        ),
        (
            1,
            &[
                ResonatorStructure,
                ResonatorBrightness,
                ResonatorDamping,
                ResonatorLevel,
            ],
        ),
        (PLAY, &[PlayGlide, PlayDamper]),
        (
            ENV,
            &[
                EnvelopeAttack,
                EnvelopeDecay,
                EnvelopeSustain,
                EnvelopeRelease,
            ],
        ),
        (LFO, &[LfoWave, LfoRate]),
        (ARP, &[ArpMode, ArpRange, ArpRepeats]),
        (DELAY, &[DelayMix, DelayTime, DelayFeedback, DelayTone]),
        (REVERB, &[ReverbMix, ReverbDecay, ReverbTone]),
    ];
    let mut stage = Stage::new(middle_of_everything());
    for (tab, ids) in pages {
        stage.tab(tab);
        for (column, &id) in ids.iter().enumerate() {
            stage.turns(column, id);
        }
    }
    stage.tab(CLOCK);
    stage.turns(0, Bpm);
    stage.turns(1, ClockDivide);
}

#[test]
fn more_gives_the_knobs_of_the_model() {
    use ParamId::*;
    let exciters: [&[ParamId]; 6] = [
        &[SawScrape, SawWidth],
        &[NoiseDensity],
        &[MalletWeight],
        &[FmFine, FmFeedback],
        &[WavetableBank, WavetableDetune],
        &[AdditivePartials, AdditiveOddEven],
    ];
    let resonators: [&[ParamId]; 6] = [
        &[],
        &[StringStrike, StringPickup],
        &[ModalStrike, ModalPickup],
        &[FilterMode, FilterDrive],
        &[CombPolarity, CombTuning],
        &[TubeBreath, TubeReed],
    ];
    for (tab, engine, models) in [
        (0, ExciterEngine, exciters),
        (1, ResonatorEngine, resonators),
    ] {
        for (model, ids) in models.into_iter().enumerate() {
            let mut patch = middle_of_everything();
            patch.set_param(engine, model as f32);
            let mut stage = Stage::new(patch);
            stage.tab(tab);
            stage.push(1);
            for (column, &id) in ids.iter().enumerate() {
                stage.turns(column, id);
            }
        }
    }
}

#[test]
fn the_encoders_of_the_matrix_are_source_destination_and_amount() {
    let mut stage = Stage::new(middle_of_everything());
    stage.input(Input::Shift(true));
    stage.input(Input::ValuePress(2));
    stage.input(Input::Shift(false));
    stage.input(Input::Turn(1));
    stage.turns(0, ParamId::Mod2Source);
    stage.turns(1, ParamId::Mod2Destination);
    stage.turns(2, ParamId::Mod2Amount);
}

#[test]
fn a_click_in_the_patches_view_loads_the_program() {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.input(Input::Shift(true));
    stage.input(Input::ValuePress(0));
    stage.input(Input::Shift(false));
    stage.input(Input::Turn(7));
    assert_eq!(stage.host.loaded, None);
    stage.input(Input::Press);
    stage.input(Input::Release);
    assert_eq!(stage.host.loaded, Some((0, 7)));
}

#[test]
fn the_patches_view_starts_and_stops_the_sequence() {
    let transport = |command| ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command,
    };
    // Also without the actions of a host that stores programs.
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.input(Input::Shift(true));
    stage.input(Input::ValuePress(0));
    stage.input(Input::Shift(false));
    stage.push(3);
    assert_eq!(stage.sent(), [transport(TransportCommand::Start)]);
    stage.push(3);
    assert_eq!(stage.sent(), [transport(TransportCommand::Stop)]);
    // What the synth says counts, as after a MIDI Start.
    stage.running = true;
    stage.show();
    stage.input(Input::Transport);
    assert_eq!(stage.sent(), [transport(TransportCommand::Stop)]);
}

#[test]
fn a_frame_is_given_only_when_something_changed() {
    let mut stage = Stage::new(Patch::DEFAULT);
    let changed = |panel: &mut Panel| panel.frame(&mut Buffers::default()).is_some();
    assert!(changed(&mut stage.panel));
    assert!(!changed(&mut stage.panel));
    stage.input(Input::Turn(1));
    assert!(changed(&mut stage.panel));
}

struct Stage {
    panel: Panel,
    status: UiStatus,
    mirror: PatchMirror,
    feed: Feed,
    patch: Patch,
    /// Whether the synth's transport is on.
    running: bool,
    host: Taken,
}

impl Stage {
    fn new(patch: Patch) -> Self {
        let mut stage = Self {
            panel: Panel::new("SELKIE"),
            status: UiStatus::new(),
            mirror: PatchMirror::new(),
            feed: Feed::default(),
            patch,
            running: false,
            host: Taken::default(),
        };
        stage.show();
        stage
    }

    fn show(&mut self) {
        self.feed.program_changed();
        self.feed.publish(
            &self.mirror,
            &self.status,
            &self.patch,
            MidiClockMode::Off,
            self.running,
        );
        self.panel.sync(&self.mirror, &self.status);
    }

    fn input(&mut self, input: Input) {
        assert!(self.panel.handle(input, &mut self.host));
    }

    fn push(&mut self, column: usize) {
        self.input(Input::ValuePress(column));
        self.input(Input::ValueRelease(column));
    }

    /// Opens a tab of the parameters, counted from the first.
    fn tab(&mut self, tab: i8) {
        self.input(Input::Turn(-20));
        self.input(Input::Turn(tab));
    }

    /// Turns a value encoder one detent, down where the value is at its top,
    /// and expects that to change `id` and nothing else.
    fn turns(&mut self, column: usize, id: ParamId) {
        self.input(Input::ValueTurn(column, 1));
        let mut sent = self.sent();
        if sent.is_empty() {
            self.input(Input::ValueTurn(column, -1));
            sent = self.sent();
        }
        let [ControlMessage::SetParam { param, value, .. }] = sent[..] else {
            panic!("{id:?}: {sent:?}");
        };
        assert_eq!(param, id.index(), "{id:?}");
        assert_ne!(value, self.patch.param(id), "{id:?}");
    }

    fn sent(&mut self) -> Vec<ControlMessage> {
        std::mem::take(&mut self.host.commands)
    }
}

#[derive(Default)]
struct Taken {
    commands: Vec<ControlMessage>,
    channel: Option<u8>,
    loaded: Option<(u8, u8)>,
}

impl Host for Taken {
    fn control(&mut self, command: ControlMessage) -> bool {
        self.commands.push(command);
        true
    }

    fn load_program(&mut self, bank: u8, program: u8) -> bool {
        self.loaded = Some((bank, program));
        true
    }

    fn set_midi_channel(&mut self, channel: u8) -> bool {
        self.channel = Some(channel);
        true
    }
}

/// A patch where no knob is stuck at an end, and the LFO and the delay are free.
fn middle_of_everything() -> Patch {
    let mut patch = Patch::DEFAULT;
    patch.set_param(ParamId::LfoClockSync, 0.0);
    patch.set_param(ParamId::DelaySync, 0.0);
    patch
}

fn set(id: ParamId, value: f32) -> ControlMessage {
    ControlMessage::SetParam {
        target: LayerTarget::Edit,
        param: id.index(),
        value,
    }
}
