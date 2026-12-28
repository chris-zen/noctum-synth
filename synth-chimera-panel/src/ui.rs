//! What Chimera tells the shell about itself.

use synth_chimera::{PARAMS, ParamId, Patch};
use synth_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    midi::clock::MidiClockMode,
    param::{ParamIndex, ParamSpec},
};
use synth_panel::{
    nav::{
        Edit, InstrumentUi, Shortcut, ViewId, ViewList,
        column::Cell,
        format::Text,
        input::Turn,
        page::{Knobs, Pages},
        patches::ProgramList,
        values::{MAX_PARAMS, Values},
    },
    widgets::{COLUMNS, column::Column},
};

use crate::{
    graph::{Graph, Picture},
    knobs::{self, Special, SpecialKnobs},
    matrix::{Matrix, MatrixScreen, Room},
    mirror::Snapshot,
    pages::{self, MISC_TAB, PAGES, TABS},
    programs::PROGRAMS,
};

/// A Master Volume up to this gain makes the synth seem silent.
const QUIET_GAIN: f32 = 0.05;

const _: () = assert!(ParamId::ALL.len() <= MAX_PARAMS);

/// The views that only Chimera has.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnView {
    Modulation,
}

/// What Chimera keeps for its panel beside the parameters.
#[derive(Default)]
pub struct ChimeraUi {
    knobs: SpecialKnobs,
    matrix: Matrix,
    /// Whether the sequencer's transport is on.
    running: bool,
}

impl ChimeraUi {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set_midi_channel(&mut self, channel: usize) -> bool {
        self.knobs.set_midi_channel(channel)
    }

    pub(crate) fn set_master_volume(&mut self, gain: f32) -> bool {
        self.knobs.set_master_volume(gain)
    }
}

impl InstrumentUi for ChimeraUi {
    type Special = Special;
    type Picture = Picture;
    type Graph = Graph;
    type OwnView = OwnView;
    type Screen<'a> = MatrixScreen<'a>;
    type Room<'a> = Room<'a>;
    type Snapshot = Snapshot;

    const PAGES: Pages<Special, Picture> = Pages {
        pages: &PAGES,
        tabs: &TABS,
    };
    const PROGRAMS: &'static ProgramList = &PROGRAMS;
    const SHORTCUTS: [Option<Shortcut<OwnView>>; COLUMNS] = [
        Shortcut::to(ViewId::Patches),
        Shortcut::to(ViewId::Parameters),
        Shortcut::to(ViewId::Own(OwnView::Modulation)),
        Some(Shortcut {
            view: ViewId::Parameters,
            tab: Some(MISC_TAB),
        }),
    ];

    fn views(&self, _settings: bool) -> ViewList<OwnView> {
        #[cfg(feature = "settings")]
        if _settings {
            return ViewList::new(
                &["Patches", "Parameters", "Mod Matrix", "Settings"],
                &[
                    ViewId::Patches,
                    ViewId::Parameters,
                    ViewId::Own(OwnView::Modulation),
                    ViewId::Settings,
                ],
            );
        }
        ViewList::new(
            &["Patches", "Parameters", "Mod Matrix"],
            &[
                ViewId::Patches,
                ViewId::Parameters,
                ViewId::Own(OwnView::Modulation),
            ],
        )
    }

    fn sync(&mut self, snapshot: &Snapshot, values: &mut Values) {
        load_patch(values, &snapshot.patch);
        self.running = snapshot.running;
        self.knobs.sync(snapshot.clock, values);
    }

    fn graph(&self, picture: Picture, values: &Values) -> Graph {
        Graph::new(picture, values)
    }

    fn screen<'a>(
        &'a self,
        _view: OwnView,
        values: &'a Values,
        _cells: &'a mut [Cell; COLUMNS],
        room: &'a mut Room<'a>,
    ) -> MatrixScreen<'a> {
        self.matrix.view(values, room)
    }

    fn column<'a>(
        &self,
        special: Special,
        label: &'static str,
        values: &Values,
        rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a> {
        self.knobs.column(special, label, values, rows, cell)
    }

    fn turn_special(&mut self, special: Special, turn: Turn, edit: &mut Edit<'_>) {
        self.knobs.turn(special, turn, edit);
    }

    fn format(&self, text: &mut Text, spec: &ParamSpec, value: f32) {
        knobs::format_parameter(text, spec, value);
    }

    fn more(&self, tab: usize, values: &Values) -> Option<&'static Knobs<Special>> {
        pages::settings_of_model(tab, values)
    }

    fn custom_is_on(&self, id: ParamIndex, values: &Values) -> bool {
        // The one custom key: the delay's Clk Sync.
        values.choice(id) != 0
    }

    fn push_custom(&mut self, _id: ParamIndex, edit: &mut Edit<'_>) {
        self.knobs.flip_delay_sync(edit.values);
    }

    fn turn_view(&mut self, _view: OwnView, detents: i8) -> bool {
        self.matrix.turn_cursor(detents);
        true
    }

    fn turn_value(
        &mut self,
        _view: OwnView,
        column: usize,
        turn: Turn,
        edit: &mut Edit<'_>,
    ) -> bool {
        self.matrix.turn(column, turn, edit.values)
    }

    fn push_value(&mut self, _view: OwnView, column: usize, edit: &mut Edit<'_>) -> bool {
        self.matrix.push(column, edit.values)
    }

    const PLAYS_WITHOUT_ACTIONS: bool = true;

    fn is_playing(&self) -> Option<bool> {
        Some(self.running)
    }

    fn toggle_transport(&mut self, edit: &mut Edit<'_>) -> bool {
        let command = if self.running {
            TransportCommand::Stop
        } else {
            TransportCommand::Start
        };
        self.running = !self.running;
        edit.actions.control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command,
        });
        true
    }

    fn quiet_volume(gain: f32) -> Option<f32> {
        (gain <= QUIET_GAIN).then_some(gain)
    }
}

/// What the screen shows until the synth says what it plays.
pub(crate) fn init_values() -> Values {
    let mut values = Values::new(&PARAMS);
    load_patch(&mut values, &Patch::DEFAULT);
    values
}

/// Takes every value of `patch`.
fn load_patch(values: &mut Values, patch: &Patch) {
    for id in ParamId::ALL {
        values.load(id, patch.param(id));
    }
}

/// The clock source of a new panel.
pub(crate) const INTERNAL_CLOCK: MidiClockMode = MidiClockMode::Off;
