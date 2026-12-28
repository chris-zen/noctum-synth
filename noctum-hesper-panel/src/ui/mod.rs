//! What the screen shows and what the encoders change: the state machine, the
//! views and the widgets, the status the synth reports, and the [`Panel`] a
//! project drives.

#[cfg(test)]
mod examples;
pub mod mirror;
pub mod nav;
pub mod panel;
pub mod pattern;
pub mod status;
#[cfg(test)]
mod testing;
pub mod views;

#[cfg(feature = "settings")]
pub use noctum_panel::settings;
pub use noctum_panel::{SCREEN_HEIGHT, SCREEN_WIDTH, draw, host, widgets};
