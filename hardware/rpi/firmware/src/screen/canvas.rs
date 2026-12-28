//! A picture in memory that `embedded-graphics` draws on, in the bytes the
//! screen is sent.

use std::convert::Infallible;

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

/// 16 bits per pixel, high byte first: what the panel is sent.
pub struct Canvas {
    width: u32,
    height: u32,
    bytes: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width: u32::from(width),
            height: u32::from(height),
            bytes: vec![0; usize::from(width) * usize::from(height) * 2],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.bytes
    }

    pub fn pixel(&self, x: u32, y: u32) -> Rgb565 {
        let index = ((y * self.width + x) * 2) as usize;
        let raw = u16::from_be_bytes([self.bytes[index], self.bytes[index + 1]]);
        Rgb565::new(
            (raw >> 11) as u8,
            ((raw >> 5) & 0x3F) as u8,
            (raw & 0x1F) as u8,
        )
    }
}

impl OriginDimensions for Canvas {
    fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }
}

impl DrawTarget for Canvas {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Infallible>
    where
        I: IntoIterator<Item = Pixel<Rgb565>>,
    {
        for Pixel(point, color) in pixels {
            if point.x < 0 || point.y < 0 {
                continue;
            }
            let (x, y) = (point.x as u32, point.y as u32);
            if x >= self.width || y >= self.height {
                continue;
            }
            let index = ((y * self.width + x) * 2) as usize;
            let raw: u16 = color.into_storage();
            self.bytes[index..index + 2].copy_from_slice(&raw.to_be_bytes());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use embedded_graphics::{
        pixelcolor::Rgb565,
        prelude::*,
        primitives::{PrimitiveStyle, Rectangle},
    };

    use crate::screen::canvas::Canvas;

    #[test]
    fn pixels_are_stored_high_byte_first() {
        let mut canvas = Canvas::new(4, 2);
        Pixel(Point::new(1, 1), Rgb565::new(31, 0, 0))
            .draw(&mut canvas)
            .unwrap();
        assert_eq!(&canvas.bytes()[(4 + 1) * 2..(4 + 1) * 2 + 2], &[0xF8, 0x00]);
        assert_eq!(canvas.pixel(1, 1), Rgb565::new(31, 0, 0));
    }

    #[test]
    fn drawing_outside_is_clipped() {
        let mut canvas = Canvas::new(4, 2);
        Rectangle::new(Point::new(-3, -3), Size::new(20, 20))
            .into_styled(PrimitiveStyle::with_fill(Rgb565::WHITE))
            .draw(&mut canvas)
            .unwrap();
        assert!(canvas.bytes().iter().all(|&byte| byte == 0xFF));
        assert_eq!(canvas.bytes().len(), 16);
    }
}
