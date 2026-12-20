//! Everything below the status bar: one view and, over it, the view menu.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    SCREEN_HEIGHT, SCREEN_WIDTH,
    draw::{canvas::Canvas, theme::BACKGROUND},
    views::{
        layers::Layers, menu::Menu, modulation::Modulation, parameters::Parameters,
        patches::Patches, sequencer::Sequencer, status_bar::STATUS_BAR_HEIGHT,
    },
};

/// Redraw it when what it holds changes.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub view: View<'a>,
    pub menu: Option<Menu<'a>>,
}

impl Frame<'_> {
    /// Draws the screen below the status bar, in screen coordinates.
    ///
    /// The target may be only a band of rows: what falls outside its bounding
    /// box is skipped.
    pub fn draw<D>(&self, target: &mut D) -> Result<(), D::Error>
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let mut canvas = Canvas::new(target);
        canvas.fill(
            0,
            STATUS_BAR_HEIGHT as i32,
            SCREEN_WIDTH as i32,
            (SCREEN_HEIGHT - STATUS_BAR_HEIGHT) as i32,
            BACKGROUND,
        );
        match &self.view {
            View::Patches(patches) => patches.draw(&mut canvas),
            View::Layers(layers) => layers.draw(&mut canvas),
            View::Parameters(parameters) => parameters.draw(&mut canvas),
            View::Modulation(modulation) => modulation.draw(&mut canvas),
            View::Sequencer(sequencer) => sequencer.draw(&mut canvas),
            #[cfg(feature = "settings")]
            View::Settings(settings) => settings.draw(&mut canvas),
        }
        if let Some(menu) = &self.menu {
            menu.draw(&mut canvas);
        }
        canvas.finish()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum View<'a> {
    Patches(Patches<'a>),
    Layers(Layers),
    Parameters(Parameters<'a>),
    Modulation(Modulation<'a>),
    Sequencer(Sequencer<'a>),
    #[cfg(feature = "settings")]
    Settings(crate::ui::views::settings::Settings<'a>),
}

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
