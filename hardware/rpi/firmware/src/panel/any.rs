//! The panel of the instrument the Mini is: an enum over the instruments'
//! panels, with what the board asks of either.

use synth_chimera_panel as chimera;
use synth_prophet::rev2::PatchName;
use synth_prophet_rev2_panel as rev2;
use synth_prophet_rev2_panel::{
	Host,
	ui::{
		nav::{Input, Instrument},
		settings::PageSpec,
		views::status_bar::StatusBar,
	},
};

use crate::{instrument::InstrumentKind, panel::display::Links};

/// The status bar's title while Chimera plays.
const CHIMERA_TITLE: &str = "CHIMERA";

pub enum AnyPanel {
	Rev2(Box<rev2::Panel>),
	Chimera(Box<chimera::Panel>),
}

/// The same call on whichever panel it is.
macro_rules! either {
	($self:expr, $panel:ident => $call:expr) => {
		match $self {
			AnyPanel::Rev2($panel) => $call,
			AnyPanel::Chimera($panel) => $call,
		}
	};
}

impl AnyPanel {
	/// A new panel for `kind`, which the status bar calls `title` for the
	/// Rev2. `rev2` says what the Rev2 has.
	pub fn new(
		kind: InstrumentKind,
		title: &'static str,
		rev2: Instrument,
		pages: &'static [PageSpec],
		program_actions: bool,
	) -> Self {
		match kind {
			InstrumentKind::Rev2 => {
				let mut panel = rev2::Panel::new(title, rev2).with_settings(pages);
				if program_actions {
					panel = panel.with_program_actions();
				}
				Self::Rev2(Box::new(panel))
			}
			InstrumentKind::Chimera => {
				let mut panel = chimera::Panel::new(CHIMERA_TITLE).with_settings(pages);
				if program_actions {
					panel = panel.with_program_actions();
				}
				Self::Chimera(Box::new(panel))
			}
		}
	}

	pub fn kind(&self) -> InstrumentKind {
		match self {
			Self::Rev2(_) => InstrumentKind::Rev2,
			Self::Chimera(_) => InstrumentKind::Chimera,
		}
	}

	pub fn tick(&mut self, links: &Links) -> Option<StatusBar> {
		match self {
			Self::Rev2(panel) => panel.tick(links.status),
			Self::Chimera(panel) => panel.tick(links.status),
		}
	}

	/// Takes in what the instrument plays.
	pub fn sync(&mut self, links: &Links) {
		match self {
			Self::Rev2(panel) => panel.sync(links.mirror, links.status),
			Self::Chimera(panel) => panel.sync(links.chimera_mirror, links.status),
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
			Self::Rev2(panel) => {
				let mut fitted = PatchName::new();
				for character in name.chars() {
					if fitted.push(character).is_err() {
						break;
					}
				}
				panel.set_name(bank, program, &fitted);
			}
			Self::Chimera(panel) => panel.set_name(bank, program, name),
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
