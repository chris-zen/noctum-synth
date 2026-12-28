//! Whole-pixel drawing in screen coordinates: rectangles, lines, arcs and text.
//!
//! The firmware draws the screen a band of rows at a time, so every primitive
//! first asks whether its rows are on the target at all.

use core::fmt::Arguments;

use embedded_graphics::{Pixel, pixelcolor::Rgb565, prelude::*, primitives::Rectangle};
use u8g2_fonts::{
    FontRenderer, fonts,
    types::{FontColor, VerticalPosition},
};

use crate::draw::math::{angle, round, sin_cos};

/// Slack for a pixel that lies exactly on the end of an arc.
const ARC_SLACK_DEGREES: f32 = 0.002;

/// The screen's four fonts.
#[derive(Clone, Copy)]
pub enum Font {
    /// helvR08: labels and list entries.
    Small,
    /// helvB08: tabs, switches and selected entries.
    Bold,
    /// helvB10: values.
    Medium,
    /// helvR18: a value alone in its column.
    Large,
}

impl Font {
    fn renderer(self) -> FontRenderer {
        match self {
            Self::Small => FontRenderer::new::<fonts::u8g2_font_helvR08_tr>(),
            Self::Bold => FontRenderer::new::<fonts::u8g2_font_helvB08_tr>(),
            Self::Medium => FontRenderer::new::<fonts::u8g2_font_helvB10_tr>(),
            Self::Large => FontRenderer::new::<fonts::u8g2_font_helvR18_tr>(),
        }
    }

    /// From the middle of a capital letter down to the baseline.
    fn baseline_offset(self) -> i32 {
        match self {
            Self::Small | Self::Bold => 4,
            Self::Medium => 6,
            Self::Large => 10,
        }
    }

    /// The pixels `content` advances the pen by.
    pub fn width(self, content: Arguments) -> i32 {
        self.renderer()
            .get_rendered_dimensions(content, Point::zero(), VerticalPosition::Baseline)
            .map_or(0, |dimensions| dimensions.advance.x)
    }
}

/// Where the x coordinate of a text sits.
#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Something an instrument's panel draws itself.
pub trait Paint {
    fn paint<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>;
}

/// A target and the first error it reported. Drawing stops after one.
pub struct Canvas<'t, D: DrawTarget<Color = Rgb565>> {
    target: &'t mut D,
    result: Result<(), D::Error>,
}

impl<'t, D: DrawTarget<Color = Rgb565>> Canvas<'t, D> {
    pub fn new(target: &'t mut D) -> Self {
        Self {
            target,
            result: Ok(()),
        }
    }

    pub fn finish(self) -> Result<(), D::Error> {
        self.result
    }

    /// Whether any row from `top` to just above `bottom` is on the target.
    pub fn shows(&self, top: i32, bottom: i32) -> bool {
        let area = self.target.bounding_box();
        let first = area.top_left.y;
        top < first + area.size.height as i32 && bottom > first
    }

