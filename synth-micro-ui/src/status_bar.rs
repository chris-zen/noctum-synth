//! The bar across the top: USB audio, USB MIDI and running voices.

use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Circle, PrimitiveStyle, Rectangle},
};
use u8g2_fonts::{
    FontRenderer, fonts,
    types::{FontColor, HorizontalAlignment, VerticalPosition},
};

use crate::SCREEN_WIDTH;

pub const STATUS_BAR_HEIGHT: u32 = 20;

const BACKGROUND: Rgb565 = Rgb565::new(4, 8, 4);
const TITLE: Rgb565 = Rgb565::WHITE;
const LABEL: Rgb565 = Rgb565::new(21, 42, 21);
const OFF: Rgb565 = Rgb565::new(8, 16, 8);
const ON: Rgb565 = Rgb565::new(0, 56, 8);
const ACTIVITY: Rgb565 = Rgb565::new(31, 52, 0);

const TEXT_CENTER_Y: i32 = STATUS_BAR_HEIGHT as i32 / 2;
const DOT_DIAMETER: u32 = 8;
const TITLE_X: i32 = 6;
const AUDIO_LABEL_RIGHT: i32 = 214;
const MIDI_LABEL_RIGHT: i32 = 265;
const LABEL_TO_DOT: i32 = 5;
const VOICES_RIGHT: i32 = SCREEN_WIDTH as i32 - 6;

/// What the computer is doing with the MIDI port.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MidiLink {
    /// No computer has set up the device.
    #[default]
    Disconnected,
    Connected,
    /// Connected, and messages arrived just now.
    Activity,
}

/// Everything the status bar shows. Redraw it when this changes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StatusBar {
    /// The instrument's name, on the left.
    pub title: &'static str,
    /// A program on the computer is recording from the device.
    pub audio: bool,
    pub midi: MidiLink,
    pub voices: u8,
    pub voice_capacity: u8,
}

impl StatusBar {
    /// Draws the whole bar, [`STATUS_BAR_HEIGHT`] pixels high, at the top.
    pub fn draw<D>(&self, target: &mut D) -> Result<(), D::Error>
    where
        D: DrawTarget<Color = Rgb565>,
    {
        Rectangle::new(Point::zero(), Size::new(SCREEN_WIDTH, STATUS_BAR_HEIGHT))
            .into_styled(PrimitiveStyle::with_fill(BACKGROUND))
            .draw(target)?;

        let font = FontRenderer::new::<fonts::u8g2_font_helvB10_tr>();
        let mut text = |content: core::fmt::Arguments, x, align, color| {
            // The fonts hold every character written here, so the only error
            // is the target's own, which the next shape reports.
            let _ = font.render_aligned(
                content,
                Point::new(x, TEXT_CENTER_Y),
                VerticalPosition::Center,
                align,
                FontColor::Transparent(color),
                target,
            );
        };
        use HorizontalAlignment::{Left, Right};
        text(format_args!("{}", self.title), TITLE_X, Left, TITLE);
        text(format_args!("AUDIO"), AUDIO_LABEL_RIGHT, Right, LABEL);
        text(format_args!("MIDI"), MIDI_LABEL_RIGHT, Right, LABEL);
        let voices_color = if self.voices > 0 { TITLE } else { LABEL };
        text(
            format_args!("{}/{}", self.voices, self.voice_capacity),
            VOICES_RIGHT,
            Right,
            voices_color,
        );

        dot(target, AUDIO_LABEL_RIGHT, if self.audio { ON } else { OFF })?;
        let midi = match self.midi {
            MidiLink::Disconnected => OFF,
            MidiLink::Connected => ON,
            MidiLink::Activity => ACTIVITY,
        };
        dot(target, MIDI_LABEL_RIGHT, midi)
    }
}

fn dot<D>(target: &mut D, label_right: i32, color: Rgb565) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let top_left = Point::new(
        label_right + LABEL_TO_DOT,
        TEXT_CENTER_Y - DOT_DIAMETER as i32 / 2,
    );
    Circle::new(top_left, DOT_DIAMETER)
        .into_styled(PrimitiveStyle::with_fill(color))
        .draw(target)
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;

    use embedded_graphics::{Pixel, pixelcolor::Rgb565, prelude::*};

    use crate::{
        SCREEN_WIDTH,
        status_bar::{
            ACTIVITY, AUDIO_LABEL_RIGHT, LABEL_TO_DOT, MIDI_LABEL_RIGHT, MidiLink, OFF, ON,
            STATUS_BAR_HEIGHT, StatusBar, TEXT_CENTER_Y,
        },
    };

    const WIDTH: usize = SCREEN_WIDTH as usize;
    const HEIGHT: usize = STATUS_BAR_HEIGHT as usize;

    struct Bar {
        pixels: [[Rgb565; WIDTH]; HEIGHT],
        outside: usize,
    }

    impl OriginDimensions for Bar {
        fn size(&self) -> Size {
            Size::new(SCREEN_WIDTH, STATUS_BAR_HEIGHT)
        }
    }

    impl DrawTarget for Bar {
        type Color = Rgb565;
        type Error = Infallible;

        fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
        where
            I: IntoIterator<Item = Pixel<Rgb565>>,
        {
            for Pixel(point, color) in pixels {
                if self.bounding_box().contains(point) {
                    self.pixels[point.y as usize][point.x as usize] = color;
                } else {
                    self.outside += 1;
                }
            }
            Ok(())
        }
    }

    #[test]
    fn dots_follow_audio_and_midi() {
        for (audio, midi, audio_color, midi_color) in [
            (false, MidiLink::Disconnected, OFF, OFF),
            (true, MidiLink::Connected, ON, ON),
            (false, MidiLink::Activity, OFF, ACTIVITY),
        ] {
            let bar = draw(StatusBar {
                audio,
                midi,
                ..StatusBar::default()
            });
            assert_eq!(dot_color(&bar, AUDIO_LABEL_RIGHT), audio_color);
            assert_eq!(dot_color(&bar, MIDI_LABEL_RIGHT), midi_color);
        }
    }

    #[test]
    fn title_stops_before_the_indicators() {
        let title_only = |title| {
            draw(StatusBar {
                title,
                ..StatusBar::default()
            })
        };
        let (blank, titled) = (title_only(""), title_only("Noctum Micro 16"));
        let title_end = (0..WIDTH)
            .rev()
            .find(|&x| (0..HEIGHT).any(|y| blank.pixels[y][x] != titled.pixels[y][x]));
        // "AUDIO" is under 60 pixels wide.
        assert!(title_end.unwrap() < AUDIO_LABEL_RIGHT as usize - 60);
    }

    #[test]
    fn widest_content_stays_inside_the_bar() {
        let bar = draw(StatusBar {
            title: "Noctum Micro 16",
            audio: true,
            midi: MidiLink::Activity,
            voices: 16,
            voice_capacity: 16,
        });
        assert_eq!(bar.outside, 0);
    }

    fn draw(status: StatusBar) -> Bar {
        let mut bar = Bar {
            pixels: [[Rgb565::BLACK; WIDTH]; HEIGHT],
            outside: 0,
        };
        status.draw(&mut bar).unwrap();
        bar
    }

    fn dot_color(bar: &Bar, label_right: i32) -> Rgb565 {
        bar.pixels[TEXT_CENTER_Y as usize][(label_right + LABEL_TO_DOT + 4) as usize]
    }
}
