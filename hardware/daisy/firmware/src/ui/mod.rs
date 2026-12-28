//! The front panel's hardware: a 320×240 ILI9341 screen on SPI1 and five
//! encoders. What the screen shows is for
//! `noctum-panel` and the panel crate of each instrument.
//!
//! Wiring: CS D7, RESET D5, DC D6, SDI D10, SCK D8, LED D4, VCC 3V3, GND.
//!
//! Real-time producers write [`UiStatus`](noctum_panel::UiStatus); a
//! thread-mode task, below audio and USB, reads it and redraws what changed.
//! Only the `screen` feature builds the task.

#[cfg(all(target_arch = "arm", feature = "screen"))]
mod bus;
#[cfg(all(target_arch = "arm", feature = "screen"))]
mod display;
pub mod encoders;

#[cfg(all(target_arch = "arm", feature = "screen"))]
#[cfg(all(target_arch = "arm", feature = "screen", feature = "selkie"))]
pub use display::selkie;
#[cfg(all(target_arch = "arm", feature = "screen"))]
pub use display::{Links, Screen, spawn, wire};
