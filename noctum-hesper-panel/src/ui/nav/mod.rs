//! Navigation: what the encoders change and what the screen shows for it.
//!
//! The state machine is `noctum_panel`'s. [`HesperUi`] tells it what is Hesper's
//! own: the parameter pages, the knobs that are more than a parameter, the views
//! of the layers, the mod matrix and the sequencer.

mod effects;
pub(crate) mod format;
mod layers;
mod modulation;
pub(crate) mod names;
mod pages;
mod parameters;
pub(crate) mod patches;
mod sequencer;
#[cfg(all(test, feature = "settings"))]
mod settings_tests;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

pub use noctum_panel::{
    nav::{Action, Input},
    status::Loaded,
};

use noctum_core::param::{ParamIndex, ParamSpec};
use noctum_hesper::instrument::{
    ControlMessage, LayerPatch, LayerTarget, PARAM_COUNT, PARAMS, TransportCommand,
};
use noctum_panel::nav::{
    Edit, InstrumentUi, Shortcut, ViewId, ViewList, column, input,
    page::Pages,
    patches::ProgramList,
    stepped,
    values::{self, MAX_PARAMS, Values},
};

use crate::ui::{
    mirror::Snapshot,
    nav::{
        column::Cell,
        format::Text,
        input::Turn,
        layers::LayerSetup,
        modulation::ModRoutes,
        pages::{PAGES, Picture, Special, TABS},
        parameters::SpecialKnobs,
        patches::PROGRAMS,
        sequencer::SequencerState,
    },
    pattern::Playback,
    status,
    views::{Screen, layers::LayerSide, parameters::Graph},
    widgets::{COLUMNS, column::Column},
};

const _: () = assert!(PARAM_COUNT <= MAX_PARAMS);

/// Room for the words and rows of one frame.
pub type Buffers<'a> = noctum_panel::nav::Buffers<'a, HesperUi>;

/// What this build can play.
#[derive(Clone, Copy, Debug)]
pub struct Instrument {
    pub voices: usize,
    /// 1, or 2 where Stack and Split play two layers at once.
    pub layers: usize,
}

/// The views that only Hesper has.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnView {
    /// Needs two layers.
    Layers,
    Modulation,
    Sequencer,
}

/// What Hesper keeps for its panel beside the parameters.
pub struct HesperUi {
    instrument: Instrument,
    layers: LayerSetup,
    knobs: SpecialKnobs,
    modulation: ModRoutes,
    sequencer: SequencerState,
}

impl HesperUi {
    pub(crate) fn new(instrument: Instrument) -> Self {
        Self {
            instrument,
            layers: LayerSetup::new(),
            knobs: SpecialKnobs::default(),
            modulation: ModRoutes::default(),
            sequencer: SequencerState::new(),
        }
    }

    /// Returns whether it changed. The one copy of it is also what the Play key
    /// flips, so a start that did not happen shows as a change here.
    pub(crate) fn set_playback(&mut self, playback: Playback) -> bool {
        core::mem::replace(&mut self.sequencer.playback, playback) != playback
    }

    /// The Master Volume gain the synth plays at. Returns whether the screen
    /// may have changed.
    pub(crate) fn set_master_volume(&mut self, gain: f32) -> bool {
        self.knobs.set_master_volume(gain)
    }

    /// The MIDI channel the host listens to, 0 for omni. Without one, the
    /// MIDI channel of the parameters is not for choosing. Returns whether the
    /// screen may have changed.
    pub(crate) fn set_midi_channel(&mut self, channel: Option<usize>) -> bool {
        self.knobs.set_midi_channel(channel)
    }

    fn has_two_layers(&self) -> bool {
        self.instrument.layers > 1
    }

    fn voices_per_layer(&self) -> usize {
        let Instrument { voices, layers } = self.instrument;
        if layers > 1 && self.layers.shares_voices() {
            voices / layers
        } else {
            voices
        }
    }
}

