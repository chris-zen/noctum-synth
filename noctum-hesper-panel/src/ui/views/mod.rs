//! What the screen shows: the status bar and, below it, one view and the view
//! menu.

pub mod frame;
pub mod layers;
pub mod parameters;
pub mod sequencer;

#[cfg(feature = "settings")]
pub use noctum_panel::views::settings;
pub use noctum_panel::views::{menu, patches, routes, status_bar};

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::ui::{
    draw::canvas::{Canvas, Paint},
    views::{layers::Layers, routes::Routes, sequencer::Sequencer},
};

/// The views that only Hesper has.
#[derive(Clone, Copy, Debug)]
#[allow(clippy::large_enum_variant, reason = "no heap to box it in")]
pub enum Screen<'a> {
    Layers(Layers),
    Modulation(Routes<'a>),
    Sequencer(Sequencer<'a>),
}

impl Paint for Screen<'_> {
    fn paint<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        match self {
            Self::Layers(layers) => layers.draw(canvas),
            Self::Modulation(routes) => routes.draw(canvas),
            Self::Sequencer(sequencer) => sequencer.draw(canvas),
        }
    }
}
