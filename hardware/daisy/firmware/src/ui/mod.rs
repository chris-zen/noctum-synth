//! The front panel: a 320×240 ILI9341 screen on SPI1.
//!
//! Wiring: CS D7, RESET D5, DC D6, SDI D10, SCK D8, LED D4, VCC 3V3, GND.
//!
//! Real-time producers write [`UiStatus`]; a thread-mode task, below audio and
//! USB, reads it and redraws what changed. Only the `screen` feature builds the
//! task.
//!
//! Drawing needs no hardware: the [`StatusBar`](views::status_bar::StatusBar)
//! and, below it, a [`Frame`](views::frame::Frame) render their state on any
//! [`DrawTarget`](embedded_graphics::draw_target::DrawTarget), so the host tests
//! draw the same screens.

#[cfg(all(target_arch = "arm", feature = "screen"))]
mod bus;
#[cfg(all(target_arch = "arm", feature = "screen"))]
mod display;
pub mod draw;
pub mod encoders;
#[cfg(test)]
mod examples;
pub mod mirror;
pub mod nav;
mod status;
#[cfg(test)]
mod testing;
pub mod views;
pub mod widgets;

#[cfg(all(target_arch = "arm", feature = "screen"))]
pub use display::{Links, Screen, spawn, wire};
pub use status::UiStatus;

pub const SCREEN_WIDTH: u32 = 320;
pub const SCREEN_HEIGHT: u32 = 240;
