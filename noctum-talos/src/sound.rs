//! The sounds that come with the instrument, three for each model.

use crate::model::{Knobs, Model};

/// Settings of a model that are known to sound good.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FactorySound {
    pub model: Model,
    pub name: &'static str,
    pub knobs: Knobs,
}

impl FactorySound {
    const fn new(model: Model, name: &'static str, knobs: Knobs) -> Self {
        Self { model, name, knobs }
    }
}

impl Model {
    /// The first of its [`FACTORY_SOUNDS`].
    pub const fn default_knobs(self) -> Knobs {
        FACTORY_SOUNDS[3 * self as usize].knobs
    }
}

/// By model, in the order of [`Model::ALL`]. The first of each is its default.
pub const FACTORY_SOUNDS: [FactorySound; 3 * Model::ALL.len()] = [
    FactorySound::new(
        Model::Kick,
        "Tight club",
        Knobs::new(0.36, 0.38, 0.62, 0.30, [0.55, 0.381]),
    ),
    FactorySound::new(
        Model::Kick,
        "Long 808",
        Knobs::new(0.26, 0.86, 0.35, 0.12, [0.30, 0.117]),
    ),
    FactorySound::new(
        Model::Kick,
        "Saturated",
        Knobs::new(0.45, 0.55, 0.75, 0.92, [0.80, 0.60]),
    ),
    FactorySound::new(
        Model::Snare,
        "Classic",
        Knobs::new(0.45, 0.15, 0.60, 0.50, [0.40, 0.35]),
    ),
    FactorySound::new(
        Model::Snare,
        "Deep and round",
        Knobs::new(0.12, 0.60, 0.35, 0.51, [0.20, 0.70]),
    ),
    FactorySound::new(
        Model::Snare,
        "Noise crack",
        Knobs::new(0.65, 0.30, 0.85, 1.00, [0.95, 0.20]),
    ),
    FactorySound::new(
        Model::Clap,
        "Classic",
        Knobs::new(0.38, 0.38, 0.3989, 0.35, [0.25, 0.45]),
    ),
    FactorySound::new(
        Model::Clap,
        "Loose crowd",
        Knobs::new(0.50, 0.55, 0.4896, 0.95, [1.00, 0.60]),
    ),
    FactorySound::new(
        Model::Clap,
        "Dry snap",
        Knobs::new(0.85, 0.05, 0.6503, 0.05, [0.00, 0.10]),
    ),
    FactorySound::new(
        Model::Hat,
        "Closed",
        Knobs::new(0.45, 0.22, 0.60, 0.35, [0.60, 0.00]),
    ),
    FactorySound::new(
        Model::Hat,
        "Open",
        Knobs::new(0.45, 0.68, 0.55, 0.35, [0.60, 0.05]),
    ),
    FactorySound::new(
        Model::Hat,
        "Long cymbal",
        Knobs::new(0.20, 1.00, 0.30, 0.55, [1.00, 0.35]),
    ),
    FactorySound::new(
        Model::Tom,
        "Low",
        Knobs::new(0.18, 0.62, 0.40, 0.10, [0.40, 0.20]),
    ),
    FactorySound::new(
        Model::Tom,
        "Conga",
        Knobs::new(0.75, 0.35, 0.55, 0.05, [0.12, 0.10]),
    ),
    FactorySound::new(
        Model::Tom,
        "Hollow laser",
        Knobs::new(0.60, 0.60, 0.80, 0.90, [1.00, 0.05]),
    ),
    FactorySound::new(
        Model::Bell,
        "Cowbell",
        Knobs::new(0.52, 0.45, 0.42, 0.00, [0.27, 0.17]),
    ),
    FactorySound::new(
        Model::Bell,
        "Clave",
        Knobs::new(0.98, 0.10, 0.70, 0.60, [0.75, 0.17]),
    ),
    FactorySound::new(
        Model::Bell,
        "FM bell",
        Knobs::new(0.55, 0.90, 0.60, 1.00, [0.95, 0.12]),
    ),
    FactorySound::new(
        Model::Skin,
        "Floor tom",
        Knobs::new(0.25, 0.55, 0.35, 0.30, [0.55, 0.35]),
    ),
    FactorySound::new(
        Model::Skin,
        "Frame drum edge",
        Knobs::new(0.40, 0.45, 0.75, 0.90, [0.20, 0.75]),
    ),
    FactorySound::new(
        Model::Skin,
        "Rubber skin",
        Knobs::new(0.10, 0.70, 0.30, 0.10, [1.00, 0.50]),
    ),
    FactorySound::new(
        Model::Wires,
        "Snare",
        Knobs::new(0.45, 0.28, 0.65, 0.25, [0.7640, 0.85]),
    ),
    FactorySound::new(
        Model::Wires,
        "Loose chains",
        Knobs::new(0.15, 0.60, 0.45, 0.40, [0.9363, 0.05]),
    ),
    FactorySound::new(
        Model::Wires,
        "Piccolo edge",
        Knobs::new(0.95, 0.15, 0.95, 0.85, [0.9363, 1.00]),
    ),
    FactorySound::new(
        Model::Bar,
        "Woodblock",
        Knobs::new(0.70, 0.20, 0.50, 0.00, [0.30, 0.75]),
    ),
    FactorySound::new(
        Model::Bar,
        "Metal bar",
        Knobs::new(0.55, 0.65, 0.60, 0.50, [0.65, 0.70]),
    ),
    FactorySound::new(
        Model::Bar,
        "Glass",
        Knobs::new(0.80, 0.50, 0.85, 1.00, [0.20, 0.95]),
    ),
    FactorySound::new(
        Model::Plate,
        "Small hat",
        Knobs::new(0.80, 0.18, 0.90, 0.05, [0.20, 0.10]),
    ),
    FactorySound::new(
        Model::Plate,
        "Gong",
        Knobs::new(0.25, 0.90, 0.45, 1.00, [0.90, 0.00]),
    ),
    FactorySound::new(
        Model::Plate,
        "Scrap metal",
        Knobs::new(0.50, 0.50, 0.75, 0.50, [0.60, 1.00]),
    ),
    FactorySound::new(
        Model::Drops,
        "Few drips",
        Knobs::new(0.40, 0.36668, 0.30, 0.05, [0.12, 0.60]),
    ),
    FactorySound::new(
        Model::Drops,
        "Splash",
        Knobs::new(0.45, 0.29994, 0.85, 0.90, [0.90, 0.45]),
    ),
    FactorySound::new(
        Model::Drops,
        "Tight tick",
        Knobs::new(0.90, 0.23332, 0.60, 0.75, [0.45, 0.05]),
    ),
    FactorySound::new(
        Model::Bubbles,
        "One deep",
        Knobs::new(0.15, 0.45, 0.20, 0.00, [0.25, 0.00]),
    ),
    FactorySound::new(
        Model::Bubbles,
        "Rising blob",
        Knobs::new(0.60, 0.45, 0.30, 0.22, [1.00, 0.35]),
    ),
    FactorySound::new(
        Model::Bubbles,
        "Boiling",
        Knobs::new(0.65, 0.20, 0.75, 0.95, [0.60, 0.90]),
    ),
    FactorySound::new(
        Model::Grains,
        "Shaker",
        Knobs::new(0.50, 0.28, 0.50, 0.15, [0.75, 0.0025]),
    ),
    FactorySound::new(
        Model::Grains,
        "Gravel",
        Knobs::new(0.40, 0.60, 0.60, 1.00, [0.35, 0.0225]),
    ),
    FactorySound::new(
        Model::Grains,
        "Gourd",
        Knobs::new(0.45, 0.35, 0.50, 0.40, [0.60, 0.9025]),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_model_has_three_in_order() {
        for (index, sound) in FACTORY_SOUNDS.iter().enumerate() {
            assert_eq!(sound.model, Model::ALL[index / 3], "{}", sound.name);
            assert_eq!(sound.knobs, sound.knobs.bounded(), "{}", sound.name);
        }
    }
}
