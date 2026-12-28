//! The state machine that every instrument's panel runs on.

use noctum_core::control::{ControlMessage, LayerTarget};
#[cfg(feature = "models")]
use noctum_core::param::{ParamIndex, ParamKind};

#[cfg(feature = "models")]
use crate::views::menu::PICKS;
#[cfg(feature = "settings")]
use crate::{nav::settings, settings::PageSpec};
use crate::{
    nav::{
        action::{Action, Actions},
        column::{self, Cell},
        input::{Input, Turn},
        instrument::{Edit, InstrumentUi, Shortcut, ViewId},
        page::{Control, Key, Knob, Knobs, Page},
        patches::{NO_ROWS, PatchBrowser, Rows},
        stepped,
        values::Values,
    },
    status::Loaded,
    views::{
        frame::{Frame, View},
        menu::Menu,
        parameters::Parameters,
    },
    widgets::{
        COLUMNS,
        column::{Column, LONG_LIST, SHORT_LIST, Widget},
        switch::Toggle,
    },
};

/// Room for the words and rows of one frame.
pub struct Buffers<'a, I: InstrumentUi + 'a> {
    cells: [Cell; COLUMNS],
    rows: Rows<'a>,
    room: I::Room<'a>,
    #[cfg(feature = "settings")]
    choices: settings::Entries<'a>,
    #[cfg(feature = "models")]
    picks: [&'a str; PICKS],
}

impl<'a, I: InstrumentUi + 'a> Default for Buffers<'a, I> {
    fn default() -> Self {
        Self {
            cells: Default::default(),
            rows: NO_ROWS,
            room: Default::default(),
            #[cfg(feature = "settings")]
            choices: [[""; LONG_LIST]; COLUMNS],
            #[cfg(feature = "models")]
            picks: [""; PICKS],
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

/// Takes one [`Input`] at a time and describes the screen below the status bar
/// as a [`Frame`]. It works on a copy of what the synth plays: [`Nav::sync`]
/// refreshes it, and what the encoders change comes back as [`Action`]s for the
/// synth to carry out.
pub struct Nav<I: InstrumentUi> {
    ui: I,
    view: ViewId<I::OwnView>,
    /// The open page of the parameters.
    tab: usize,
    /// The page has the knobs of its model.
    #[cfg(feature = "models")]
    more: bool,
    /// The choice whose list is open over the page.
    #[cfg(feature = "models")]
    picking: Option<ParamIndex>,
    /// The row under the cursor of the view menu, while it is open.
    menu: Option<usize>,
    control: Option<Push>,
    shift: bool,
    value_pushes: [Option<Push>; COLUMNS],
    values: Values,
    loaded: Loaded,
    patches: PatchBrowser,
    #[cfg(feature = "settings")]
    settings: settings::SettingsPages,
    actions: Actions,
}

// `inline(never)` below keeps the screen's code small: all of it would go into the
// task that draws, some of it several times. Nothing here has a deadline. Which
// functions have it was found by building the firmware: measure before a change.
impl<I: InstrumentUi> Nav<I> {
    /// `values` hold what the screen shows until the synth says what it plays.
    pub fn new(ui: I, values: Values) -> Self {
        const { assert!(I::PROGRAMS.is_countable(), "a bank has over 255 programs") };
        Self {
            ui,
            view: ViewId::Parameters,
            tab: 0,
            #[cfg(feature = "models")]
            more: false,
            #[cfg(feature = "models")]
            picking: None,
            menu: None,
            control: None,
            shift: false,
            value_pushes: [None; COLUMNS],
            values,
            loaded: Loaded::default(),
            patches: PatchBrowser::new(I::PROGRAMS),
            #[cfg(feature = "settings")]
            settings: settings::SettingsPages::default(),
            actions: Actions::default(),
        }
    }

    /// The instrument's own state.
    pub fn ui(&self) -> &I {
        &self.ui
    }

    pub fn ui_mut(&mut self) -> &mut I {
        &mut self.ui
    }

    /// Takes what the synth now plays.
    #[inline(never)]
    pub fn sync(&mut self, snapshot: &I::Snapshot) {
        #[cfg(feature = "models")]
        self.close_empty_more();
        self.ui.sync(snapshot, &mut self.values);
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

    pub fn set_name(&mut self, bank: u8, program: u8, name: &str) {
        self.patches.set_name(bank, program, name);
    }

    /// The name of a program read again, as it was written over.
    pub fn forget_name(&mut self, bank: u8, program: u8) {
        self.patches.forget_name(bank, program);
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

    /// The bank the patches view lists: 0 for every bank, else from 1.
    pub fn bank_filter(&self) -> u8 {
        self.patches.bank()
    }

    /// Lists one bank of the patches view, or all of them with 0. Returns
    /// whether the screen may have changed.
    pub fn set_bank_filter(&mut self, bank: u8) -> bool {
        self.patches.set_bank(bank)
    }

    /// Whether a save waits for the player to confirm it.
    pub fn is_asking_to_save(&self) -> bool {
        self.patches.is_confirming()
    }

    fn has_settings(&self) -> bool {
        #[cfg(feature = "settings")]
        return self.settings.has_pages();
        #[cfg(not(feature = "settings"))]
        false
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
        self.actions.next()
    }

    pub fn view(&self) -> ViewId<I::OwnView> {
        self.view
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Whether the list of a [`Key::Pick`] is open.
    #[cfg(feature = "models")]
    pub fn is_picking(&self) -> bool {
        self.picking.is_some()
    }

    /// The open tab of the view.
    pub fn tab(&self) -> usize {
        match self.view {
            ViewId::Parameters => self.tab,
            #[cfg(feature = "settings")]
            ViewId::Settings => self.settings.tab(),
            ViewId::Patches | ViewId::Own(_) => 0,
        }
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
        #[cfg(feature = "models")]
        self.close_empty_more();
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
                    #[cfg(feature = "models")]
                    let shifted = shifted && self.picking.is_none();
                    if shifted && self.menu.is_none() {
                        let (ui, mut edit) = self.edit();
                        ui.shifted_click(&mut edit)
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
            Input::Transport => self.toggle_transport(),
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

    /// The instrument, and what it may change.
    fn edit(&mut self) -> (&mut I, Edit<'_>) {
        let edit = Edit {
            values: &mut self.values,
            actions: &mut self.actions,
        };
        (&mut self.ui, edit)
    }

    /// Whether the patches view has a Play button.
    fn offers_play(&self) -> bool {
        self.patches.actions() || I::PLAYS_WITHOUT_ACTIONS
    }

    fn toggle_transport(&mut self) -> bool {
        let (ui, mut edit) = self.edit();
        ui.toggle_transport(&mut edit)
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
        let Some(&Some(Shortcut { view, tab })) = I::SHORTCUTS.get(column) else {
            return false;
        };
        self.view = view;
        self.open_tab(tab.unwrap_or(self.tab));
        self.menu = None;
        true
    }

    fn open_tab(&mut self, tab: usize) {
        self.tab = tab;
        #[cfg(feature = "models")]
        {
            self.more = false;
            self.picking = None;
        }
    }

    /// Closes More if the model on screen has no settings, before another model
    /// can come: its knobs would replace those of the page without a push.
    #[cfg(feature = "models")]
    fn close_empty_more(&mut self) {
        self.more = self.more && self.ui.more(self.tab, &self.values).is_some();
    }

    fn turn(&mut self, detents: i8) -> bool {
        let pushed = match &mut self.control {
            Some(push) => {
                push.used = true;
                true
            }
            None => false,
        };
        let count = self.ui.views(self.has_settings()).views.len();
        if let Some(row) = &mut self.menu {
            *row = stepped(*row, detents, count);
            return true;
        }
        #[cfg(feature = "models")]
        if let Some(id) = self.picking {
            self.step_choice(id, detents);
            return true;
        }
        match self.view {
            ViewId::Patches => {
                let before = self.patches.selected();
                self.patches.turn_cursor(detents);
                let (bank, program) = self.patches.selected();
                if self.patches.autoloads() && (bank, program) != before {
                    self.actions.push(Action::Load { bank, program });
                }
            }
            ViewId::Parameters if pushed => {
                let pages = I::PAGES;
                let tab = (0..detents.unsigned_abs()).fold(self.tab, |tab, _| {
                    if detents > 0 {
                        pages.next_section(tab)
                    } else {
                        pages.previous_section(tab)
                    }
                });
                self.open_tab(tab);
            }
            ViewId::Parameters => {
                self.open_tab(stepped(self.tab, detents, I::PAGES.pages.len()));
            }
            #[cfg(feature = "settings")]
            ViewId::Settings => self.settings.turn_tab(detents),
            ViewId::Own(view) => return self.ui.turn_view(view, detents),
        }
        true
    }

    fn click(&mut self) -> bool {
        if let Some(row) = self.menu.take() {
            let views = self.ui.views(self.has_settings()).views;
            self.view = views.get(row).copied().unwrap_or(self.view);
            self.open_tab(self.tab);
            return true;
        }
        #[cfg(feature = "models")]
        if self.view == ViewId::Parameters {
            if self.picking.take().is_some() {
                return true;
            }
            self.picking = self.page_pick();
            if self.picking.is_some() {
                return true;
            }
        }
        if self.view == ViewId::Patches {
            let (bank, program) = self.patches.selected();
            self.actions.push(Action::Load { bank, program });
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
                    self.actions.push(Action::Save { bank, program });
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
                    self.actions.push(Action::Setting(change));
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
        #[cfg(feature = "models")]
        {
            self.picking = None;
        }
        self.menu = match self.menu {
            Some(_) => None,
            None => {
                let views = self.ui.views(self.has_settings()).views;
                views.iter().position(|&view| view == self.view)
            }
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
        if self.is_shifted() {
            let (ui, mut edit) = self.edit();
            if ui.shifted_turn(column, detents, &mut edit) {
                self.use_control();
                return true;
            }
        }
        if self.menu.is_some() {
            return false;
        }
        #[cfg(feature = "models")]
        if self.view == ViewId::Parameters {
            if column == 0
                && self.is_shifted()
                && let Some(id) = self.page_pick()
            {
                self.use_control();
                self.step_choice(id, detents);
                return true;
            }
            if self.picking.is_some() {
                return false;
            }
        }
        match self.view {
            ViewId::Patches if column == 0 => self.patches.turn_bank(turn.detents),
            ViewId::Patches => return false,
            ViewId::Parameters => self.turn_knob(column, turn),
            #[cfg(feature = "settings")]
            ViewId::Settings => {
                if let Some(change) = self.settings.turn(column, turn) {
                    self.actions.push(Action::Setting(change));
                }
            }
            ViewId::Own(view) => {
                let (ui, mut edit) = self.edit();
                if !ui.turn_value(view, column, turn, &mut edit) {
                    return false;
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
        let acted = match self.view {
            ViewId::Patches => match column {
                1 if self.patches.actions() => self.patches.ask_to_save(),
                2 if self.patches.actions() => {
                    self.actions.push(Action::Init);
                    true
                }
                3 if self.offers_play() => self.toggle_transport(),
                _ => false,
            },
            ViewId::Parameters => {
                // Only its own key acts while a list is open.
                #[cfg(feature = "models")]
                if self.picking.is_some() && !matches!(self.key(column), Some(Key::Pick { .. })) {
                    return false;
                }
                self.push_key(column);
                true
            }
            #[cfg(feature = "settings")]
            ViewId::Settings => {
                for change in self.settings.push(column) {
                    self.actions.push(Action::Setting(change));
                }
                true
            }
            ViewId::Own(view) => {
                let (ui, mut edit) = self.edit();
                ui.push_value(view, column, &mut edit)
            }
        };
        self.send_changes();
        acted
    }

    /// Asks the synth to set the parameters the encoders moved.
    #[inline(never)]
    fn send_changes(&mut self) {
        while let Some((param, value)) = self.values.take_changed() {
            self.actions.control(ControlMessage::SetParam {
                target: LayerTarget::Edit,
                param,
                value,
            });
        }
    }

    fn page(&self) -> &'static Page<I::Special, I::Picture> {
        &I::PAGES.pages[self.tab]
    }

    #[inline(never)]
    fn knobs(&self) -> &'static Knobs<I::Special> {
        #[cfg(feature = "models")]
        if self.more
            && let Some(knobs) = self.ui.more(self.tab, &self.values)
        {
            return knobs;
        }
        &self.page().knobs
    }

    fn turn_knob(&mut self, column: usize, turn: Turn) {
        let Some(&Some(knob)) = self.knobs().get(column) else {
            return;
        };
        match knob.control {
            Control::Param(id) | Control::Named(id, _) | Control::Wave(id, _) => {
                self.values.turn(id, turn);
            }
            Control::Special(special) => {
                let (ui, mut edit) = self.edit();
                ui.turn_special(special, turn, &mut edit);
            }
        }
    }

    /// The choice of the page's [`Key::Pick`].
    #[cfg(feature = "models")]
    #[inline(never)]
    fn page_pick(&self) -> Option<ParamIndex> {
        self.page().keys.iter().find_map(|key| match key {
            Some(Key::Pick { id, .. }) => Some(*id),
            _ => None,
        })
    }

    #[cfg(feature = "models")]
    fn step_choice(&mut self, id: ParamIndex, detents: i8) {
        let count = match self.values.spec(id).map(|spec| spec.kind) {
            Some(ParamKind::Choice { count, .. }) => count,
            _ => return,
        };
        let next = stepped(self.values.choice(id), detents, count);
        self.values.set(id, next as f32);
        self.send_changes();
    }

    /// The list of the open [`Key::Pick`], drawn as the menu is.
    #[cfg(feature = "models")]
    #[inline(never)]
    fn pick_list<'a>(&self, names: &'a mut [&'a str; PICKS]) -> Option<Menu<'a>> {
        let id = self.picking?;
        let ParamKind::Choice { count, label } = self.values.spec(id)?.kind else {
            return None;
        };
        let shown = count.min(PICKS);
        for (at, name) in names.iter_mut().take(shown).enumerate() {
            *name = label(at);
        }
        Some(Menu {
            items: &names[..shown],
            selected: self.values.choice(id),
        })
    }

    /// The key under `column`, if the page has one now.
    #[inline(never)]
    fn key(&self, column: usize) -> Option<Key> {
        let key = (*self.page().keys.get(column)?)?;
        let shown = match key {
            Key::Switch { id, .. } => self.ui.key_is_shown(id, &self.values),
            #[cfg(feature = "models")]
            Key::More { .. } => self.ui.more(self.tab, &self.values).is_some(),
            #[cfg(feature = "models")]
            Key::Pick { .. } => true,
            #[cfg(feature = "models")]
            Key::Custom { id, .. } => self.ui.key_is_shown(id, &self.values),
        };
        shown.then_some(key)
    }

    fn push_key(&mut self, column: usize) {
        match self.key(column) {
            Some(Key::Switch { id, .. }) => self.values.flip(id),
            #[cfg(feature = "models")]
            Some(Key::More { .. }) => self.more = !self.more,
            #[cfg(feature = "models")]
            Some(Key::Pick { id, .. }) => {
                self.picking = match self.picking {
                    Some(_) => None,
                    None => Some(id),
                };
            }
            #[cfg(feature = "models")]
            Some(Key::Custom { id, .. }) => {
                let (ui, mut edit) = self.edit();
                ui.push_custom(id, &mut edit);
            }
            None => {}
        }
    }

    #[inline(never)]
    fn toggle(&self, column: usize) -> Option<Toggle<'static>> {
        let toggle = match self.key(column)? {
            Key::Switch { label, id } => {
                let on = self.values.is_on(id);
                Toggle {
                    label: label.unwrap_or(if on { "On" } else { "Off" }),
                    on,
                }
            }
            #[cfg(feature = "models")]
            Key::More { label } => Toggle {
                label,
                on: self.more,
            },
            #[cfg(feature = "models")]
            Key::Pick { label, .. } => Toggle {
                label,
                on: self.picking.is_some(),
            },
            #[cfg(feature = "models")]
            Key::Custom { label, id } => Toggle {
                label,
                on: self.ui.custom_is_on(id, &self.values),
            },
        };
        Some(toggle)
    }

    /// The screen below the status bar, with its words in `buffers`.
    #[inline(never)]
    pub fn frame<'a>(
        &'a self,
        buffers: &'a mut Buffers<'a, I>,
    ) -> Frame<'a, I::Graph, I::Screen<'a>> {
        let Buffers {
            cells,
            rows,
            room,
            #[cfg(feature = "settings")]
            choices,
            #[cfg(feature = "models")]
            picks,
        } = buffers;
        let view = match self.view {
            ViewId::Patches => {
                let playing = self.ui.is_playing().filter(|_| self.offers_play());
                View::Patches(self.patches.view(rows, playing))
            }
            ViewId::Parameters => View::Parameters(self.parameters(cells)),
            #[cfg(feature = "settings")]
            ViewId::Settings => View::Settings(self.settings.view(choices)),
            ViewId::Own(view) => View::Own(self.ui.screen(view, &self.values, cells, room)),
        };
        let menu = self.menu.map(|selected| Menu {
            items: self.ui.views(self.has_settings()).names,
            selected,
        });
        #[cfg(feature = "models")]
        let menu = match menu {
            Some(menu) => Some(menu),
            None => self.pick_list(picks),
        };
        Frame { view, menu }
    }

    #[inline(never)]
    fn parameters<'a>(&self, cells: &'a mut [Cell; COLUMNS]) -> Parameters<'a, I::Graph> {
        let picture = self.page().picture;
        let rows = match picture {
            Some(_) => SHORT_LIST,
            None => LONG_LIST,
        };
        let mut columns = [None; COLUMNS];
        for ((column, knob), cell) in columns.iter_mut().zip(self.knobs()).zip(cells) {
            *column = knob.map(|knob| self.column(knob, rows, cell));
        }
        Parameters {
            tabs: I::PAGES.tabs,
            tab: self.tab,
            columns,
            toggles: core::array::from_fn(|column| self.toggle(column)),
            graph: picture.map(|picture| self.ui.graph(picture, &self.values)),
        }
    }

    fn column<'a>(&self, knob: Knob<I::Special>, rows: usize, cell: &'a mut Cell) -> Column<'a> {
        let Knob { label, control } = knob;
        let values = &self.values;
        match control {
            Control::Param(id) => {
                let write = |text: &mut _, spec: &_, value| self.ui.format(text, spec, value);
                column::parameter(cell, label, id, values, rows, write)
            }
            Control::Named(id, names) => {
                column::list(cell, label, names.len(), values.choice(id), rows, |n| {
                    names.get(n).copied().unwrap_or("")
                })
            }
            Control::Wave(id, waves) => {
                let selected = values.choice(id).min(waves.len() - 1);
                let (wave, name) = waves[selected];
                let widget = Widget::Shape {
                    wave,
                    name,
                    selected,
                    count: waves.len(),
                };
                Column { label, widget }
            }
            Control::Special(special) => self.ui.column(special, label, values, rows, cell),
        }
    }
}
