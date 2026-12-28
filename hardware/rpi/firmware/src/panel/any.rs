//! The panel of the instrument the Mini is: an enum over the instruments'
//! panels, with what the board asks of either.

use noctum_hesper::instrument::PatchName;
use noctum_hesper_panel as hesper;
use noctum_hesper_panel::{
    Host,
    ui::{
        nav::{Input, Instrument},
        settings::PageSpec,
        views::status_bar::StatusBar,
    },
};
use noctum_selkie_panel as selkie;

use crate::{instrument::InstrumentKind, panel::display::Links};

/// The status bar's title while Selkie plays.
const SELKIE_TITLE: &str = "SELKIE";

pub enum AnyPanel {
    Hesper(Box<hesper::Panel>),
    Selkie(Box<selkie::Panel>),
}

/// The same call on whichever panel it is.
macro_rules! either {
    ($self:expr, $panel:ident => $call:expr) => {
        match $self {
            AnyPanel::Hesper($panel) => $call,
            AnyPanel::Selkie($panel) => $call,
        }
    };
}

impl AnyPanel {
    /// A new panel for `kind`, which the status bar calls `title` for the
    /// Rev2. `hesper` says what Hesper has.
    pub fn new(
        kind: InstrumentKind,
        title: &'static str,
        hesper: Instrument,
        pages: &'static [PageSpec],
        program_actions: bool,
    ) -> Self {
        match kind {
            InstrumentKind::Hesper => {
                let mut panel = hesper::Panel::new(title, hesper).with_settings(pages);
                if program_actions {
                    panel = panel.with_program_actions();
                }
                Self::Hesper(Box::new(panel))
            }
            InstrumentKind::Selkie => {
                let mut panel = selkie::Panel::new(SELKIE_TITLE).with_settings(pages);
                if program_actions {
                    panel = panel.with_program_actions();
                }
                Self::Selkie(Box::new(panel))
            }
        }
    }

    pub fn kind(&self) -> InstrumentKind {
        match self {
            Self::Hesper(_) => InstrumentKind::Hesper,
            Self::Selkie(_) => InstrumentKind::Selkie,
        }
    }

    pub fn tick(&mut self, links: &Links) -> Option<StatusBar> {
        match self {
            Self::Hesper(panel) => panel.tick(links.status),
            Self::Selkie(panel) => panel.tick(links.status),
        }
    }

    /// Takes in what the instrument plays.
    pub fn sync(&mut self, links: &Links) {
        match self {
            Self::Hesper(panel) => panel.sync(links.mirror, links.status),
            Self::Selkie(panel) => panel.sync(links.selkie_mirror, links.status),
        }
    }

    pub fn handle(&mut self, input: Input, host: &mut impl Host) -> bool {
        either!(self, panel => panel.handle(input, host))
    }

    pub fn missing_name(&self) -> Option<(u8, u8)> {
        either!(self, panel => panel.missing_name())
    }

    pub fn set_name(&mut self, bank: u8, program: u8, name: &str) {
        match self {
            Self::Hesper(panel) => {
                let mut fitted = PatchName::new();
                for character in name.chars() {
                    if fitted.push(character).is_err() {
                        break;
                    }
                }
                panel.set_name(bank, program, &fitted);
            }
            Self::Selkie(panel) => panel.set_name(bank, program, name),
        }
    }

    pub fn forget_name(&mut self, bank: u8, program: u8) {
        either!(self, panel => panel.forget_name(bank, program));
    }

    pub fn set_choices(&mut self, page: usize, item: usize, names: &[&str]) {
        either!(self, panel => panel.set_choices(page, item, names));
    }

    pub fn set_active(&mut self, page: usize, item: usize, index: usize) {
        either!(self, panel => panel.set_active(page, item, index));
    }

    pub fn set_visible(&mut self, page: usize, item: usize, visible: bool) {
        either!(self, panel => panel.set_visible(page, item, visible));
    }

    pub fn set_text(&mut self, page: usize, item: usize, text: &str) {
        either!(self, panel => panel.set_text(page, item, text));
    }

    pub fn set_qr(&mut self, page: usize, item: usize, size: usize, modules: &[u8]) {
        either!(self, panel => panel.set_qr(page, item, size, modules));
    }

    pub fn set_midi_channel(&mut self, channel: usize) {
        either!(self, panel => panel.set_midi_channel(channel));
    }

    pub fn set_autoload(&mut self, on: bool) {
        either!(self, panel => panel.set_autoload(on));
    }

    pub fn bank_filter(&self) -> u8 {
        either!(self, panel => panel.bank_filter())
    }

    pub fn set_bank_filter(&mut self, bank: u8) {
        either!(self, panel => panel.set_bank_filter(bank));
    }
}
