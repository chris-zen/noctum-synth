//! A sound: the engines and macros of the exciter and the body.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::param::ParamId;

/// The version [`PatchFile`] writes.
#[cfg(feature = "serde")]
pub const PATCH_SCHEMA_VERSION: u8 = 1;

/// A sound as the engine plays it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Patch {
    pub exciter: ExciterPatch,
    pub body: BodyPatch,
    pub play: PlayPatch,
}

impl Patch {
    /// Value of a parameter, in the unit of its [`ParamId::spec`].
    pub fn param(&self, id: ParamId) -> f32 {
        let Self {
            exciter,
            body,
            play,
        } = self;
        match id {
            ParamId::ExciterEngine => position(&ExciterEngine::ALL, exciter.engine),
            ParamId::ExciterColour => exciter.colour,
            ParamId::ExciterShape => exciter.shape,
            ParamId::ExciterContour => exciter.contour,
            ParamId::ExciterLevel => exciter.level,
            ParamId::BodyEngine => position(&BodyEngine::ALL, body.engine),
            ParamId::BodyStructure => body.structure,
            ParamId::BodyBrightness => body.brightness,
            ParamId::BodyDamping => body.damping,
            ParamId::BodyLevel => body.level,
            ParamId::PlayGlide => play.glide,
            ParamId::PlayLegato => f32::from(u8::from(play.legato)),
            ParamId::PlayDamper => play.damper,
        }
    }

