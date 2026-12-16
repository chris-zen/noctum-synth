//! Navigation: what the encoders change and what the screen shows for it.
//!
//! [`Nav`] takes one [`Input`] at a time and describes the screen below the
//! status bar as a [`Frame`]. It works on a copy of what the synth plays:
//! [`Nav::sync`] refreshes it, and what the encoders change comes back as
//! [`Action`]s for the synth to carry out.

mod column;
mod effects;
mod format;
mod input;
mod layers;
mod modulation;
pub(crate) mod names;
mod pages;
mod parameters;
mod patches;
mod sequencer;
#[cfg(test)]
mod tests;
mod values;

pub use input::Input;
pub use patches::Loaded;
pub use sequencer::Playback;

use heapless::Deque;
use synth_prophet::rev2::{ControlMessage, LayerTarget, PatchName};

use crate::ui::{
    mirror::Snapshot,
    nav::{
        column::Cell,
        input::Turn,
        layers::LayerSetup,
        modulation::{Amounts, ModRoutes, NO_ROUTES, RouteRows},
        parameters::{ParameterPages, stepped},
        patches::{NO_ROWS, PatchBrowser, Rows},
        sequencer::SequencerState,
        values::Values,
    },
    views::{
        frame::{Frame, View},
        menu::Menu,
    },
    widgets::COLUMNS,
};

/// Actions one input can ask for at once.
const ACTIONS: usize = 8;

/// Something the synth has to do.
pub enum Action {
    Control(ControlMessage),
    /// Play a stored program; both from 0.
    Load {
        bank: u8,
        program: u8,
    },
}

/// What this build can play.
#[derive(Clone, Copy, Debug)]
pub struct Instrument {
    pub voices: usize,
    /// 1, or 2 where Stack and Split play two layers at once.
    pub layers: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ViewId {
    Patches,
    Layers,
    #[default]
    Parameters,
    Modulation,
    Sequencer,
}

impl ViewId {
    /// The views of the menu, in order. Layers needs two layers.
    fn all(layers: usize) -> &'static [Self] {
        use ViewId::{Layers, Modulation, Parameters, Patches, Sequencer};
        if layers > 1 {
            &[Patches, Layers, Parameters, Modulation, Sequencer]
        } else {
            &[Patches, Parameters, Modulation, Sequencer]
        }
    }

    fn names(layers: usize) -> &'static [&'static str] {
        if layers > 1 {
            &["Patches", "Layers", "Parameters", "Mod Matrix", "Sequencer"]
        } else {
            &["Patches", "Parameters", "Mod Matrix", "Sequencer"]
        }
    }
}

/// Room for the words and rows of one frame.
pub struct Buffers<'a> {
    cells: [Cell; COLUMNS],
    rows: Rows<'a>,
    routes: RouteRows<'a>,
    amounts: Amounts,
}

impl Default for Buffers<'_> {
    fn default() -> Self {
        Self {
            cells: Default::default(),
            rows: NO_ROWS,
            routes: NO_ROUTES,
            amounts: Default::default(),
        }
    }
}

/// An encoder that is down, and whether that press already did something.
#[derive(Clone, Copy, Default)]
struct Push {
    used: bool,
}

pub struct Nav {
    instrument: Instrument,
    view: ViewId,
    /// The row under the cursor of the view menu, while it is open.
    menu: Option<usize>,
    control: Option<Push>,
    value_pushes: [Option<Push>; COLUMNS],
    values: Values,
    playback: Playback,
    loaded: Loaded,
    patches: PatchBrowser,
    layers: LayerSetup,
    parameters: ParameterPages,
    modulation: ModRoutes,
    sequencer: SequencerState,
    actions: Deque<Action, ACTIONS>,
}

impl Nav {
    pub fn new(instrument: Instrument) -> Self {
        Self {
            instrument,
            view: ViewId::default(),
            menu: None,
            control: None,
            value_pushes: [None; COLUMNS],
            values: Values::new(),
            playback: Playback::default(),
            loaded: Loaded::default(),
            patches: PatchBrowser::default(),
            layers: LayerSetup::new(),
            parameters: ParameterPages::default(),
            modulation: ModRoutes::default(),
            sequencer: SequencerState::new(),
            actions: Deque::new(),
        }
    }

