//! Which instrument the Mini is.
//!
//! The player chooses one on the Settings view ([`select`]); MIDI follows that
//! choice. The audio thread needs a moment to fade the other one out, and says
//! when it plays the new one ([`set_active`]); the screen follows that, so that
//! it never shows one instrument with the state of the other.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InstrumentKind {
	#[default]
	Rev2,
	Chimera,
}

impl InstrumentKind {
	/// In the order of the settings page.
	pub const ALL: [Self; 2] = [Self::Rev2, Self::Chimera];

	/// Its name in the settings file.
	pub const fn name(self) -> &'static str {
		match self {
			Self::Rev2 => "rev2",
			Self::Chimera => "chimera",
		}
	}

	pub fn parse(text: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|kind| kind.name() == text)
	}

	pub const fn index(self) -> usize {
		self as usize
	}

	fn from_index(index: u8) -> Self {
		Self::ALL
			.get(usize::from(index))
			.copied()
			.unwrap_or_default()
	}
}

static SELECTED: AtomicU8 = AtomicU8::new(0);
static ACTIVE: AtomicU8 = AtomicU8::new(0);

/// The player's choice.
pub fn select(kind: InstrumentKind) {
	SELECTED.store(kind as u8, Ordering::Release);
}

pub fn selected() -> InstrumentKind {
	InstrumentKind::from_index(SELECTED.load(Ordering::Acquire))
}

/// The audio thread plays `kind`, and has said all about it to the screen.
pub fn set_active(kind: InstrumentKind) {
	ACTIVE.store(kind as u8, Ordering::Release);
}

/// The one the audio thread plays.
pub fn active() -> InstrumentKind {
	InstrumentKind::from_index(ACTIVE.load(Ordering::Acquire))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_are_read_back_and_anything_else_is_no_choice() {
		for kind in InstrumentKind::ALL {
			assert_eq!(InstrumentKind::parse(kind.name()), Some(kind));
			assert_eq!(InstrumentKind::from_index(kind as u8), kind);
		}
		assert_eq!(InstrumentKind::parse("Chimera"), None);
		assert_eq!(InstrumentKind::parse(""), None);
		assert_eq!(InstrumentKind::default(), InstrumentKind::Rev2);
	}
}