    /// Sets a parameter, brought into its range. NaN is ignored.
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        if value.is_nan() {
            return;
        }
        let value = id.spec().clamp(value);
        let Self {
            exciter,
            body,
            play,
        } = self;
        match id {
            ParamId::ExciterEngine => exciter.engine = ExciterEngine::ALL[value as usize],
            ParamId::ExciterColour => exciter.colour = value,
            ParamId::ExciterShape => exciter.shape = value,
            ParamId::ExciterContour => exciter.contour = value,
            ParamId::ExciterLevel => exciter.level = value,
            ParamId::BodyEngine => body.engine = BodyEngine::ALL[value as usize],
            ParamId::BodyStructure => body.structure = value,
            ParamId::BodyBrightness => body.brightness = value,
            ParamId::BodyDamping => body.damping = value,
            ParamId::BodyLevel => body.level = value,
            ParamId::PlayGlide => play.glide = value,
            ParamId::PlayLegato => play.legato = value >= 0.5,
            ParamId::PlayDamper => play.damper = value,
        }
    }

    /// The patch with every value in range; the default takes the place of a
    /// NaN.
    pub fn validated(&self) -> Self {
        let mut valid = Self::default();
        for id in ParamId::ALL {
            valid.set_param(id, self.param(id));
        }
        valid
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExciterPatch {
    pub engine: ExciterEngine,
    pub colour: f32,
    pub shape: f32,
    pub contour: f32,
    pub level: f32,
}

impl Default for ExciterPatch {
    fn default() -> Self {
        Self {
            engine: ExciterEngine::Noise,
            colour: 0.7,
            shape: 1.0,
            contour: 0.1,
            level: 1.0,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyPatch {
    pub engine: BodyEngine,
    pub structure: f32,
    pub brightness: f32,
    pub damping: f32,
    pub level: f32,
}

impl Default for BodyPatch {
    fn default() -> Self {
        Self {
            engine: BodyEngine::String,
            structure: 0.0,
            brightness: 0.6,
            damping: 0.35,
            level: 1.0,
        }
    }
}

/// How the keys play the sound.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(default))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayPatch {
    pub glide: f32,
    pub legato: bool,
    pub damper: f32,
}

impl Default for PlayPatch {
    /// As the instrument played before it had these: a released note ends in
    /// 0.4 seconds.
    fn default() -> Self {
        Self {
            glide: 0.0,
            legato: false,
            damper: 0.62,
        }
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExciterEngine {
    Saw,
    Noise,
    /// A mallet on a Hertzian contact, which may bounce and roll.
    Mallet,
    /// Two sine operators, after Chowning.
    Fm,
    /// Our own wavetables, one morphing into the next.
    Wavetable,
    /// A sine for each partial, which may stretch apart.
    Additive,
}

impl ExciterEngine {
    /// A new engine goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 6] = [
        Self::Saw,
        Self::Noise,
        Self::Mallet,
        Self::Fm,
        Self::Wavetable,
        Self::Additive,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Saw => "Saw",
            Self::Noise => "Noise",
            Self::Mallet => "Mallet",
            Self::Fm => "FM",
            Self::Wavetable => "Wavetable",
            Self::Additive => "Additive",
        }
    }
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(rename_all = "snake_case")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyEngine {
    /// No body: the exciter alone.
    Dry,
    String,
    Modal,
    /// Two OTA low-pass filters that ring: one at the note, one above it.
    Filter,
    Comb,
    /// A blown bore of two cylinders.
    Tube,
}

impl BodyEngine {
    /// A new engine goes at the end: a parameter value is a place in this list.
    pub const ALL: [Self; 6] = [
        Self::Dry,
        Self::String,
        Self::Modal,
        Self::Filter,
        Self::Comb,
        Self::Tube,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Dry => "Dry",
            Self::String => "String",
            Self::Modal => "Modal",
            Self::Filter => "Filter",
            Self::Comb => "Comb",
            Self::Tube => "Tube",
        }
    }
}

/// A patch as a file holds it. A field that is missing, as in a file from
/// before the field existed, gets its default.
#[cfg(feature = "serde")]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchFile {
    schema_version: u8,
    #[serde(default)]
    exciter: ExciterPatch,
    #[serde(default)]
    body: BodyPatch,
    #[serde(default)]
    play: PlayPatch,
}

#[cfg(feature = "serde")]
impl From<&Patch> for PatchFile {
    fn from(patch: &Patch) -> Self {
        Self {
            schema_version: PATCH_SCHEMA_VERSION,
            exciter: patch.exciter,
            body: patch.body,
            play: patch.play,
        }
    }
}

#[cfg(feature = "serde")]
impl PatchFile {
    /// The patch, with its values in range, or `None` for a version this
    /// build does not know.
    pub fn into_patch(self) -> Option<Patch> {
        let Self {
            schema_version,
            exciter,
            body,
            play,
        } = self;
        (schema_version == PATCH_SCHEMA_VERSION).then(|| {
            Patch {
                exciter,
                body,
                play,
            }
            .validated()
        })
    }
}

fn position<T: PartialEq>(all: &[T], value: T) -> f32 {
    all.iter()
        .position(|candidate| *candidate == value)
        .unwrap_or(0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_parameter_reads_back_and_leaves_the_others() {
        for id in ParamId::ALL {
            let default = Patch::default();
            let mut patch = default;
            let value = if default.param(id) == 0.0 { 1.0 } else { 0.0 };
            patch.set_param(id, value);
            for other in ParamId::ALL {
                let expected = if other == id {
                    value
                } else {
                    default.param(other)
                };
                assert_eq!(patch.param(other), expected, "{id:?} {other:?}");
            }
        }
    }

    #[test]
    fn values_are_brought_into_range_and_nan_is_ignored() {
        let mut patch = Patch::default();
        patch.set_param(ParamId::BodyEngine, f32::INFINITY);
        assert_eq!(patch.body.engine, *BodyEngine::ALL.last().unwrap());
        patch.set_param(ParamId::BodyDamping, -3.0);
        assert_eq!(patch.body.damping, 0.0);
        patch.set_param(ParamId::BodyDamping, f32::NAN);
        assert_eq!(patch.body.damping, 0.0);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_round_trips() {
        let mut patch = Patch::default();
        for (index, id) in ParamId::ALL.into_iter().enumerate() {
            patch.set_param(id, index as f32 * 0.08);
        }
        let json = serde_json::to_string(&PatchFile::from(&patch)).unwrap();
        let file: PatchFile = serde_json::from_str(&json).unwrap();
        assert_eq!(file.into_patch(), Some(patch));
    }

    /// Files and controllers hold an engine by its place or its name, so neither
    /// of those of an engine there is may change.
    #[test]
    fn an_engine_keeps_its_place() {
        let mut patch = Patch::default();
        let names: [_; ExciterEngine::ALL.len()] =
            ["Saw", "Noise", "Mallet", "FM", "Wavetable", "Additive"];
        for (value, engine) in names.into_iter().enumerate() {
            patch.set_param(ParamId::ExciterEngine, value as f32);
            assert_eq!(patch.exciter.engine.name(), engine);
        }
        let names: [_; BodyEngine::ALL.len()] =
            ["Dry", "String", "Modal", "Filter", "Comb", "Tube"];
        for (value, engine) in names.into_iter().enumerate() {
            patch.set_param(ParamId::BodyEngine, value as f32);
            assert_eq!(patch.body.engine.name(), engine);
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn every_engine_has_its_name_in_a_file() {
        // Of the same length, so that a new engine cannot be left out.
        let names: [_; ExciterEngine::ALL.len()] =
            ["saw", "noise", "mallet", "fm", "wavetable", "additive"];
        for (engine, name) in ExciterEngine::ALL.into_iter().zip(names) {
            let json = serde_json::to_string(&engine).unwrap();
            assert_eq!(json, serde_json::to_string(name).unwrap());
        }
        let names: [_; BodyEngine::ALL.len()] =
            ["dry", "string", "modal", "filter", "comb", "tube"];
        for (engine, name) in BodyEngine::ALL.into_iter().zip(names) {
            let json = serde_json::to_string(&engine).unwrap();
            assert_eq!(json, serde_json::to_string(name).unwrap());
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_may_miss_fields_but_not_come_from_the_future() {
        let read = |json| {
            serde_json::from_str::<PatchFile>(json)
                .unwrap()
                .into_patch()
        };
        let patch =
            read(r#"{"schema_version": 1, "body": {"engine": "modal", "damping": 7.0}}"#).unwrap();
        let expected = Patch {
            body: BodyPatch {
                engine: BodyEngine::Modal,
                damping: 1.0,
                ..BodyPatch::default()
            },
            ..Patch::default()
        };
        assert_eq!(patch, expected);
        assert_eq!(read(r#"{"schema_version": 2}"#), None);
    }
}
