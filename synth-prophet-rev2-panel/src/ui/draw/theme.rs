//! Colours shared by every view.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

pub const BACKGROUND: Rgb565 = Rgb565::BLACK;
pub const PANEL: Rgb565 = Rgb565::new(4, 8, 4);
pub const LABEL: Rgb565 = Rgb565::new(16, 33, 16);
pub const DIM: Rgb565 = Rgb565::new(8, 16, 8);
pub const TEXT: Rgb565 = Rgb565::WHITE;
pub const ACCENT: Rgb565 = Rgb565::new(10, 53, 20);
pub const ON: Rgb565 = Rgb565::new(0, 56, 8);
pub const RECORD: Rgb565 = Rgb565::new(31, 12, 4);
/// Layer B, and a program changed since it was loaded.
pub const SECOND: Rgb565 = Rgb565::new(31, 39, 8);
/// One per sequencer track.
pub const TRACKS: [Rgb565; 4] = [
    ACCENT,
    SECOND,
    Rgb565::new(11, 42, 31),
    Rgb565::new(31, 30, 22),
];
/// A sequencer step that does not play.
pub const UNUSED: Rgb565 = Rgb565::new(5, 9, 5);
/// Behind the steps of the polyphonic sequencer.
pub const GRID: Rgb565 = Rgb565::new(2, 6, 3);
