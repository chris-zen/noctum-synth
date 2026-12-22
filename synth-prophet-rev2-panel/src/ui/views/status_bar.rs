//! The bar across the top: what the synth is doing (output levels, the
//! sequencer, the voices) on the left, and the links and the load on the right.
//! The indicators are icons, whose colour is their state.

use embedded_graphics::{
    pixelcolor::Rgb565,
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle, Triangle},
};
use synth_prophet::rev2::master_volume_from_step;
use u8g2_fonts::{
    FontRenderer, fonts,
    types::{FontColor, HorizontalAlignment, VerticalPosition},
};

use crate::ui::{SCREEN_WIDTH, draw::theme::ACCENT, nav::format};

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
/// Where the edited layer's letter goes, clear of the meters; further right
/// after a title that reaches it.
const LAYER_X: i32 = 60;
const LAYER_GAP: i32 = 3;
const METER_X: i32 = 78;
const METER_TOPS: [i32; 2] = [3, 11];
const SEGMENT: Size = Size::new(3, 6);
const SEGMENT_PITCH: i32 = 4;
/// Segments from here up are yellow, and the last one red.
const LOUD_SEGMENT: u8 = 12;
const ICON_TOP: i32 = 4;
const PLAY_X: i32 = 146;
const GRID_X: i32 = 166;
const VOICES_X: i32 = 212;
const MIDI_X: i32 = 232;
const AUDIO_X: i32 = 252;
const LOAD_ICON_X: i32 = 272;
const LOAD_TEXT_X: i32 = 288;
/// Loads from here up are yellow, and from [`LOAD_OVER`] red.
const LOAD_HIGH: u8 = 80;
const LOAD_OVER: u8 = 95;
const GRID_TOP: i32 = 5;
const GRID_COLUMNS: usize = 8;
const GRID_SQUARE: u32 = 4;
const GRID_PITCH: i32 = 5;
/// Squares of the voice grid: two rows of [`GRID_COLUMNS`].
const GRID_SQUARES: usize = 2 * GRID_COLUMNS;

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
    /// The layer being edited, `A` or `B`, on a synth with two.
    pub layer: Option<char>,
    /// Lit segments of the left and right output meters.
    pub levels: [u8; 2],
    /// The share of the audio block's time that rendering takes, in percent.
    pub load: u8,
    /// A program on the computer is recording from the device.
    pub audio: bool,
    pub midi: MidiLink,
    /// The sequencer of the edit layer runs.
    pub playing: bool,
    pub voices: u8,
    /// Which voice slots sound, one bit each: bit `n` is slot `n`.
    pub voice_mask: u32,
    pub voice_capacity: u8,
    /// The Master Volume step, when it is so low that the synth may seem
    /// broken. It takes the place of the meters.
    pub quiet_volume: Option<u8>,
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

        let load_color = match self.load {
            load if load >= LOAD_OVER => OVER,
            load if load >= LOAD_HIGH => ACTIVITY,
            _ => LABEL,
        };
        // The icons are the indicators: their colour is the state.
        chip_icon(target, LOAD_ICON_X, load_color)?;
        let audio = if self.audio { ON } else { OFF };
        speaker_icon(target, AUDIO_X, audio)?;
        let midi = match self.midi {
            MidiLink::Disconnected => OFF,
            MidiLink::Connected => ON,
            MidiLink::Activity => ACTIVITY,
        };
        midi_icon(target, MIDI_X, midi)?;
        play_icon(target, PLAY_X, self.playing)?;
        self.voice_grid(target)?;
        if self.quiet_volume.is_none() {
            for (level, top) in self.levels.into_iter().zip(METER_TOPS) {
                meter(target, level, top)?;
            }
        }

        let large = FontRenderer::new::<fonts::u8g2_font_helvB10_tr>();
        let small = FontRenderer::new::<fonts::u8g2_font_helvB08_tr>();
        // An error leaves the letter at the left, where the title would be.
        let title_width = large
            .get_rendered_dimensions(
                format_args!("{}", self.title),
                Point::zero(),
                VerticalPosition::Center,
            )
            .ok()
            .and_then(|size| size.bounding_box)
            .map_or(0, |area| area.size.width as i32);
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
        use HorizontalAlignment::Left;
        if let Some(step) = self.quiet_volume {
            let mut volume = format::Text::new();
            format::volume(&mut volume, master_volume_from_step(step));
            text(
                &small,
                format_args!("Vol {volume}"),
                METER_X,
                Left,
                ACTIVITY,
            );
        }
        text(&large, format_args!("{}", self.title), TITLE_X, Left, TITLE);
        text(
            &small,
            format_args!("{}%", self.load),
            LOAD_TEXT_X,
            Left,
            load_color,
        );
        if let Some(layer) = self.layer {
            let x = LAYER_X.max(TITLE_X + title_width + LAYER_GAP);
            text(&small, format_args!("{layer}"), x, Left, ACCENT);
        }
        let voices_color = if self.voices > 0 { TITLE } else { LABEL };
        text(
            &large,
            format_args!("{}", self.voices),
            VOICES_X,
            Left,
            voices_color,
        );
        Ok(())
    }

    /// One square for each voice slot there is, lit for the ones that sound.
    fn voice_grid<D>(&self, target: &mut D) -> Result<(), D::Error>
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let squares = usize::from(self.voice_capacity).min(GRID_SQUARES);
        for n in 0..squares {
            let color = if self.voice_mask >> n & 1 != 0 {
                ON
            } else {
                OFF
            };
            let at = Point::new(
                GRID_X + (n % GRID_COLUMNS) as i32 * GRID_PITCH,
                GRID_TOP + (n / GRID_COLUMNS) as i32 * GRID_PITCH,
            );
            Rectangle::new(at, Size::new(GRID_SQUARE, GRID_SQUARE))
                .into_styled(PrimitiveStyle::with_fill(color))
                .draw(target)?;
        }
        Ok(())
    }
}

