//! The parameters of the sound: [`ParamId`] in code, [`PARAMS`] for hosts.

use synth_core::param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit};

use crate::patch::{BodyEngine, ExciterEngine};

/// A parameter that a [`Patch`](crate::Patch) stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamId {
    ExciterEngine,
    ExciterColour,
    ExciterShape,
    ExciterContour,
    ExciterLevel,
    BodyEngine,
    BodyStructure,
    BodyBrightness,
    BodyDamping,
    BodyLevel,
    PlayGlide,
    PlayLegato,
    PlayDamper,
}

impl ParamId {
    /// Every parameter in index order.
    pub const ALL: [Self; 13] = [
        Self::ExciterEngine,
        Self::ExciterColour,
        Self::ExciterShape,
        Self::ExciterContour,
        Self::ExciterLevel,
        Self::BodyEngine,
        Self::BodyStructure,
        Self::BodyBrightness,
        Self::BodyDamping,
        Self::BodyLevel,
        Self::PlayGlide,
        Self::PlayLegato,
        Self::PlayDamper,
    ];

    pub const fn index(self) -> ParamIndex {
        ParamIndex(self as u16)
    }

    /// The parameter `index` stands for, or `None` if there is none.
    pub fn from_index(index: ParamIndex) -> Option<Self> {
        Self::ALL.get(index.position()).copied()
    }

    pub fn spec(self) -> &'static ParamSpec {
        &SPECS[self.index().position()]
    }
}

impl From<ParamId> for ParamIndex {
    fn from(id: ParamId) -> Self {
        id.index()
    }
}

/// Every [`ParamId`], described for hosts.
pub static PARAMS: ParamTable = ParamTable::new(&SPECS);

static SPECS: [ParamSpec; ParamId::ALL.len()] = [
    engine(
        ParamId::ExciterEngine,
        "exciter_engine",
        "Exciter",
        EXCITER,
        ExciterEngine::ALL.len(),
        |index| ExciterEngine::ALL[index].name(),
        "The engine that sets the body in motion.",
    ),
    amount(
        ParamId::ExciterColour,
        "exciter_colour",
        "Colour",
        EXCITER,
        "Brightness of the excitation, from little but the note to boosted treble.",
    ),
    amount(
        ParamId::ExciterShape,
        "exciter_shape",
        "Shape",
        EXCITER,
        "Saw: from saw to triangle. Noise: from sparse dust to white noise.",
    ),
    amount(
        ParamId::ExciterContour,
        "exciter_contour",
        "Contour",
        EXCITER,
        "From a short burst (pluck, strike) to a sound that lasts while the key is held (bow, breath).",
    ),
    amount(
        ParamId::ExciterLevel,
        "exciter_level",
        "Exciter Level",
        EXCITER,
        "How hard the exciter drives the body; a string driven hard compresses.",
    ),
    engine(
        ParamId::BodyEngine,
        "body_engine",
        "Body",
        BODY,
        BodyEngine::ALL.len(),
        |index| BodyEngine::ALL[index].name(),
        "The engine that resonates; Dry passes the exciter through.",
    ),
    amount(
        ParamId::BodyStructure,
        "body_structure",
        "Structure",
        BODY,
        "String: from flexible to stiff. Modal: from string through bar and drum skin to plate. A saw also scrapes more, to reach partials that are not harmonic.",
    ),
    amount(
        ParamId::BodyBrightness,
        "body_brightness",
        "Brightness",
        BODY,
        "How strongly and how long the high partials ring.",
    ),
    amount(
        ParamId::BodyDamping,
        "body_damping",
        "Damping",
        BODY,
        "From a ring of 12 seconds to a muted one.",
    ),
    amount(
        ParamId::BodyLevel,
        "body_level",
        "Body Level",
        BODY,
        "Level of the body in the output.",
    ),
    amount(
        ParamId::PlayGlide,
        "play_glide",
        "Glide",
        PLAY,
        "Time the pitch takes from one key to the next: none at 0, 2 seconds at 1.",
    ),
    ParamSpec {
        kind: ParamKind::Toggle,
        ..amount(
            ParamId::PlayLegato,
            "play_legato",
            "Legato",
            PLAY,
            "On: a key pressed while another is held changes the pitch without a new strike, and only then does it glide. Off: every key strikes.",
        )
    },
    amount(
        ParamId::PlayDamper,
        "play_damper",
        "Damper",
        PLAY,
        "How soon a released key ends the note: 0 lets the body ring on, 1 chokes it.",
    ),
];

const EXCITER: &str = "exciter";
const BODY: &str = "body";
const PLAY: &str = "play";

const fn amount(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        index: id.index(),
        key,
        label,
        group,
        kind: ParamKind::Continuous(ParamUnit::Amount),
        min: 0.0,
        max: 1.0,
        description,
        hidden: false,
    }
}

const fn engine(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    count: usize,
    name: fn(usize) -> &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        index: id.index(),
        key,
        label,
        group,
        kind: ParamKind::Choice { count, label: name },
        min: 0.0,
        max: (count - 1) as f32,
        description,
        hidden: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_keys_lead_back_to_the_parameter() {
        for id in ParamId::ALL {
            assert_eq!(ParamId::from_index(id.index()), Some(id));
            assert_eq!(PARAMS.from_key(id.spec().key).unwrap().index, id.index());
        }
        assert_eq!(ParamId::from_index(ParamIndex(13)), None);
    }
}
