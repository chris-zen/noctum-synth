//! The panel as a project drives it.

use synth_prophet::rev2::PatchName;

use crate::ui::{
    host::Host,
    mirror::PatchMirror,
    nav::{Action, Buffers, Input, Instrument, Nav},
    status::{StatusReader, UiStatus},
    views::{frame::Frame, layers::LayerSide, status_bar::StatusBar},
};

/// How often [`Panel::tick`] expects to be called. The status bar's meters and
/// flashes count these ticks.
pub const REFRESH_MILLIS: u64 = 33;

pub struct Panel {
    nav: Nav,
    reader: StatusReader,
    /// The status bar last handed out.
    shown: Option<StatusBar>,
    /// The frame changed since it was last handed out.
    stale: bool,
}

impl Panel {
    /// A panel for `instrument`, which the status bar calls `title`.
    pub fn new(title: &'static str, instrument: Instrument) -> Self {
        Self {
            nav: Nav::new(instrument),
            reader: StatusReader::new(title, instrument.voices),
            shown: None,
            stale: true,
        }
    }

    /// Offers saving the patch that plays into the program under the cursor
    /// of the patches view, and replacing it with the init patch. For a host
    /// that implements [`Host::save_program`] and [`Host::init_patch`].
    pub fn with_program_actions(mut self) -> Self {
        self.nav.set_program_actions(true);
        self
    }

    /// The MIDI channel the host listens to, 0 for omni, so that the MIDI Ch.
    /// of the parameters shows it and chooses it. A host that never calls this
    /// has none to choose.
    pub fn set_midi_channel(&mut self, channel: usize) {
        self.stale |= self.nav.set_midi_channel(Some(channel));
    }

    /// Whether moving the cursor of the patches view onto another program
    /// loads it: the host's choice, as a setting.
    pub fn set_autoload(&mut self, on: bool) {
        self.stale |= self.nav.set_autoload(on);
    }

    /// The bank the patches view lists: 0 for every bank, else 1 to 8. The host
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
    pub fn with_settings(mut self, pages: &'static [crate::ui::settings::PageSpec]) -> Self {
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
        bar.layer = self.nav.edit_layer().map(|layer| match layer {
            LayerSide::A => 'A',
            LayerSide::B => 'B',
        });
        if self.shown == Some(bar) {
            return None;
        }
        self.shown = Some(bar);
        Some(bar)
    }

    /// Takes in what the synth plays. Call it before [`Panel::handle`], so that
    /// inputs act on the latest.
    pub fn sync(&mut self, mirror: &PatchMirror, status: &UiStatus) {
        self.stale |= mirror.read(|snapshot| self.nav.sync(snapshot));
        self.stale |= self.nav.set_playback(status.playback());
        self.stale |= self.nav.set_loaded(status.program());
        self.stale |= self.nav.set_master_volume(status.master_volume());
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
    /// does not have. Answer with [`Panel::set_name`].
    pub fn missing_name(&self) -> Option<(u8, u8)> {
        self.nav.missing_name()
    }

    pub fn set_name(&mut self, bank: u8, program: u8, name: &PatchName) {
        self.nav.set_name(bank, program, name);
        self.stale = true;
    }

    /// The screen below the status bar, if it changed since the last call.
    pub fn frame<'a>(&'a mut self, buffers: &'a mut Buffers<'a>) -> Option<Frame<'a>> {
        if !core::mem::take(&mut self.stale) {
            return None;
        }
        Some(self.nav.frame(buffers))
    }
}

#[cfg(test)]
mod tests {
    use synth_prophet::rev2::{ControlMessage, PatchName};

    use crate::ui::{
        host::Host,
        mirror::PatchMirror,
        nav::{Buffers, Input, Instrument},
        panel::Panel,
        status::UiStatus,
    };

    /// A host that counts what it is asked, and refuses it all or takes it all.
    struct Counting {
        accept: bool,
        asked: usize,
    }

    impl Host for Counting {
        fn control(&mut self, _: ControlMessage) -> bool {
            self.asked += 1;
            self.accept
        }

        fn load_program(&mut self, _: u8, _: u8) -> bool {
            self.asked += 1;
            self.accept
        }
    }

    fn panel() -> Panel {
        let instrument = Instrument {
            voices: 6,
            layers: 2,
        };
        Panel::new("TEST", instrument)
    }

    fn draw(panel: &mut Panel) -> bool {
        let mut buffers = Buffers::default();
        panel.frame(&mut buffers).is_some()
    }

    #[test]
    fn the_status_bar_is_given_once_until_it_changes() {
        let status = UiStatus::new();
        let mut panel = panel();
        assert!(panel.tick(&status).is_some());
        assert!(panel.tick(&status).is_none());
    }

    #[test]
    fn a_frame_is_given_only_when_something_changed() {
        let mut panel = panel();
        assert!(draw(&mut panel));
        assert!(!draw(&mut panel));

        let mut host = Counting {
            accept: true,
            asked: 0,
        };
        panel.handle(Input::ValueTurn(0, 1), &mut host);
        assert!(draw(&mut panel));
        assert!(!draw(&mut panel));

        // The synth has nothing new, and a name arriving is a change.
        panel.sync(&PatchMirror::new(), &UiStatus::new());
        assert!(!draw(&mut panel));
        let mut name = PatchName::new();
        name.push_str("Warm Pad").unwrap();
        panel.set_name(0, 0, &name);
        assert!(draw(&mut panel));
    }

    #[test]
    fn handle_says_whether_the_host_took_what_it_asked() {
        let mut panel = panel();
        let mut host = Counting {
            accept: true,
            asked: 0,
        };
        assert!(panel.handle(Input::ValueTurn(0, 1), &mut host));
        assert_eq!(host.asked, 1);

        host.accept = false;
        assert!(!panel.handle(Input::ValueTurn(0, 1), &mut host));
        assert_eq!(host.asked, 2);

        // An input that asks for nothing is not a drop.
        assert!(panel.handle(Input::Press, &mut host));
        assert_eq!(host.asked, 2);
    }
}
