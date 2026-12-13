//! Screen widgets for the Noctum Micro front panel.
//!
//! Drawing only: every widget renders its state on any
//! [`DrawTarget`](embedded_graphics::draw_target::DrawTarget).
#![no_std]

pub mod status_bar;

pub use status_bar::{METER_SEGMENTS, MidiLink, STATUS_BAR_HEIGHT, StatusBar, meter_segments};

pub const SCREEN_WIDTH: u32 = 320;
pub const SCREEN_HEIGHT: u32 = 240;
