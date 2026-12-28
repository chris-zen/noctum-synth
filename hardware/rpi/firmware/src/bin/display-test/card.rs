//! A picture in memory, and the pictures the test draws on it.

use embedded_graphics::{
    mono_font::{
        MonoTextStyle,
        ascii::{FONT_6X10, FONT_10X20},
    },
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};

use noctum::screen::canvas::Canvas;

const BARS: [Rgb565; 8] = [
    Rgb565::WHITE,
    Rgb565::new(31, 63, 0),
    Rgb565::new(0, 63, 31),
    Rgb565::GREEN,
    Rgb565::new(31, 0, 31),
    Rgb565::RED,
    Rgb565::BLUE,
    Rgb565::BLACK,
];
const RAMP_STEPS: u32 = 32;
const CORNER: u32 = 16;
const SWEEP_BAR_WIDTH: u32 = 8;
const BAR_HEIGHT_PERCENT: u32 = 40;
const RAMP_HEIGHT_PERCENT: u32 = 10;

/// Colour bars, grey ramp, corner squares (red top left, green top right,
/// blue bottom left, white bottom right), a border and text that shows
/// mirroring.
pub fn test_card(frame: &mut Canvas) {
    let (width, height) = (frame.width(), frame.height());
    let bar_width = width / BARS.len() as u32;
    let bar_height = height * BAR_HEIGHT_PERCENT / 100;
    let ramp_top = bar_height;
    let ramp_height = height * RAMP_HEIGHT_PERCENT / 100;

    let _ = frame.clear(Rgb565::BLACK);
    for (index, color) in BARS.iter().enumerate() {
        fill(
            frame,
            index as u32 * bar_width,
            0,
            bar_width,
            bar_height,
            *color,
        );
    }
    let step_width = width / RAMP_STEPS;
    for step in 0..RAMP_STEPS {
        let level = (step * 31 / (RAMP_STEPS - 1)) as u8;
        let grey = Rgb565::new(level, level * 2 + level / 16, level);
        fill(
            frame,
            step * step_width,
            ramp_top,
            step_width,
            ramp_height,
            grey,
        );
    }

    let _ = Rectangle::new(Point::zero(), Size::new(width, height))
        .into_styled(PrimitiveStyle::with_stroke(Rgb565::WHITE, 1))
        .draw(frame);
    fill(frame, 0, 0, CORNER, CORNER, Rgb565::RED);
    fill(frame, width - CORNER, 0, CORNER, CORNER, Rgb565::GREEN);
    fill(frame, 0, height - CORNER, CORNER, CORNER, Rgb565::BLUE);
    fill(
        frame,
        width - CORNER,
        height - CORNER,
        CORNER,
        CORNER,
        Rgb565::WHITE,
    );

    let centre = Point::new(width as i32 / 2, (ramp_top + ramp_height) as i32 + 30);
    let centred = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Middle)
        .build();
    let _ = Text::with_text_style(
        "NOCTUM MINI",
        centre,
        MonoTextStyle::new(&FONT_10X20, Rgb565::WHITE),
        centred,
    )
    .draw(frame);
    let _ = Text::with_text_style(
        &format!("{width}x{height}  F = not mirrored"),
        centre + Point::new(0, 28),
        MonoTextStyle::new(&FONT_6X10, Rgb565::new(31, 63, 0)),
        centred,
    )
    .draw(frame);
}

/// A bar at `x`, on a dark blue field.
pub fn sweep(frame: &mut Canvas, x: u32) {
    let (width, height) = (frame.width(), frame.height());
    let _ = frame.clear(Rgb565::new(0, 0, 8));
    let x = x.min(width - 1);
    fill(
        frame,
        x,
        0,
        SWEEP_BAR_WIDTH.min(width - x),
        height,
        Rgb565::WHITE,
    );
}

pub fn solid(frame: &mut Canvas, color: Rgb565) {
    let _ = frame.clear(color);
}

fn fill(frame: &mut Canvas, x: u32, y: u32, width: u32, height: u32, color: Rgb565) {
    let _ = Rectangle::new(Point::new(x as i32, y as i32), Size::new(width, height))
        .into_styled(PrimitiveStyle::with_fill(color))
        .draw(frame);
}

#[cfg(test)]
mod tests {
    use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

    use noctum::screen::canvas::Canvas;

    use crate::card::{solid, sweep, test_card};

    #[test]
    fn frame_stores_pixels_high_byte_first() {
        let mut frame = Canvas::new(4, 2);
        solid(&mut frame, Rgb565::RED);

        assert_eq!(&frame.bytes()[..2], &[0xF8, 0x00]);
        assert_eq!(frame.bytes().len(), 4 * 2 * 2);
    }

    #[test]
    fn test_card_has_the_corner_squares_in_their_places() {
        let mut frame = Canvas::new(320, 240);
        test_card(&mut frame);

        assert_eq!(frame.pixel(4, 4), Rgb565::RED);
        assert_eq!(frame.pixel(315, 4), Rgb565::GREEN);
        assert_eq!(frame.pixel(4, 235), Rgb565::BLUE);
        assert_eq!(frame.pixel(315, 235), Rgb565::WHITE);
    }

    #[test]
    fn test_card_bars_run_white_to_black() {
        let mut frame = Canvas::new(320, 240);
        test_card(&mut frame);

        assert_eq!(frame.pixel(20, 40), Rgb565::WHITE);
        assert_eq!(frame.pixel(5 * 40 + 20, 40), Rgb565::RED);
        assert_eq!(frame.pixel(7 * 40 + 20, 40), Rgb565::BLACK);
    }

    #[test]
    fn test_card_ramp_gets_brighter_to_the_right() {
        let mut frame = Canvas::new(320, 240);
        test_card(&mut frame);
        let y = 240 * 40 / 100 + 4;

        assert!(frame.pixel(15, y).g() < frame.pixel(300, y).g());
    }

    #[test]
    fn sweep_draws_one_bar_and_survives_the_right_edge() {
        let mut frame = Canvas::new(320, 240);
        sweep(&mut frame, 100);
        assert_eq!(frame.pixel(103, 120), Rgb565::WHITE);
        assert_ne!(frame.pixel(120, 120), Rgb565::WHITE);

        sweep(&mut frame, 319);
        assert_eq!(frame.pixel(319, 120), Rgb565::WHITE);
    }
}