    /// Takes what the synth now plays.
    pub fn sync(&mut self, snapshot: &Snapshot) {
        self.values.load(&snapshot.layer);
        self.layers
            .sync(snapshot.mode, snapshot.edit_layer, snapshot.split_point);
        self.modulation.sync(&snapshot.layer.mod_matrix);
        self.sequencer.sync(&snapshot.layer.sequence);
    }

    /// Returns whether it changed.
    pub fn set_playback(&mut self, playback: Playback) -> bool {
        let changed = playback != self.playback;
        if changed {
            self.playback = playback;
            self.sequencer.set_playback(playback);
        }
        changed
    }

    /// Where what plays came from. Returns whether it changed.
    pub fn set_loaded(&mut self, loaded: Loaded) -> bool {
        let changed = loaded != self.loaded;
        let taken = (loaded.count, loaded.program) != (self.loaded.count, self.loaded.program);
        self.loaded = loaded;
        self.patches.set_edited(loaded.edited);
        if taken {
            // Browsing is not disturbed.
            let follow = self.view != ViewId::Patches;
            self.patches.set_loaded(loaded.program, follow);
            if let Some((bank, program)) = loaded.program {
                self.patches.forget_name(bank, program);
            }
        }
        changed
    }

    /// A program on screen whose name [`Nav::set_name`] has not been given.
    pub fn missing_name(&self) -> Option<(u8, u8)> {
        (self.view == ViewId::Patches)
            .then(|| self.patches.missing_name())
            .flatten()
    }

    pub fn set_name(&mut self, bank: u8, program: u8, name: &PatchName) {
        self.patches.set_name(bank, program, name);
    }

    /// The next thing the inputs asked of the synth.
    pub fn next_action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    /// Acts on one input. Returns whether the screen may have changed.
    ///
    /// A push acts when the encoder comes up, and only if it was not turned
    /// meanwhile.
    pub fn handle(&mut self, input: Input) -> bool {
        match input {
            Input::Turn(detents) => self.turn(detents),
            Input::Press => {
                self.control = Some(Push::default());
                false
            }
            Input::Release => match self.control.take() {
                Some(Push { used: false }) => self.click(),
                _ => false,
            },
            Input::Hold => match &mut self.control {
                Some(push) if !push.used => {
                    push.used = true;
                    self.toggle_menu();
                    true
                }
                _ => false,
            },
            Input::ValueTurn(column, detents) => self.turn_value(column, detents, 1),
            Input::ValueSpin(column, detents, gain) => self.turn_value(column, detents, gain),
            Input::ValuePress(column) => {
                if let Some(push) = self.value_pushes.get_mut(column) {
                    *push = Some(Push::default());
                }
                false
            }
            Input::ValueRelease(column) => {
                match self.value_pushes.get_mut(column).and_then(Option::take) {
                    Some(Push { used: false }) => self.push_value(column),
                    _ => false,
                }
            }
        }
    }

    pub fn view(&self) -> ViewId {
        self.view
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.is_some()
    }

    /// The open tab of the parameters or the sequencer.
    pub fn tab(&self) -> usize {
        match self.view {
            ViewId::Parameters => self.parameters.tab(),
            ViewId::Sequencer => self.sequencer.tab(&self.values),
            ViewId::Patches | ViewId::Layers | ViewId::Modulation => 0,
        }
    }

