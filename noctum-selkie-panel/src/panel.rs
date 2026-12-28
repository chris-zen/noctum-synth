//! The panel as a project drives it.

pub use noctum_panel::nav::panel::REFRESH_MILLIS;

use noctum_panel::{Host, UiStatus, nav::Input, views::status_bar::StatusBar};

use crate::{
    graph::Graph,
    matrix::MatrixScreen,
    mirror::PatchMirror,
    ui::{SelkieUi, init_values},
};

/// The voices of the instrument, for the status bar.
const VOICES: usize = 1;

/// Room for the words and rows of one frame.
pub type Buffers<'a> = noctum_panel::nav::Buffers<'a, SelkieUi>;

/// The screen below the status bar.
pub type Frame<'a> = noctum_panel::views::frame::Frame<'a, Graph, MatrixScreen<'a>>;

/// The shared [`Panel`](noctum_panel::Panel) for a Selkie.
// Not an alias: `sync` passes on more, and these methods are compiled in this
// crate instead of in the one that calls them.
pub struct Panel(noctum_panel::Panel<SelkieUi>);

impl Panel {
    /// A panel that the status bar calls `title`. It shows a new patch until the
    /// synth says what it plays.
    pub fn new(title: &'static str) -> Self {
        Self(noctum_panel::Panel::new(
            title,
            VOICES,
            SelkieUi::new(),
            init_values(),
        ))
    }

    /// Offers saving the patch that plays into the slot under the cursor of the
    /// patches view, and replacing it with the init patch. For a host that
    /// implements [`Host::save_program`] and [`Host::init_patch`].
    pub fn with_program_actions(self) -> Self {
        Self(self.0.with_program_actions())
    }

    /// The MIDI channel the host listens to, 0 for omni, so that MIDI Ch of the
    /// MISC page shows it and chooses it. A host that never calls this listens to
    /// all, and the knob stays there.
    pub fn set_midi_channel(&mut self, channel: usize) {
        self.0.update(|ui| ui.set_midi_channel(channel));
    }

    /// Whether moving the cursor of the patches view onto another program loads
    /// it.
    pub fn set_autoload(&mut self, on: bool) {
        self.0.set_autoload(on);
    }

    /// The bank the patches view lists: 0 for both, 1 factory, 2 user.
    pub fn bank_filter(&self) -> u8 {
        self.0.bank_filter()
    }

    pub fn set_bank_filter(&mut self, bank: u8) {
        self.0.set_bank_filter(bank);
    }

    /// A program was written over: its name must be read again.
    pub fn forget_name(&mut self, bank: u8, program: u8) {
        self.0.forget_name(bank, program);
    }

    /// Adds a settings view to the menu, with these pages.
    #[cfg(feature = "settings")]
    pub fn with_settings(self, pages: &'static [noctum_panel::settings::PageSpec]) -> Self {
        Self(self.0.with_settings(pages))
    }

    /// The options of a choice, as the project has them now.
    #[cfg(feature = "settings")]
    pub fn set_choices(&mut self, page: usize, item: usize, names: &[&str]) {
        self.0.set_choices(page, item, names);
    }

    /// The option of a choice that is in use. Also puts the cursor there.
    #[cfg(feature = "settings")]
    pub fn set_active(&mut self, page: usize, item: usize, index: usize) {
        self.0.set_active(page, item, index);
    }

    /// Shows or takes away an item of the settings: a hidden one draws nothing
    /// and its encoder does nothing.
    #[cfg(feature = "settings")]
    pub fn set_visible(&mut self, page: usize, item: usize, visible: bool) {
        self.0.set_visible(page, item, visible);
    }

    /// The words of an info item.
    #[cfg(feature = "settings")]
    pub fn set_text(&mut self, page: usize, item: usize, text: &str) {
        self.0.set_text(page, item, text);
    }

    /// A QR code of `size` modules a side for a QR item, with `modules` row by
    /// row, most significant bit first.
    #[cfg(feature = "settings")]
    pub fn set_qr(&mut self, page: usize, item: usize, size: usize, modules: &[u8]) {
        self.0.set_qr(page, item, size, modules);
    }

    /// One refresh period has passed. Gives the status bar if it changed.
    pub fn tick(&mut self, status: &UiStatus) -> Option<StatusBar> {
        self.0.tick(status)
    }

    /// Takes in what the synth plays. Call it before [`Panel::handle`], so that
    /// inputs act on the latest.
    pub fn sync(&mut self, mirror: &PatchMirror, status: &UiStatus) {
        self.0.sync(mirror, status);
        self.0
            .update(|ui| ui.set_master_volume(status.master_volume()));
    }

    /// Acts on one input. `false` if the host dropped something it asked for.
    pub fn handle(&mut self, input: Input, host: &mut impl Host) -> bool {
        self.0.handle(input, host)
    }

    /// A program, as bank and number from 0, whose name the panel shows but
    /// does not have. Answer with [`Panel::set_name`], also for a slot that is
    /// empty: it is asked for until it has a name.
    pub fn missing_name(&self) -> Option<(u8, u8)> {
        self.0.missing_name()
    }

    pub fn set_name(&mut self, bank: u8, program: u8, name: &str) {
        self.0.set_name(bank, program, name);
    }

    /// The screen below the status bar, if it changed since the last call.
    pub fn frame<'a>(&'a mut self, buffers: &'a mut Buffers<'a>) -> Option<Frame<'a>> {
        self.0.frame(buffers)
    }
}
