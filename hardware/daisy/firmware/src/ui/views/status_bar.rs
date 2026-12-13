//! The bar across the top: output levels, audio load, USB audio, USB MIDI and
//! running voices.

use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{PrimitiveStyle, Rectangle},
};
use u8g2_fonts::{
    FontRenderer, fonts,
    types::{FontColor, HorizontalAlignment, VerticalPosition},
};

use crate::ui::SCREEN_WIDTH;

pub const STATUS_BAR_HEIGHT: u32 = 20;
/// Segments of each level meter, 3 dB apiece up to full scale.
pub const METER_SEGMENTS: u8 = 16;

const BACKGROUND: Rgb565 = Rgb565::new(4, 8, 4);
const TITLE: Rgb565 = Rgb565::WHITE;
const LABEL: Rgb565 = Rgb565::new(21, 42, 21);
const OFF: Rgb565 = Rgb565::new(8, 16, 8);
const ON: Rgb565 = Rgb565::new(0, 56, 8);
const ACTIVITY: Rgb565 = Rgb565::new(31, 52, 0);
const OVER: Rgb565 = Rgb565::new(31, 12, 4);

const TEXT_CENTER_Y: i32 = STATUS_BAR_HEIGHT as i32 / 2;
const TITLE_X: i32 = 6;
const METER_X: i32 = 72;
const METER_TOPS: [i32; 2] = [3, 11];
const SEGMENT: Size = Size::new(3, 6);
const SEGMENT_PITCH: i32 = 4;
/// Segments from here up are yellow, and the last one red.
const LOUD_SEGMENT: u8 = 12;
const LOAD_RIGHT: i32 = 200;
/// Loads from here up are yellow, and from [`LOAD_OVER`] red.
const LOAD_HIGH: u8 = 80;
const LOAD_OVER: u8 = 95;
const AUDIO_RIGHT: i32 = 250;
const MIDI_RIGHT: i32 = 283;
const VOICES_RIGHT: i32 = SCREEN_WIDTH as i32 - 6;

/// The smallest peak that lights each segment: -45 dBFS to 0 dBFS.
const SEGMENT_PEAKS: [f32; METER_SEGMENTS as usize] = [
    0.0056, 0.0079, 0.0112, 0.0158, 0.0224, 0.0316, 0.0447, 0.0631, 0.0891, 0.1259, 0.1778, 0.2512,
    0.3548, 0.5012, 0.7079, 1.0,
];

/// How many meter segments a linear peak amplitude lights.
pub fn meter_segments(peak: f32) -> u8 {
    SEGMENT_PEAKS
        .iter()
        .take_while(|&&threshold| peak >= threshold)
        .count() as u8
}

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
    /// Lit segments of the left and right output meters.
    pub levels: [u8; 2],
    /// The share of the audio block's time that rendering takes, in percent.
    pub load: u8,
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

        let large = FontRenderer::new::<fonts::u8g2_font_helvB10_tr>();
        let small = FontRenderer::new::<fonts::u8g2_font_helvB08_tr>();
        let mut text = |font: &FontRenderer, content: core::fmt::Arguments, x, align, color| {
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
        text(&large, format_args!("{}", self.title), TITLE_X, Left, TITLE);
        let load_color = match self.load {
            load if load >= LOAD_OVER => OVER,
            load if load >= LOAD_HIGH => ACTIVITY,
            _ => LABEL,
        };
        text(
            &small,
            format_args!("CPU {}%", self.load),
            LOAD_RIGHT,
            Right,
            load_color,
        );
        // The words are the indicators: their colour is the state.
        let audio = if self.audio { ON } else { OFF };
        text(&small, format_args!("AUDIO"), AUDIO_RIGHT, Right, audio);
        let midi = match self.midi {
            MidiLink::Disconnected => OFF,
            MidiLink::Connected => ON,
            MidiLink::Activity => ACTIVITY,
        };
        text(&small, format_args!("MIDI"), MIDI_RIGHT, Right, midi);
        let voices_color = if self.voices > 0 { TITLE } else { LABEL };
        text(
            &large,
            format_args!("{}/{}", self.voices, self.voice_capacity),
            VOICES_RIGHT,
            Right,
            voices_color,
        );

        for (level, top) in self.levels.into_iter().zip(METER_TOPS) {
            meter(target, level, top)?;
        }
        Ok(())
    }
}