    /// The screen below the status bar, with its words in `buffers`.
    pub fn frame<'a>(&'a self, buffers: &'a mut Buffers<'a>) -> Frame<'a> {
        let Buffers {
            cells,
            rows,
            routes,
            amounts,
        } = buffers;
        let view = match self.view {
            ViewId::Patches => View::Patches(self.patches.view(rows)),
            ViewId::Layers => View::Layers(self.layers.view()),
            ViewId::Parameters => View::Parameters(self.parameters.view(
                &self.values,
                self.voices_per_layer(),
                cells,
            )),
            ViewId::Modulation => View::Modulation(self.modulation.view(routes, amounts)),
            ViewId::Sequencer => View::Sequencer(self.sequencer.view(&self.values, cells)),
        };
        let menu = self.menu.map(|selected| Menu {
            items: ViewId::names(self.instrument.layers),
            selected,
        });
        Frame { view, menu }
    }

    fn turn(&mut self, detents: i8) -> bool {
        let pushed = match &mut self.control {
            Some(push) => {
                push.used = true;
                true
            }
            None => false,
        };
        if let Some(row) = &mut self.menu {
            let count = ViewId::all(self.instrument.layers).len();
            *row = stepped(*row, detents, count);
            return true;
        }
        match self.view {
            ViewId::Patches => self.patches.turn_cursor(detents),
            ViewId::Layers => return false,
            ViewId::Parameters if pushed => self.parameters.turn_section(detents),
            ViewId::Parameters => self.parameters.turn_tab(detents),
            ViewId::Modulation => self.modulation.turn_cursor(detents),
            ViewId::Sequencer => self.sequencer.turn_tab(detents, &self.values),
        }
        true
    }

    fn click(&mut self) -> bool {
        if let Some(row) = self.menu.take() {
            let views = ViewId::all(self.instrument.layers);
            self.view = views.get(row).copied().unwrap_or(self.view);
            return true;
        }
        if self.view == ViewId::Patches {
            let (bank, program) = self.patches.selected();
            self.act(Action::Load { bank, program });
        }
        false
    }

    fn toggle_menu(&mut self) {
        self.menu = match self.menu {
            Some(_) => None,
            None => ViewId::all(self.instrument.layers)
                .iter()
                .position(|&view| view == self.view),
        };
    }

    fn turn_value(&mut self, column: usize, detents: i8, gain: u8) -> bool {
        let fine = match self.value_pushes.get_mut(column) {
            Some(Some(push)) => {
                push.used = true;
                true
            }
            _ => false,
        };
        let turn = Turn {
            detents,
            gain,
            fine,
        };
        if self.menu.is_some() {
            return false;
        }
        let voices = self.voices_per_layer();
        match self.view {
            ViewId::Patches if column == 0 => self.patches.turn_bank(turn.detents),
            ViewId::Patches => return false,
            ViewId::Layers => {
                if let Some(command) = self.layers.turn(column, turn) {
                    self.act(Action::Control(command));
                }
            }
            ViewId::Parameters => {
                self.parameters.turn(column, turn, &mut self.values, voices);
            }
            ViewId::Modulation => {
                if let Some(command) = self.modulation.turn(column, turn) {
                    self.act(Action::Control(command));
                }
            }
            ViewId::Sequencer => {
                if let Some(command) = self.sequencer.turn(column, turn, &mut self.values) {
                    self.act(Action::Control(command));
                }
            }
        }
        self.send_changes();
        true
    }

    fn push_value(&mut self, column: usize) -> bool {
        if self.menu.is_some() {
            return false;
        }
        match self.view {
            ViewId::Patches | ViewId::Layers => return false,
            ViewId::Parameters => self.parameters.push(column, &mut self.values),
            ViewId::Modulation => {
                if let Some(command) = self.modulation.push(column) {
                    self.act(Action::Control(command));
                }
            }
            ViewId::Sequencer => {
                if let Some(command) = self.sequencer.push(column, &self.values) {
                    self.act(Action::Control(command));
                }
            }
        }
        self.send_changes();
        true
    }

    /// Asks the synth to set the parameters the encoders moved.
    fn send_changes(&mut self) {
        while let Some((param, value)) = self.values.take_changed() {
            self.act(Action::Control(ControlMessage::SetParam {
                target: LayerTarget::Edit,
                param,
                value,
            }));
        }
    }

    fn act(&mut self, action: Action) {
        // Inputs are handled one at a time, and each asks for little.
        let _ = self.actions.push_back(action);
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
