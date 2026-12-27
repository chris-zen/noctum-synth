//! Everything below the status bar: one view and, over it, the view menu.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

#[cfg(feature = "settings")]
use crate::views::settings::Settings;
use crate::{
    SCREEN_HEIGHT, SCREEN_WIDTH,
    draw::{
        canvas::{Canvas, Paint},
        theme::BACKGROUND,
    },
    views::{menu::Menu, parameters::Parameters, patches::Patches, status_bar::STATUS_BAR_HEIGHT},
};

/// Redraw it when what it holds changes. `G` is the picture of a parameter page
/// and `S` a view of the instrument's own.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a, G, S> {
    pub view: View<'a, G, S>,
    pub menu: Option<Menu<'a>>,
}

#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant, reason = "no heap to box it in")]
pub enum View<'a, G, S> {
    Patches(Patches<'a>),
    Parameters(Parameters<'a, G>),
    #[cfg(feature = "settings")]
    Settings(Settings<'a>),
    Own(S),
}

impl<G: Paint, S: Paint> Frame<'_, G, S> {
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
            View::Parameters(parameters) => parameters.draw(&mut canvas),
            #[cfg(feature = "settings")]
            View::Settings(settings) => settings.draw(&mut canvas),
            View::Own(screen) => screen.paint(&mut canvas),
        }
        if let Some(menu) = &self.menu {
            menu.draw(&mut canvas);
        }
        canvas.finish()
    }
}
