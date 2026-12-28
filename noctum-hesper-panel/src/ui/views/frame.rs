//! Everything below the status bar: one view and, over it, the view menu.

use noctum_panel::views::frame;

use crate::ui::views::{Screen, parameters::Graph};

/// Redraw it when what it holds changes.
pub type Frame<'a> = frame::Frame<'a, Graph, Screen<'a>>;
pub type View<'a> = frame::View<'a, Graph, Screen<'a>>;

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::ui::{
        SCREEN_HEIGHT,
        examples::EXAMPLES,
        testing::{Band, UNTOUCHED, WIDTH, pixels},
        views::status_bar::STATUS_BAR_HEIGHT,
    };

    #[test]
    fn drawing_in_bands_matches_drawing_at_once() {
        for example in &EXAMPLES {
            let whole = pixels(&example.frame);
            // The firmware's bands, and bands that cut through every widget.
            for height in [STATUS_BAR_HEIGHT, 7] {
                let mut rows = Vec::new();
                for top in (0..SCREEN_HEIGHT).step_by(height as usize) {
                    let mut band = Band::new(top as i32, height.min(SCREEN_HEIGHT - top));
                    example.frame.draw(&mut band).unwrap();
                    rows.extend(band.pixels);
                }
                assert!(rows == whole, "{} at {height} rows", example.name);
            }
        }
    }

    #[test]
    fn a_frame_fills_the_screen_below_the_status_bar() {
        for example in &EXAMPLES {
            let screen = pixels(&example.frame);
            let (bar, body) = screen.split_at(WIDTH * STATUS_BAR_HEIGHT as usize);
            assert!(
                bar.iter().all(|&pixel| pixel == UNTOUCHED),
                "{}",
                example.name
            );
            assert!(!body.contains(&UNTOUCHED), "{}", example.name);
        }
    }
}