impl InstrumentUi for HesperUi {
    type Special = Special;
    type Picture = Picture;
    type Graph = Graph;
    type OwnView = OwnView;
    type Screen<'a> = Screen<'a>;
    type Room<'a> = modulation::Room<'a>;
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
        Shortcut::to(ViewId::Own(OwnView::Sequencer)),
    ];

    fn views(&self, settings: bool) -> ViewList<OwnView> {
        use OwnView::{Layers, Modulation, Sequencer};
        use ViewId::{Own, Parameters, Patches};
        #[cfg(feature = "settings")]
        if settings {
            return if self.has_two_layers() {
                ViewList::new(
                    &[
                        "Patches",
                        "Layers",
                        "Parameters",
                        "Mod Matrix",
                        "Sequencer",
                        "Settings",
                    ],
                    &[
                        Patches,
                        Own(Layers),
                        Parameters,
                        Own(Modulation),
                        Own(Sequencer),
                        ViewId::Settings,
                    ],
                )
            } else {
                ViewList::new(
                    &[
                        "Patches",
                        "Parameters",
                        "Mod Matrix",
                        "Sequencer",
                        "Settings",
                    ],
                    &[
                        Patches,
                        Parameters,
                        Own(Modulation),
                        Own(Sequencer),
                        ViewId::Settings,
                    ],
                )
            };
        }
        let _ = settings;
        if self.has_two_layers() {
            ViewList::new(
                &["Patches", "Layers", "Parameters", "Mod Matrix", "Sequencer"],
                &[
                    Patches,
                    Own(Layers),
                    Parameters,
                    Own(Modulation),
                    Own(Sequencer),
                ],
            )
        } else {
            ViewList::new(
                &["Patches", "Parameters", "Mod Matrix", "Sequencer"],
                &[Patches, Parameters, Own(Modulation), Own(Sequencer)],
            )
        }
    }

    fn sync(&mut self, snapshot: &Snapshot, values: &mut Values) {
        load_layer(values, &snapshot.layer);
        self.layers
            .sync(snapshot.mode, snapshot.edit_layer, snapshot.split_point);
        self.modulation.sync(&snapshot.layer.mod_matrix);
        self.sequencer.sync(&snapshot.pattern);
    }

    fn graph(&self, picture: Picture, values: &Values) -> Graph {
        parameters::graph(picture, values)
    }

    fn screen<'a>(
        &'a self,
        view: OwnView,
        values: &'a Values,
        cells: &'a mut [Cell; COLUMNS],
        room: &'a mut modulation::Room<'a>,
    ) -> Screen<'a> {
        match view {
            OwnView::Layers => Screen::Layers(self.layers.view()),
            OwnView::Modulation => Screen::Modulation(self.modulation.view(room)),
            OwnView::Sequencer => Screen::Sequencer(self.sequencer.view(values, cells)),
        }
    }

    fn column<'a>(
        &self,
        special: Special,
        label: &'static str,
        values: &Values,
        rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a> {
        let voices = self.voices_per_layer();
        self.knobs
            .column(special, label, values, voices, rows, cell)
    }

    fn turn_special(&mut self, special: Special, turn: Turn, edit: &mut Edit<'_>) {
        let voices = self.voices_per_layer();
        self.knobs.turn(special, turn, voices, edit);
    }

    fn key_is_shown(&self, id: ParamIndex, values: &Values) -> bool {
        parameters::key_is_shown(id, values)
    }

    fn format(&self, text: &mut Text, spec: &ParamSpec, value: f32) {
        format::parameter(text, spec, value);
    }

    fn turn_view(&mut self, view: OwnView, detents: i8) -> bool {
        let turns = view == OwnView::Modulation;
        if turns {
            self.modulation.turn_cursor(detents);
        }
        turns
    }

    fn turn_value(
        &mut self,
        view: OwnView,
        column: usize,
        turn: Turn,
        edit: &mut Edit<'_>,
    ) -> bool {
        let command = match view {
            OwnView::Layers => self.layers.turn(column, turn),
            OwnView::Modulation => self.modulation.turn(column, turn),
            OwnView::Sequencer => self.sequencer.turn(column, turn, edit.values),
        };
        if let Some(command) = command {
            edit.actions.control(command);
        }
        true
    }

    fn push_value(&mut self, view: OwnView, column: usize, edit: &mut Edit<'_>) -> bool {
        match view {
            OwnView::Modulation => {
                if let Some(command) = self.modulation.push(column) {
                    edit.actions.control(command);
                }
                true
            }
            OwnView::Sequencer if column == 2 => self.toggle_transport(edit),
            OwnView::Layers | OwnView::Sequencer => false,
        }
    }

    /// Edits the other layer.
    fn shifted_click(&mut self, edit: &mut Edit<'_>) -> bool {
        let two = self.has_two_layers();
        if two && let Some(command) = self.layers.toggle_edit() {
            edit.actions.control(command);
        }
        two
    }

    /// The first value encoder picks the layer: left A, right B.
    fn shifted_turn(&mut self, column: usize, detents: i8, edit: &mut Edit<'_>) -> bool {
        if column != 0 || !self.has_two_layers() {
            return false;
        }
        let side = if detents > 0 {
            LayerSide::B
        } else {
            LayerSide::A
        };
        if let Some(command) = self.layers.edit(side) {
            edit.actions.control(command);
        }
        true
    }

    fn is_playing(&self) -> Option<bool> {
        Some(self.sequencer.playback.running)
    }

    /// Starts the sequencer of the edit layer, or stops it.
    fn toggle_transport(&mut self, edit: &mut Edit<'_>) -> bool {
        let running = &mut self.sequencer.playback.running;
        let command = if *running {
            TransportCommand::Stop
        } else {
            TransportCommand::Start
        };
        *running = !*running;
        edit.actions.control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command,
        });
        true
    }

    fn layer_mark(&self) -> Option<char> {
        self.has_two_layers()
            .then(|| match self.layers.view().edit {
                LayerSide::A => 'A',
                LayerSide::B => 'B',
            })
    }

    fn quiet_volume(gain: f32) -> Option<f32> {
        status::quiet_volume(gain)
    }
}

/// What the screen shows until the synth says what it plays.
pub(crate) fn init_values() -> Values {
    let mut values = Values::new(&PARAMS);
    load_layer(&mut values, &LayerPatch::default());
    values
}

/// Takes every value of `layer`.
fn load_layer(values: &mut Values, layer: &LayerPatch) {
    layer.for_each_param(|id, value| values.load(id, value));
}
