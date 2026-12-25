//! What the screen shows and what the encoders change: the state machine, the
//! views and the widgets, the status the synth reports, and the [`Panel`] a
//! project drives.

pub mod draw;
#[cfg(test)]
mod examples;
pub mod host;
pub mod mirror;
pub mod nav;
pub mod panel;
pub mod pattern;
#[cfg(feature = "settings")]
pub mod settings;
pub mod status;
#[cfg(test)]
mod testing;
pub mod views;
pub mod widgets;

pub const SCREEN_WIDTH: u32 = 320;
pub const SCREEN_HEIGHT: u32 = 240;
