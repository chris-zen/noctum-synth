//! The picture shown from early in the boot until the front panel starts: the
//! name, with smooth edges.
//!
//! The screen has no way to smooth an edge by itself, so everything is drawn
//! larger than it is shown and averaged down: text is rendered at the font's
//! full size into a mask that is shrunk.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use noctum_hesper_panel::ui::draw::theme;
use u8g2_fonts::{
    FontRenderer, fonts,
    types::{FontColor, VerticalPosition},
};

use crate::screen::canvas::Canvas;

/// The panel's own colours, so that the boot screen and the UI match: the
/// accent is the UI's green, the text its white, the note its label grey.
const BACKGROUND: Rgb565 = theme::BACKGROUND;
const TITLE: Rgb565 = theme::TEXT;
const ACCENT: Rgb565 = theme::ACCENT;
const DIM: Rgb565 = theme::LABEL;

const NAME: &str = "NOCTUM";
const MODEL: &str = "MINI";
const NOTE: &str = "Starting...";

/// Draws the logo screen on black.
pub fn draw(canvas: &mut Canvas) {
    let _ = canvas.clear(BACKGROUND);
    let centre = canvas.width() as i32 / 2;

    let title = FontRenderer::new::<fonts::u8g2_font_logisoso58_tr>();
    let small = FontRenderer::new::<fonts::u8g2_font_logisoso32_tr>();
    text(
        canvas,
        &title,
        NAME,
        Style::new(0.58, 16, centre, 92, TITLE),
    );
    text(
        canvas,
        &title,
        MODEL,
        Style::new(0.30, 40, centre, 138, ACCENT),
    );
    text(canvas, &small, NOTE, Style::new(0.34, 6, centre, 214, DIM));
}

/// How a line of text is drawn.
struct Style {
    /// Shown size over the font's own: below 1 shrinks, which smooths.
    scale: f32,
    /// Extra space between letters, in the font's own pixels.
    tracking: i32,
    centre: i32,
    top: i32,
    color: Rgb565,
}

impl Style {
    fn new(scale: f32, tracking: i32, centre: i32, top: i32, color: Rgb565) -> Self {
        Self {
            scale,
            tracking,
            centre,
            top,
            color,
        }
    }
}

/// Draws `content` centred on `style.centre`, with the top of its letters' box
/// at `style.top`.
fn text(canvas: &mut Canvas, font: &FontRenderer, content: &str, style: Style) {
    let Some(mask) = Mask::render(font, content, style.tracking) else {
        return;
    };
    let left = style.centre - (mask.width as f32 * style.scale / 2.0) as i32;
    mask.draw_scaled(canvas, left, style.top, style.scale, style.color);
}

/// How much of each pixel a shape covers, from 0 to 255.
struct Mask {
    width: usize,
    height: usize,
    coverage: Vec<u8>,
}

impl Mask {
    /// The letters at the font's full size, `tracking` pixels apart.
    fn render(font: &FontRenderer, content: &str, tracking: i32) -> Option<Self> {
        const HEIGHT: u16 = 72;
        let advances: Vec<i32> = content
            .chars()
            .map(|letter| {
                font.get_rendered_dimensions(
                    &*letter.encode_utf8(&mut [0; 4]),
                    Point::zero(),
                    VerticalPosition::Top,
                )
                .ok()
                .map_or(0, |dimensions| dimensions.advance.x)
            })
            .collect();
        let width = advances.iter().sum::<i32>() + tracking * (advances.len() as i32 - 1);
        if width <= 0 {
            return None;
        }
        let mut canvas = Canvas::new(width as u16, HEIGHT);
        let mut pen = 0;
        for (letter, advance) in content.chars().zip(advances) {
            let _ = font.render(
                &*letter.encode_utf8(&mut [0; 4]),
                Point::new(pen, 0),
                VerticalPosition::Top,
                FontColor::Transparent(Rgb565::WHITE),
                &mut canvas,
            );
            pen += advance + tracking;
        }
        let coverage = (0..u32::from(HEIGHT))
            .flat_map(|y| (0..width as u32).map(move |x| (x, y)))
            .map(|(x, y)| {
                if canvas.pixel(x, y) == Rgb565::BLACK {
                    0
                } else {
                    255
                }
            })
            .collect();
        Some(Self {
            width: width as usize,
            height: usize::from(HEIGHT),
            coverage,
        })
    }