fn fill<D>(
    target: &mut D,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    color: Rgb565,
) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    Rectangle::new(Point::new(x, y), Size::new(width, height))
        .into_styled(PrimitiveStyle::with_fill(color))
        .draw(target)
}

fn line<D>(target: &mut D, from: (i32, i32), to: (i32, i32), color: Rgb565) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    Line::new(Point::new(from.0, from.1), Point::new(to.0, to.1))
        .into_styled(PrimitiveStyle::with_stroke(color, 1))
        .draw(target)
}

/// A processor: a square with pins on its four sides. 12 by 12.
fn chip_icon<D>(target: &mut D, x: i32, color: Rgb565) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let y = ICON_TOP;
    Rectangle::new(Point::new(x + 2, y + 2), Size::new(8, 8))
        .into_styled(PrimitiveStyle::with_stroke(color, 1))
        .draw(target)?;
    for offset in [4, 7] {
        fill(target, x + offset, y, 1, 2, color)?;
        fill(target, x + offset, y + 10, 1, 2, color)?;
        fill(target, x, y + offset, 2, 1, color)?;
        fill(target, x + 10, y + offset, 2, 1, color)?;
    }
    Ok(())
}

/// A loudspeaker giving off sound. 14 by 12.
fn speaker_icon<D>(target: &mut D, x: i32, color: Rgb565) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let y = ICON_TOP;
    fill(target, x, y + 4, 3, 4, color)?;
    Triangle::new(
        Point::new(x + 3, y + 6),
        Point::new(x + 7, y),
        Point::new(x + 7, y + 11),
    )
    .into_styled(PrimitiveStyle::with_fill(color))
    .draw(target)?;
    line(target, (x + 9, y + 4), (x + 9, y + 7), color)?;
    line(target, (x + 12, y + 2), (x + 12, y + 9), color)
}

/// The round five-pin connector of MIDI cables. 14 by 12.
fn midi_icon<D>(target: &mut D, x: i32, color: Rgb565) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    use embedded_graphics::primitives::Circle;
    let y = ICON_TOP;
    Circle::new(Point::new(x + 1, y), 12)
        .into_styled(PrimitiveStyle::with_stroke(color, 1))
        .draw(target)?;
    let (cx, cy) = (x + 7, y + 6);
    // Five pins on the upper half, and the key below.
    for (dx, dy) in [(-4, 0), (-3, -3), (0, -4), (3, -3), (4, 0)] {
        fill(
            target,
            cx + dx - 1 + i32::from(dx > 0),
            cy + dy,
            1,
            1,
            color,
        )?;
    }
    fill(target, cx, cy + 3, 1, 2, color)
}

