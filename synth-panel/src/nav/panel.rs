//! The panel as a project drives it.

#[cfg(feature = "settings")]
use crate::settings::PageSpec;
use crate::{
    host::Host,
    mirror::Mirror,
    nav::{
        action::Action,
        input::Input,
        instrument::InstrumentUi,
        shell::{Buffers, Nav},
        values::Values,
    },
    status::{StatusReader, UiStatus},
    views::{frame::Frame, status_bar::StatusBar},
};

/// How often [`Panel::tick`] expects to be called. The status bar's meters and
/// flashes count these ticks.
pub const REFRESH_MILLIS: u64 = 33;

/// The panel of an instrument. It keeps no clock: call [`Panel::tick`] every
/// [`REFRESH_MILLIS`].
pub struct Panel<I: InstrumentUi> {
    nav: Nav<I>,
    reader: StatusReader,
    /// The status bar last handed out.
    shown: Option<StatusBar>,
    /// The frame changed since it was last handed out.
    stale: bool,
}

impl<I: InstrumentUi> Panel<I> {
    /// A panel that the status bar calls `title`, for a synth of `voices`.
    /// `values` hold the patch that the synth starts with.
    pub fn new(title: &'static str, voices: usize, ui: I, values: Values) -> Self {
        Self {
            nav: Nav::new(ui, values),
            reader: StatusReader::new(title, voices, I::quiet_volume),
            shown: None,
            stale: true,
        }
    }

    /// Changes the instrument's own state. `change` returns whether the screen
    /// may have changed.
    pub fn update(&mut self, change: impl FnOnce(&mut I) -> bool) {
        self.stale |= change(self.nav.ui_mut());
    }

    /// Offers saving the patch that plays into the program under the cursor
    /// of the patches view, and replacing it with the init patch. For a host
    /// that implements [`Host::save_program`] and [`Host::init_patch`].
    pub fn with_program_actions(mut self) -> Self {
        self.nav.set_program_actions(true);
        self
    }

    /// Whether moving the cursor of the patches view onto another program
    /// loads it: the host's choice, as a setting.
    pub fn set_autoload(&mut self, on: bool) {
        self.stale |= self.nav.set_autoload(on);
    }

    /// The bank the patches view lists: 0 for every bank, else from 1. The host
    /// may keep it for the next start.
    pub fn bank_filter(&self) -> u8 {
        self.nav.bank_filter()
    }

    /// Lists one bank of the patches view, or all of them with 0.
    pub fn set_bank_filter(&mut self, bank: u8) {
        self.stale |= self.nav.set_bank_filter(bank);
    }

    /// A program was written over: its name must be read again.
    pub fn forget_name(&mut self, bank: u8, program: u8) {
        self.nav.forget_name(bank, program);
        self.stale = true;
    }

    /// Adds a settings view to the menu, with these pages.
    #[cfg(feature = "settings")]
    pub fn with_settings(mut self, pages: &'static [PageSpec]) -> Self {
        self.nav.set_settings(pages);
        self
    }

    /// The options of a choice, as the project has them now.
    #[cfg(feature = "settings")]
    pub fn set_choices(&mut self, page: usize, item: usize, names: &[&str]) {
        self.nav.set_choices(page, item, names);
        self.stale = true;
    }

    /// The option of a choice that is in use. Also puts the cursor there.
    #[cfg(feature = "settings")]
    pub fn set_active(&mut self, page: usize, item: usize, index: usize) {
        self.nav.set_active(page, item, index);
        self.stale = true;
    }

    /// Shows or takes away an item of the settings: a hidden one draws nothing
    /// and its encoder does nothing.
    #[cfg(feature = "settings")]
    pub fn set_visible(&mut self, page: usize, item: usize, visible: bool) {
        self.nav.set_visible(page, item, visible);
        self.stale = true;
    }

    /// The words of an info item.
    #[cfg(feature = "settings")]
    pub fn set_text(&mut self, page: usize, item: usize, text: &str) {
        self.nav.set_text(page, item, text);
        self.stale = true;
    }

    /// A QR code of `size` modules a side for a QR item, with `modules` row by
    /// row, most significant bit first.
    #[cfg(feature = "settings")]
    pub fn set_qr(&mut self, page: usize, item: usize, size: usize, modules: &[u8]) {
        self.nav.set_qr(page, item, size, modules);
        self.stale = true;
    }

    /// One refresh period has passed. Gives the status bar if it changed.
    pub fn tick(&mut self, status: &UiStatus) -> Option<StatusBar> {
        let mut bar = self.reader.read(status);
        bar.layer = self.nav.ui().layer_mark();
        if self.shown == Some(bar) {
            return None;
        }
        self.shown = Some(bar);
        Some(bar)
    }

    /// Takes in what the synth plays. Call it before [`Panel::handle`], so that
    /// inputs act on the latest.
    pub fn sync(&mut self, mirror: &Mirror<I::Snapshot>, status: &UiStatus) {
        self.stale |= mirror.read(|snapshot| self.nav.sync(snapshot));
        self.stale |= self.nav.set_loaded(status.program());
    }

    /// Acts on one input. `false` if the host dropped something it asked for.
    pub fn handle(&mut self, input: Input, host: &mut impl Host) -> bool {
        self.stale |= self.nav.handle(input);
        let mut accepted = true;
        while let Some(action) = self.nav.next_action() {
            accepted &= match action {
                Action::Control(command) => host.control(command),
                Action::Load { bank, program } => host.load_program(bank, program),
                Action::MidiChannel(channel) => host.set_midi_channel(channel),
                Action::Save { bank, program } => host.save_program(bank, program),
                Action::Init => host.init_patch(),
                #[cfg(feature = "settings")]
                Action::Setting(change) => host.setting(change),
            };
        }
        accepted
    }

    /// A program, as bank and number from 0, whose name the panel shows but
    /// does not have. Answer with [`Panel::set_name`], also for a slot that is
    /// empty: it is asked for until it has a name.
    pub fn missing_name(&self) -> Option<(u8, u8)> {
        self.nav.missing_name()
    }

    pub fn set_name(&mut self, bank: u8, program: u8, name: &str) {
        self.nav.set_name(bank, program, name);
        self.stale = true;
    }

    /// The screen below the status bar, if it changed since the last call.
    pub fn frame<'a>(
        &'a mut self,
        buffers: &'a mut Buffers<'a, I>,
    ) -> Option<Frame<'a, I::Graph, I::Screen<'a>>> {
        if !core::mem::take(&mut self.stale) {
            return None;
        }
        Some(self.nav.frame(buffers))
    }
}
