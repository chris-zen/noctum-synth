//! The front panel screen: a 320×240 ILI9341 on SPI1.
//!
//! Wiring: CS D7, RESET D5, DC D6, SDI D10, SCK D8, LED D4, VCC 3V3, GND.
//!
//! Real-time producers write [`UiStatus`]; a thread-mode task, below audio and
//! USB, reads it and redraws what changed. What the screen shows is drawn by
//! [`synth_micro_ui`]. Only the `screen` feature builds the task.

#[cfg(all(target_arch = "arm", feature = "screen"))]
mod bus;
#[cfg(all(target_arch = "arm", feature = "screen"))]
mod display;
mod status;

#[cfg(all(target_arch = "arm", feature = "screen"))]
pub use display::{Screen, spawn};
pub use status::UiStatus;
