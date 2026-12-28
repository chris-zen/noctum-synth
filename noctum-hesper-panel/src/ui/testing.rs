//! What a frame puts on a screen in memory.

extern crate std;

use std::vec::Vec;

use embedded_graphics::pixelcolor::Rgb565;

pub(crate) use noctum_panel::testing::{Band, UNTOUCHED, WIDTH};

use crate::ui::views::frame::Frame;

/// The whole screen with `frame` on it.
pub(crate) fn pixels(frame: &Frame<'_>) -> Vec<Rgb565> {
    noctum_panel::testing::pixels(|screen| frame.draw(screen))
}
