//! MIDI clock and import of instrument program dumps.

pub mod clock;
pub mod program;

// Temporary: the old paths, until the rest of the workspace imports them
// from the instrument modules.
pub use crate::{
    prophet_08::midi as p08,
    prophet_rev2::{midi as rev2, units as prophet},
};
