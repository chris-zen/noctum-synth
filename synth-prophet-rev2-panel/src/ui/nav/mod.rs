//! Navigation: what the encoders change and what the screen shows for it.
//!
//! [`Nav`] takes one [`Input`] at a time and describes the screen below the
//! status bar as a [`Frame`]. It works on a copy of what the synth plays:
//! [`Nav::sync`] refreshes it, and what the encoders change comes back as
//! [`Action`]s for the synth to carry out.

mod column;
mod effects;
pub(crate) mod format;
mod input;
mod layers;
mod modulation;
pub(crate) mod names;
mod pages;
mod parameters;
mod patches;
mod sequencer;
#[cfg(feature = "settings")]
mod settings;
#[cfg(test)]
mod tests;
mod values;

pub use input::Input;
pub use patches::Loaded;
pub use sequencer::Playback;

use heapless::Deque;
use synth_prophet::rev2::{
    ControlMessage, LayerTarget, PatchName, Rev2Message, SequencerMessage,
    SequencerTransportCommand,
};

#[cfg(feature = "settings")]
use crate::ui::settings::{PageSpec, SettingChange};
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
        layers::LayerSide,
        menu::Menu,
    },
    widgets::COLUMNS,
};

/// Actions one input can ask for at once.
const ACTIONS: usize = 8;

/// Something the synth has to do.
pub enum Action {
    Control(Rev2Message),
    /// Play a stored program; both from 0.
    Load {
        bank: u8,
        program: u8,
    },
    /// Listen to this MIDI channel, from 1, or to all with 0.
    MidiChannel(u8),
    /// Store the patch that plays as a program; both from 0.
    Save {
        bank: u8,
        program: u8,
    },
    /// Replace the patch that plays with the init patch.
    Init,
    /// A settings page changed something.
    #[cfg(feature = "settings")]
    Setting(SettingChange),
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
    #[cfg(feature = "settings")]
    Settings,
}

impl ViewId {
    /// The views of the menu, in order. Layers needs two layers.
    /// The views of the menu; `settings` says whether the project has pages.
    fn all(layers: usize, settings: bool) -> &'static [Self] {
        use ViewId::{Layers, Modulation, Parameters, Patches, Sequencer};
        #[cfg(feature = "settings")]
        if settings {
            return if layers > 1 {
                &[
                    Patches,
                    Layers,
                    Parameters,
                    Modulation,
                    Sequencer,
                    ViewId::Settings,
                ]
            } else {
                &[Patches, Parameters, Modulation, Sequencer, ViewId::Settings]
            };
        }
        let _ = settings;
        if layers > 1 {
            &[Patches, Layers, Parameters, Modulation, Sequencer]
        } else {
            &[Patches, Parameters, Modulation, Sequencer]
        }
    }

    fn names(layers: usize, settings: bool) -> &'static [&'static str] {
        #[cfg(feature = "settings")]
        if settings {
            return if layers > 1 {
                &[
                    "Patches",
                    "Layers",
                    "Parameters",
                    "Mod Matrix",
                    "Sequencer",
                    "Settings",
                ]
            } else {
                &[
                    "Patches",
                    "Parameters",
                    "Mod Matrix",
                    "Sequencer",
                    "Settings",
                ]
            };
        }
        let _ = settings;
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
    #[cfg(feature = "settings")]
    choices: settings::Entries<'a>,
}

impl Default for Buffers<'_> {
    fn default() -> Self {
        Self {
            cells: Default::default(),
            rows: NO_ROWS,
            routes: NO_ROUTES,
            amounts: Default::default(),
            #[cfg(feature = "settings")]
            choices: [[""; crate::ui::widgets::column::LONG_LIST]; COLUMNS],
        }
    }
}

/// An encoder that is down, and whether that press already did something.
#[derive(Clone, Copy, Default)]
struct Push {
    used: bool,
    /// Went down with shift held.
    shifted: bool,
}

/// The views shift and a push of value encoder 1 to 4 go to.
const SHORTCUTS: [ViewId; COLUMNS] = [
    ViewId::Patches,
    ViewId::Parameters,
    ViewId::Modulation,
    ViewId::Sequencer,
];

