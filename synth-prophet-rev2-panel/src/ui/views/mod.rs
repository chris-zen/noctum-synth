//! What the screen shows: the status bar and, below it, one view and the view
//! menu.

pub mod frame;
pub mod layers;
pub mod menu;
pub mod modulation;
pub mod parameters;
pub mod patches;
pub mod sequencer;
#[cfg(feature = "settings")]
pub mod settings;
pub mod status_bar;