/// Running: a triangle pointing the way, lit. Stopped: a square, dim. 10 by 10.
fn play_icon<D>(target: &mut D, x: i32, playing: bool) -> Result<(), D::Error>
where
    D: DrawTarget<Color = Rgb565>,
{
    let y = ICON_TOP + 1;
    if playing {
        Triangle::new(
            Point::new(x, y),
            Point::new(x, y + 9),
            Point::new(x + 9, y + 4),
        )
        .into_styled(PrimitiveStyle::with_fill(ON))
        .draw(target)
    } else {
        fill(target, x + 1, y + 1, 8, 8, OFF)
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
            ACTIVITY, AUDIO_X, GRID_COLUMNS, GRID_PITCH, GRID_TOP, GRID_X, ICON_TOP,
            METER_SEGMENTS, METER_TOPS, METER_X, MIDI_X, MidiLink, OFF, ON, OVER, PLAY_X,
            SEGMENT_PITCH, STATUS_BAR_HEIGHT, StatusBar, meter_segments,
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
    fn icons_follow_audio_and_midi() {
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
            assert_eq!(icon_color(&bar, AUDIO_X, 14), audio_color);
            assert_eq!(icon_color(&bar, MIDI_X, 14), midi_color);
        }
    }

    #[test]
    fn the_sequencer_shows_a_triangle_running_and_a_dim_square_stopped() {
        let stopped = draw(StatusBar::default());
        let running = draw(StatusBar {
            playing: true,
            ..StatusBar::default()
        });
        assert_eq!(icon_color(&stopped, PLAY_X, 10), OFF);
        assert_eq!(icon_color(&running, PLAY_X, 10), ON);
        // The triangle is not the square: its far corner is empty.
        let corner = |bar: &Bar| bar.pixels[ICON_TOP as usize + 2][PLAY_X as usize + 8];
        assert_eq!(corner(&stopped), OFF);
        assert_ne!(corner(&running), ON);
    }

    #[test]
    fn the_voice_grid_lights_the_slots_that_sound() {
        // Slots 0, 2 and 9 sound: not the first three.
        let bar = draw(StatusBar {
            voices: 3,
            voice_mask: 0b10_0000_0101,
            voice_capacity: 16,
            ..StatusBar::default()
        });
        let square = |n: usize| {
            bar.pixels[GRID_TOP as usize + (n / GRID_COLUMNS) * GRID_PITCH as usize]
                [GRID_X as usize + (n % GRID_COLUMNS) * GRID_PITCH as usize]
        };
        let lit = |n: usize| square(n) == ON;
        assert_eq!(core::array::from_fn(lit), {
            let mut expected = [false; 16];
            for n in [0, 2, 9] {
                expected[n] = true;
            }
            expected
        });

        // A synth of 4 voices has 4 squares.
        let small = draw(StatusBar {
            voice_mask: 0b10,
            voice_capacity: 4,
            ..StatusBar::default()
        });
        let at =
            |n: usize| small.pixels[GRID_TOP as usize][GRID_X as usize + n * GRID_PITCH as usize];
        assert_eq!((at(0), at(1), at(3)), (OFF, ON, OFF));
        assert_eq!(at(4), small.pixels[0][0]);
    }

    #[test]
    fn title_stops_before_the_indicators() {
        let title_only = |title| {
            draw(StatusBar {
                title,
                // The layer's letter follows the title, where there is one.
                layer: (!title.is_empty()).then_some('B'),
                ..StatusBar::default()
            })
        };
        let (blank, titled) = (title_only(""), title_only("Micro 16"));
        let title_end = (0..WIDTH)
            .rev()
            .find(|&x| (0..HEIGHT).any(|y| blank.pixels[y][x] != titled.pixels[y][x]));
        assert!(title_end.unwrap() + 1 < METER_X as usize);
    }

    #[test]
    fn widest_content_stays_inside_the_bar() {
        let bar = draw(StatusBar {
            title: "Micro 16",
            layer: Some('B'),
            levels: [METER_SEGMENTS; 2],
            load: u8::MAX,
            audio: true,
            midi: MidiLink::Activity,
            playing: true,
            voices: 16,
            voice_mask: u32::MAX,
            voice_capacity: 16,
            quiet_volume: None,
        });
        assert_eq!(bar.outside, 0);
    }

    #[test]
    fn a_quiet_volume_takes_the_place_of_the_meters() {
        let full = draw(StatusBar::default());
        // Silence and the longest number, both clear of the play icon.
        for step in [0, 1] {
            let quiet = draw(StatusBar {
                quiet_volume: Some(step),
                ..StatusBar::default()
            });
            let changed = |x: usize| (0..HEIGHT).any(|y| full.pixels[y][x] != quiet.pixels[y][x]);
            let columns = (0..WIDTH).filter(|&x| changed(x));
            assert!(columns.clone().next().is_some());
            assert!(columns.max().unwrap() < PLAY_X as usize);
            assert!(
                quiet
                    .pixels
                    .iter()
                    .flatten()
                    .any(|&pixel| pixel == ACTIVITY)
            );
        }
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

    /// The colour of the icon that starts at `x` and is `width` wide.
    fn icon_color(bar: &Bar, x: i32, width: usize) -> Rgb565 {
        let background = bar.pixels[0][0];
        (x as usize..x as usize + width)
            .flat_map(|x| (0..HEIGHT).map(move |y| (x, y)))
            .map(|(x, y)| bar.pixels[y][x])
            .find(|&color| color != background)
            .unwrap_or(background)
    }
}