pub struct Nav {
    instrument: Instrument,
    view: ViewId,
    /// The row under the cursor of the view menu, while it is open.
    menu: Option<usize>,
    control: Option<Push>,
    shift: bool,
    value_pushes: [Option<Push>; COLUMNS],
    values: Values,
    playback: Playback,
    loaded: Loaded,
    patches: PatchBrowser,
    layers: LayerSetup,
    parameters: ParameterPages,
    modulation: ModRoutes,
    sequencer: SequencerState,
    #[cfg(feature = "settings")]
    settings: settings::SettingsPages,
    actions: Deque<Action, ACTIONS>,
}

impl Nav {
    pub fn new(instrument: Instrument) -> Self {
        Self {
            instrument,
            view: ViewId::default(),
            menu: None,
            control: None,
            shift: false,
            value_pushes: [None; COLUMNS],
            values: Values::new(),
            playback: Playback::default(),
            loaded: Loaded::default(),
            patches: PatchBrowser::default(),
            layers: LayerSetup::new(),
            parameters: ParameterPages::default(),
            modulation: ModRoutes::default(),
            sequencer: SequencerState::new(),
            #[cfg(feature = "settings")]
            settings: settings::SettingsPages::default(),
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

    fn has_settings(&self) -> bool {
        #[cfg(feature = "settings")]
        return self.settings.has_pages();
        #[cfg(not(feature = "settings"))]
        false
    }

    /// The Master Volume gain the synth plays at. Returns whether the screen
    /// may have changed.
    pub fn set_master_volume(&mut self, gain: f32) -> bool {
        self.parameters.set_master_volume(gain)
    }

    /// The MIDI channel the host listens to, 0 for omni. Without one, the
    /// MIDI channel of the parameters is not for choosing. Returns whether the
    /// screen may have changed.
    pub fn set_midi_channel(&mut self, channel: Option<usize>) -> bool {
        self.parameters.set_midi_channel(channel)
    }

    /// Offers saving the patch that plays and starting again from the init
    /// patch, for a host that stores programs.
    pub fn set_program_actions(&mut self, on: bool) {
        self.patches.set_actions(on);
    }

    /// Whether moving the cursor of the patches onto another program loads it.
    /// Returns whether the screen may have changed.
    pub fn set_autoload(&mut self, on: bool) -> bool {
        self.patches.set_autoload(on)
    }

    /// The bank the patches view lists: 0 for every bank, else 1 to 8.
    pub fn bank_filter(&self) -> u8 {
        self.patches.bank()
    }

    /// Lists one bank of the patches view, or all of them with 0. Returns
    /// whether the screen may have changed.
    pub fn set_bank_filter(&mut self, bank: u8) -> bool {
        self.patches.set_bank(bank)
    }

    /// Starts the sequencer of the edit layer, or stops it.
    fn toggle_transport(&mut self) {
        let command = if self.playback.running {
            SequencerTransportCommand::Stop
        } else {
            SequencerTransportCommand::Start
        };
        self.playback.running = !self.playback.running;
        self.sequencer.set_playback(self.playback);
        self.act(Action::Control(
            SequencerMessage::SetSequencerTransport {
                target: LayerTarget::Edit,
                command,
            }
            .into(),
        ));
    }

    /// Whether a save waits for the player to confirm it.
    pub fn is_asking_to_save(&self) -> bool {
        self.patches.is_confirming()
    }

    /// The name of a program read again, as it was written over.
    pub fn forget_name(&mut self, bank: u8, program: u8) {
        self.patches.forget_name(bank, program);
    }

    /// Describes the pages of the settings view.
    #[cfg(feature = "settings")]
    pub fn set_settings(&mut self, pages: &'static [PageSpec]) {
        self.settings = settings::SettingsPages::new(pages);
    }

    /// Replaces the options of a choice of the settings.
    #[cfg(feature = "settings")]
    pub fn set_choices(&mut self, page: usize, item: usize, names: &[&str]) {
        self.settings.set_choices(page, item, names);
    }

    /// The option of a choice that the project has.
    #[cfg(feature = "settings")]
    pub fn set_active(&mut self, page: usize, item: usize, index: usize) {
        self.settings.set_active(page, item, index);
    }

    /// Shows or takes away an item of the settings.
    #[cfg(feature = "settings")]
    pub fn set_visible(&mut self, page: usize, item: usize, visible: bool) {
        self.settings.set_visible(page, item, visible);
    }

    #[cfg(feature = "settings")]
    pub fn set_text(&mut self, page: usize, item: usize, text: &str) {
        self.settings.set_text(page, item, text);
    }

    #[cfg(feature = "settings")]
    pub fn set_qr(&mut self, page: usize, item: usize, size: usize, modules: &[u8]) {
        self.settings.set_qr(page, item, size, modules);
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
        // Shift alone does nothing, so it does not answer a dialog either.
        if let Input::Shift(down) = input {
            self.shift = down;
            return false;
        }
        if self.view == ViewId::Patches && self.menu.is_none() && self.patches.is_confirming() {
            return self.answer(input);
        }
        #[cfg(feature = "settings")]
        if self.view == ViewId::Settings && self.menu.is_none() && self.settings.is_asking() {
            return self.answer_setting(input);
        }
        match input {
            Input::Turn(detents) => self.turn(detents),
            Input::Press => {
                self.control = Some(Push {
                    used: false,
                    shifted: self.shift,
                });
                false
            }
            Input::Release => match self.control.take() {
                Some(Push {
                    used: false,
                    shifted,
                }) => {
                    if shifted && self.menu.is_none() {
                        self.toggle_layer()
                    } else {
                        self.click()
                    }
                }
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
            // Taken above.
            Input::Shift(_) => false,
            Input::Transport => {
                self.toggle_transport();
                true
            }
            Input::ValueTurn(column, detents) => self.turn_value(column, detents, 1),
            Input::ValueSpin(column, detents, gain) => self.turn_value(column, detents, gain),
            Input::ValuePress(column) if self.is_shifted() => self.jump(column),
            Input::ValuePress(column) => {
                if let Some(push) = self.value_pushes.get_mut(column) {
                    *push = Some(Push::default());
                }
                false
            }
            Input::ValueRelease(column) => {
                match self.value_pushes.get_mut(column).and_then(Option::take) {
                    Some(Push { used: false, .. }) => self.push_value(column),
                    _ => false,
                }
            }
        }
    }

    /// Whether the value encoders do their shifted actions.
    fn is_shifted(&self) -> bool {
        self.shift || self.control.is_some()
    }

    /// The control push was part of a chord: it neither clicks nor holds.
    fn use_control(&mut self) {
        if let Some(push) = &mut self.control {
            push.used = true;
        }
    }

    /// Goes to the view of value encoder `column`, closing the menu.
    fn jump(&mut self, column: usize) -> bool {
        self.use_control();
        let Some(&view) = SHORTCUTS.get(column) else {
            return false;
        };
        self.view = view;
        self.menu = None;
        true
    }

    fn toggle_layer(&mut self) -> bool {
        if self.instrument.layers < 2 {
            return false;
        }
        if let Some(command) = self.layers.toggle_edit() {
            self.act(Action::Control(command.into()));
        }
        true
    }

    /// The layer the encoders change, where there is more than one.
    pub fn edit_layer(&self) -> Option<LayerSide> {
        (self.instrument.layers > 1).then(|| self.layers.view().edit)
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
            #[cfg(feature = "settings")]
            ViewId::Settings => self.settings.tab(),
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
            #[cfg(feature = "settings")]
            choices,
        } = buffers;
        let view = match self.view {
            ViewId::Patches => View::Patches(self.patches.view(rows, self.playback.running)),
            ViewId::Layers => View::Layers(self.layers.view()),
            ViewId::Parameters => View::Parameters(self.parameters.view(
                &self.values,
                self.voices_per_layer(),
                cells,
            )),
            ViewId::Modulation => View::Modulation(self.modulation.view(routes, amounts)),
            ViewId::Sequencer => View::Sequencer(self.sequencer.view(&self.values, cells)),
            #[cfg(feature = "settings")]
            ViewId::Settings => View::Settings(self.settings.view(choices)),
        };
        let menu = self.menu.map(|selected| Menu {
            items: ViewId::names(self.instrument.layers, self.has_settings()),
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
        let count = ViewId::all(self.instrument.layers, self.has_settings()).len();
        if let Some(row) = &mut self.menu {
            *row = stepped(*row, detents, count);
            return true;
        }
        match self.view {
            ViewId::Patches => {
                let before = self.patches.selected();
                self.patches.turn_cursor(detents);
                let (bank, program) = self.patches.selected();
                if self.patches.autoloads() && (bank, program) != before {
                    self.act(Action::Load { bank, program });
                }
            }
            ViewId::Layers => return false,
            ViewId::Parameters if pushed => self.parameters.turn_section(detents),
            ViewId::Parameters => self.parameters.turn_tab(detents),
            ViewId::Modulation => self.modulation.turn_cursor(detents),
            ViewId::Sequencer => self.sequencer.turn_tab(detents, &self.values),
            #[cfg(feature = "settings")]
            ViewId::Settings => self.settings.turn_tab(detents),
        }
        true
    }

    fn click(&mut self) -> bool {
        if let Some(row) = self.menu.take() {
            let views = ViewId::all(self.instrument.layers, self.has_settings());
            self.view = views.get(row).copied().unwrap_or(self.view);
            return true;
        }
        if self.view == ViewId::Patches {
            let (bank, program) = self.patches.selected();
            self.act(Action::Load { bank, program });
        }
        false
    }

    /// An input while a save waits for its answer: pushing the second encoder
    /// confirms, anything else cancels.
    fn answer(&mut self, input: Input) -> bool {
        match input {
            // The pushes act when they come up.
            Input::Press | Input::ValuePress(_) => false,
            Input::ValueRelease(1) => {
                if let Some((bank, program)) = self.patches.confirmed() {
                    self.act(Action::Save { bank, program });
                }
                true
            }
            _ => {
                self.patches.cancel();
                true
            }
        }
    }

    /// An input while a button of the settings waits for its answer: pushing
    /// the second encoder confirms, anything else cancels.
    #[cfg(feature = "settings")]
    fn answer_setting(&mut self, input: Input) -> bool {
        match input {
            Input::Press | Input::ValuePress(_) => false,
            Input::ValueRelease(1) => {
                if let Some(change) = self.settings.confirm() {
                    self.act(Action::Setting(change));
                }
                true
            }
            _ => {
                self.settings.cancel();
                true
            }
        }
    }

    fn toggle_menu(&mut self) {
        self.menu = match self.menu {
            Some(_) => None,
            None => ViewId::all(self.instrument.layers, self.has_settings())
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
        // Shifted, the first value encoder picks the layer: left A, right B.
        if column == 0 && self.instrument.layers > 1 && self.is_shifted() {
            self.use_control();
            let side = if detents > 0 {
                LayerSide::B
            } else {
                LayerSide::A
            };
            if let Some(command) = self.layers.edit(side) {
                self.act(Action::Control(command.into()));
            }
            return true;
        }
        if self.menu.is_some() {
            return false;
        }
        let voices = self.voices_per_layer();
        match self.view {
            ViewId::Patches if column == 0 => self.patches.turn_bank(turn.detents),
            ViewId::Patches => return false,
            ViewId::Layers => {
                if let Some(command) = self.layers.turn(column, turn) {
                    self.act(Action::Control(command.into()));
                }
            }
            ViewId::Parameters => {
                if let Some(action) = self.parameters.turn(column, turn, &mut self.values, voices) {
                    self.act(action);
                }
            }
            ViewId::Modulation => {
                if let Some(command) = self.modulation.turn(column, turn) {
                    self.act(Action::Control(command.into()));
                }
            }
            ViewId::Sequencer => {
                if let Some(command) = self.sequencer.turn(column, turn, &mut self.values) {
                    self.act(Action::Control(command.into()));
                }
            }
            #[cfg(feature = "settings")]
            ViewId::Settings => {
                if let Some(change) = self.settings.turn(column, turn) {
                    self.act(Action::Setting(change));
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
            ViewId::Patches if self.patches.actions() => match column {
                1 => self.patches.ask_to_save(),
                2 => self.act(Action::Init),
                3 => self.toggle_transport(),
                _ => return false,
            },
            ViewId::Patches | ViewId::Layers => return false,
            ViewId::Parameters => self.parameters.push(column, &mut self.values),
            ViewId::Modulation => {
                if let Some(command) = self.modulation.push(column) {
                    self.act(Action::Control(command.into()));
                }
            }
            ViewId::Sequencer => {
                if let Some(command) = self.sequencer.push(column, &self.values) {
                    self.act(Action::Control(command.into()));
                }
            }
            #[cfg(feature = "settings")]
            ViewId::Settings => {
                for change in self.settings.push(column) {
                    self.act(Action::Setting(change));
                }
            }
        }
        self.send_changes();
        true
    }

    /// Asks the synth to set the parameters the encoders moved.
    fn send_changes(&mut self) {
        while let Some((param, value)) = self.values.take_changed() {
            self.act(Action::Control(
                ControlMessage::SetParam {
                    target: LayerTarget::Edit,
                    param: param.into(),
                    value,
                }
                .into(),
            ));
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
