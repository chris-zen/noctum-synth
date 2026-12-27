//! A front panel UI for a 320x240 screen and five encoders, without the hardware
//! and without an instrument.
//!
//! An instrument's own panel crate implements [`InstrumentUi`](nav::InstrumentUi):
//! which parameters are on which page, and how its special views look. [`Panel`]
//! runs it.

#![no_std]

pub mod draw;
pub mod encoders;
pub mod host;
pub mod mirror;
pub mod nav;
#[cfg(feature = "settings")]
pub mod settings;
pub mod status;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod views;
pub mod widgets;

pub use host::Host;
pub use mirror::Mirror;
pub use nav::Panel;
pub use status::UiStatus;

/// The size of the screen, in pixels.
pub const SCREEN_WIDTH: u32 = 320;
pub const SCREEN_HEIGHT: u32 = 240;