    /// Shrinks the mask by `scale` (at most 1), averaging the source pixels
    /// under each shown pixel, and blends `color` over the canvas.
    fn draw_scaled(&self, canvas: &mut Canvas, left: i32, top: i32, scale: f32, color: Rgb565) {
        let shown_width = (self.width as f32 * scale).ceil() as i32;
        let shown_height = (self.height as f32 * scale).ceil() as i32;
        for dy in 0..shown_height {
            for dx in 0..shown_width {
                let alpha = self.average(dx as f32 / scale, dy as f32 / scale, 1.0 / scale);
                blend(canvas, Point::new(left + dx, top + dy), color, alpha);
            }
        }
    }

    /// The mean coverage of the square of `size` source pixels from (`x`, `y`).
    fn average(&self, x: f32, y: f32, size: f32) -> f32 {
        let (mut total, mut area) = (0.0, 0.0);
        let (end_x, end_y) = (x + size, y + size);
        for row in (y.floor() as usize)..(end_y.ceil() as usize) {
            let overlap_y = (end_y.min(row as f32 + 1.0) - y.max(row as f32)).max(0.0);
            for column in (x.floor() as usize)..(end_x.ceil() as usize) {
                let overlap_x = (end_x.min(column as f32 + 1.0) - x.max(column as f32)).max(0.0);
                let weight = overlap_x * overlap_y;
                area += weight;
                if row < self.height && column < self.width {
                    total += weight * f32::from(self.coverage[row * self.width + column]);
                }
            }
        }
        if area > 0.0 {
            total / area / 255.0
        } else {
            0.0
        }
    }
}

/// Mixes `alpha` of `color` into the pixel at `at`.
fn blend(canvas: &mut Canvas, at: Point, color: Rgb565, alpha: f32) {
    if alpha <= 0.0 || at.x < 0 || at.y < 0 {
        return;
    }
    let (x, y) = (at.x as u32, at.y as u32);
    if x >= canvas.width() || y >= canvas.height() {
        return;
    }
    let below = canvas.pixel(x, y);
    let mix = |from: u8, to: u8| {
        (f32::from(from) + (f32::from(to) - f32::from(from)) * alpha.min(1.0)).round() as u8
    };
    let mixed = Rgb565::new(
        mix(below.r(), color.r()),
        mix(below.g(), color.g()),
        mix(below.b(), color.b()),
    );
    let _ = Pixel(at, mixed).draw(canvas);
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use embedded_graphics::{pixelcolor::Rgb565, prelude::RgbColor};

    use crate::screen::{canvas::Canvas, splash::draw};

    fn lit(canvas: &Canvas) -> Vec<(u32, u32)> {
        (0..canvas.height())
            .flat_map(|y| (0..canvas.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| canvas.pixel(x, y) != Rgb565::BLACK)
            .collect()
    }

    #[test]
    fn the_logo_is_drawn_inside_the_screen_around_its_middle() {
        let mut canvas = Canvas::new(320, 240);
        draw(&mut canvas);
        let lit = lit(&canvas);

        assert!(lit.len() > 1000, "only {} pixels lit", lit.len());
        let left = lit.iter().map(|&(x, _)| x).min().unwrap();
        let right = lit.iter().map(|&(x, _)| x).max().unwrap();
        let (top, bottom) = (
            lit.iter().map(|&(_, y)| y).min().unwrap(),
            lit.iter().map(|&(_, y)| y).max().unwrap(),
        );
        assert!(left > 20 && right < 300, "spans {left}..{right}");
        assert!(top > 10 && bottom < 230, "spans {top}..{bottom}");
        // Balanced about the centre line, within a letter's tracking.
        assert!(left.abs_diff(319 - right) < 14, "{left} {right}");
    }

    #[test]
    fn edges_are_smooth() {
        let mut canvas = Canvas::new(320, 240);
        draw(&mut canvas);
        let colors: HashSet<u16> = lit(&canvas)
            .into_iter()
            .map(|(x, y)| {
                let pixel = canvas.pixel(x, y);
                u16::from(pixel.r()) << 11 | u16::from(pixel.g()) << 5 | u16::from(pixel.b())
            })
            .collect();
        // Flat colours alone would be about four; blended edges add many more.
        assert!(colors.len() > 40, "only {} distinct colours", colors.len());
    }

    #[test]
    fn drawing_twice_gives_the_same_picture() {
        let (mut first, mut second) = (Canvas::new(320, 240), Canvas::new(320, 240));
        draw(&mut first);
        draw(&mut second);
        draw(&mut second);
        assert_eq!(first.bytes(), second.bytes());
    }
}