    pub fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgb565) {
        if width <= 0 || height <= 0 || !self.shows(y, y + height) || self.result.is_err() {
            return;
        }
        let area = Rectangle::new(Point::new(x, y), Size::new(width as u32, height as u32));
        self.result = self.target.fill_solid(&area, color);
    }

    /// The 1-pixel border of a rectangle.
    pub fn outline(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgb565) {
        self.fill(x, y, width, 1, color);
        self.fill(x, y + height - 1, width, 1, color);
        self.fill(x, y, 1, height, color);
        self.fill(x + width - 1, y, 1, height, color);
    }

    pub fn line(&mut self, from: Point, to: Point, color: Rgb565) {
        let (top, bottom) = (from.y.min(to.y), from.y.max(to.y) + 1);
        if !self.shows(top, bottom) || self.result.is_err() {
            return;
        }
        let pixels = Bresenham::new(from, to).map(|point| Pixel(point, color));
        self.result = self.target.draw_iter(pixels);
    }

    /// Joins the points with straight lines.
    pub fn polyline(&mut self, points: impl IntoIterator<Item = (f32, f32)>, color: Rgb565) {
        let mut points = points
            .into_iter()
            .map(|(x, y)| Point::new(round(x), round(y)));
        let Some(mut from) = points.next() else {
            return;
        };
        for to in points {
            self.line(from, to, color);
            from = to;
        }
    }

    /// Part of a ring, between two angles in degrees clockwise from 3 o'clock.
    /// `start` is at least 0 and `end` at most `start` + 360.
    pub fn arc(
        &mut self,
        center: Point,
        radius: i32,
        thickness: i32,
        start: f32,
        end: f32,
        color: Rgb565,
    ) {
        let bottom = center.y + radius + 1;
        if !self.shows(center.y - radius, bottom) || self.result.is_err() {
            return;
        }
        // Distances from radius - thickness + ½ to radius + ½, squared and
        // times four to stay in integers.
        let outer = (2 * radius + 1).pow(2);
        let inner = (2 * (radius - thickness) + 1).pow(2);
        let pixels = (-radius..=radius).flat_map(|y| {
            (-radius..=radius).filter_map(move |x| {
                let distance = 4 * (x * x + y * y);
                if distance > outer || distance < inner {
                    return None;
                }
                let mut at = angle(y, x);
                if at < start - ARC_SLACK_DEGREES {
                    at += 360.0;
                }
                (at <= end + ARC_SLACK_DEGREES).then(|| Pixel(center + Point::new(x, y), color))
            })
        });
        self.result = self.target.draw_iter(pixels);
    }

    /// A line from `inner` to `outer` pixels away from `center`.
    pub fn pointer(&mut self, center: Point, inner: i32, outer: i32, degrees: f32, color: Rgb565) {
        let (sin, cos) = sin_cos(degrees);
        let at = |radius: i32| {
            Point::new(
                round(center.x as f32 + cos * radius as f32),
                round(center.y as f32 + sin * radius as f32),
            )
        };
        self.line(at(inner), at(outer), color);
    }

    /// Writes `content` with the middle of its capitals on row `y`.
    pub fn text(
        &mut self,
        font: Font,
        content: Arguments,
        x: i32,
        y: i32,
        align: Align,
        color: Rgb565,
    ) {
        let baseline = y + font.baseline_offset();
        // No glyph reaches further than this from the baseline.
        if !self.shows(baseline - 24, baseline + 8) || self.result.is_err() {
            return;
        }
        let left = match align {
            Align::Left => x,
            Align::Center => x - font.width(content) / 2,
            Align::Right => x - font.width(content),
        };
        let drawn = font.renderer().render(
            content,
            Point::new(left, baseline),
            VerticalPosition::Baseline,
            FontColor::Transparent(color),
            self.target,
        );
        // A character the font lacks is left out; only the target can fail.
        if let Err(u8g2_fonts::Error::DisplayError(error)) = drawn {
            self.result = Err(error);
        }
    }
}

/// The pixels of a straight line, both ends included.
struct Bresenham {
    at: Point,
    to: Point,
    step: Point,
    delta: Point,
    error: i32,
    done: bool,
}

impl Bresenham {
    fn new(from: Point, to: Point) -> Self {
        let delta = Point::new((to.x - from.x).abs(), -(to.y - from.y).abs());
        Self {
            at: from,
            to,
            step: Point::new(
                if from.x < to.x { 1 } else { -1 },
                if from.y < to.y { 1 } else { -1 },
            ),
            delta,
            error: delta.x + delta.y,
            done: false,
        }
    }
}

impl Iterator for Bresenham {
    type Item = Point;

    fn next(&mut self) -> Option<Point> {
        if self.done {
            return None;
        }
        let point = self.at;
        self.done = point == self.to;
        let doubled = 2 * self.error;
        if doubled >= self.delta.y {
            self.error += self.delta.y;
            self.at.x += self.step.x;
        }
        if doubled <= self.delta.x {
            self.error += self.delta.x;
            self.at.y += self.step.y;
        }
        Some(point)
    }
}