fn meter<D>(target: &mut D, level: u8, top: i32) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    for segment in 0..METER_SEGMENTS {
        let color = match segment {
            _ if segment >= level => OFF,
            _ if segment == METER_SEGMENTS - 1 => OVER,
            _ if segment >= LOUD_SEGMENT => ACTIVITY,
            _ => ON,
        };
        let top_left = Point::new(METER_X + i32::from(segment) * SEGMENT_PITCH, top);
        Rectangle::new(top_left, SEGMENT)
            .into_styled(PrimitiveStyle::with_fill(color))
            .draw(target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;

    use embedded_graphics::{Pixel, pixelcolor::Rgb565, prelude::*};

    use crate::ui::{
        SCREEN_WIDTH,
        views::status_bar::{
            ACTIVITY, AUDIO_RIGHT, METER_SEGMENTS, METER_TOPS, METER_X, MIDI_RIGHT, MidiLink, OFF,
            ON, OVER, SEGMENT_PITCH, STATUS_BAR_HEIGHT, StatusBar, meter_segments,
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
    fn words_follow_audio_and_midi() {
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
            assert_eq!(word_color(&bar, AUDIO_RIGHT), audio_color);
            assert_eq!(word_color(&bar, MIDI_RIGHT), midi_color);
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
        let (blank, titled) = (title_only(""), title_only("Micro 16"));
        let title_end = (0..WIDTH)
            .rev()
            .find(|&x| (0..HEIGHT).any(|y| blank.pixels[y][x] != titled.pixels[y][x]));
        assert!(title_end.unwrap() < METER_X as usize);
    }

    #[test]
    fn widest_content_stays_inside_the_bar() {
        let bar = draw(StatusBar {
            title: "Micro 16",
            levels: [METER_SEGMENTS; 2],
            load: u8::MAX,
            audio: true,
            midi: MidiLink::Activity,
            voices: 16,
            voice_capacity: 16,
        });
        assert_eq!(bar.outside, 0);
    }

    #[test]
    fn meters_light_up_to_their_level() {
        let bar = draw(StatusBar {
            levels: [METER_SEGMENTS, 1],
            ..StatusBar::default()
        });
        let segment = |channel: usize, segment: u8| {
            let x = METER_X + i32::from(segment) * SEGMENT_PITCH;
            bar.pixels[METER_TOPS[channel] as usize][x as usize]
        };
        assert_eq!(segment(0, METER_SEGMENTS - 1), OVER);
        assert_eq!(segment(1, 0), ON);
        assert_eq!(segment(1, 1), OFF);
    }

    #[test]
    fn peaks_map_to_segments() {
        assert_eq!(meter_segments(0.0), 0);
        assert_eq!(meter_segments(0.5012), 14);
        assert_eq!(meter_segments(2.0), METER_SEGMENTS);
    }

    fn draw(status: StatusBar) -> Bar {
        let mut bar = Bar {
            pixels: [[Rgb565::BLACK; WIDTH]; HEIGHT],
            outside: 0,
        };
        status.draw(&mut bar).unwrap();
        bar
    }

    /// The colour of the text that ends at `right`.
    fn word_color(bar: &Bar, right: i32) -> Rgb565 {
        let background = bar.pixels[0][0];
        (right as usize - 16..right as usize)
            .flat_map(|x| (0..HEIGHT).map(move |y| (x, y)))
            .map(|(x, y)| bar.pixels[y][x])
            .find(|&color| color != background)
            .unwrap_or(background)
    }
}
