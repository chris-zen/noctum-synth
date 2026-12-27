//! A screen in memory, for tests on the computer.

extern crate std;

use core::convert::Infallible;
use std::{vec, vec::Vec};

use embedded_graphics::{Pixel, pixelcolor::Rgb565, prelude::*, primitives::Rectangle};

use crate::{SCREEN_HEIGHT, SCREEN_WIDTH};

pub const WIDTH: usize = SCREEN_WIDTH as usize;
/// A colour no view uses.
pub const UNTOUCHED: Rgb565 = Rgb565::new(1, 0, 1);

/// Some rows of the screen.
pub struct Band {
    top: i32,
    height: u32,
    pub pixels: Vec<Rgb565>,
}

impl Band {
    pub fn new(top: i32, height: u32) -> Self {
        Self {
            top,
            height,
            pixels: vec![UNTOUCHED; WIDTH * height as usize],
        }
    }
}

impl Dimensions for Band {
    fn bounding_box(&self) -> Rectangle {
        Rectangle::new(
            Point::new(0, self.top),
            Size::new(SCREEN_WIDTH, self.height),
        )
    }
}

impl DrawTarget for Band {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Rgb565>>,
    {
        let area = self.bounding_box();
        for Pixel(point, color) in pixels {
            if area.contains(point) {
                let row = (point.y - self.top) as usize;
                self.pixels[row * WIDTH + point.x as usize] = color;
            }
        }
        Ok(())
    }
}

/// The whole screen with what `draw` puts on it.
pub fn pixels(draw: impl FnOnce(&mut Band) -> Result<(), Infallible>) -> Vec<Rgb565> {
    let mut screen = Band::new(0, SCREEN_HEIGHT);
    let Ok(()) = draw(&mut screen);
    screen.pixels
}
