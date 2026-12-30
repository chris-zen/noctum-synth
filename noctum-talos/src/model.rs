//! The drums a voice can play, and their knobs.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// A drum. Files hold it by its [key](Self::key).
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Kick,
    Snare,
    Clap,
    Hat,
    Tom,
    Bell,
    Skin,
    Wires,
    Bar,
    Plate,
    Drops,
    Bubbles,
    Grains,
}

impl Model {
    /// All of them, by their style.
    pub const ALL: [Self; 13] = [
        Self::Kick,
        Self::Snare,
        Self::Clap,
        Self::Hat,
        Self::Tom,
        Self::Bell,
        Self::Skin,
        Self::Wires,
        Self::Bar,
        Self::Plate,
        Self::Drops,
        Self::Bubbles,
        Self::Grains,
    ];

    pub const fn style(self) -> Style {
        match self {
            Self::Kick | Self::Snare | Self::Clap | Self::Hat | Self::Tom | Self::Bell => {
                Style::Analog
            }
            Self::Skin | Self::Wires | Self::Bar | Self::Plate => Style::Modal,
            Self::Drops | Self::Bubbles | Self::Grains => Style::Particle,
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Kick => "kick",
            Self::Snare => "snare",
            Self::Clap => "clap",
            Self::Hat => "hat",
            Self::Tom => "tom",
            Self::Bell => "bell",
            Self::Skin => "skin",
            Self::Wires => "wires",
            Self::Bar => "bar",
            Self::Plate => "plate",
            Self::Drops => "drops",
            Self::Bubbles => "bubbles",
            Self::Grains => "grains",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Kick => "Kick",
            Self::Snare => "Snare",
            Self::Clap => "Clap",
            Self::Hat => "Hat",
            Self::Tom => "Tom",
            Self::Bell => "Bell",
            Self::Skin => "Skin",
            Self::Wires => "Wires",
            Self::Bar => "Bar",
            Self::Plate => "Plate",
            Self::Drops => "Drops",
            Self::Bubbles => "Bubbles",
            Self::Grains => "Grains",
        }
    }

    /// The MIDI note that plays it in a kit that does not say otherwise, as near to
    /// General MIDI as there is one.
    pub const fn default_note(self) -> u8 {
        match self {
            Self::Kick => 36,
            Self::Snare => 38,
            Self::Clap => 39,
            Self::Hat => 42,
            Self::Tom => 45,
            Self::Bell => 56,
            Self::Skin => 41,
            Self::Wires => 40,
            Self::Bar => 76,
            Self::Plate => 49,
            Self::Drops => 80,
            Self::Bubbles => 78,
            Self::Grains => 70,
        }
    }

    /// What the two knobs of [`Knobs::own`] are called. One that the model has no use for
    /// is called nothing.
    pub const fn own_knobs(self) -> [&'static str; 2] {
        match self {
            Self::Kick => ["Punch", "Click"],
            Self::Snare => ["", "Bend"],
            Self::Clap => ["Hands", "Tail"],
            Self::Hat => ["Spread", "Attack"],
            Self::Tom => ["Bend", "Noise"],
            Self::Bell => ["Interval", "Strike"],
            Self::Skin => ["Bend", "Mallet"],
            Self::Wires => ["Wires", "Tightness"],
            Self::Bar => ["Position", "Mallet"],
            Self::Plate => ["Bloom", "Rattle"],
            Self::Drops => ["Density", "Scatter"],
            Self::Bubbles => ["Rise", "Scatter"],
            Self::Grains => ["Density", "Shell"],
        }
    }
}

/// How a drum is made. It only sorts the list of models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Oscillators and filtered noise under envelopes.
    Analog,
    /// A body whose modes ring when it is struck.
    Modal,
    /// Many short sounds.
    Particle,
}

/// The knobs of a drum, each from 0 to 1.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Knobs {
    /// Pitch or size.
    pub tune: f32,
    pub decay: f32,
    /// From dark to bright.
    pub color: f32,
    /// The character of the model.
    pub shape: f32,
    /// See [`Model::own_knobs`].
    pub own: [f32; 2],
}

impl Knobs {
    pub const fn new(tune: f32, decay: f32, color: f32, shape: f32, own: [f32; 2]) -> Self {
        Self {
            tune,
            decay,
            color,
            shape,
            own,
        }
    }

    /// With each within its range.
    pub(crate) fn bounded(self) -> Self {
        let bound = |value: f32| {
            if value.is_nan() {
                0.5
            } else {
                value.clamp(0.0, 1.0)
            }
        };
        Self {
            tune: bound(self.tune),
            decay: bound(self.decay),
            color: bound(self.color),
            shape: bound(self.shape),
            own: self.own.map(bound),
        }
    }
}
