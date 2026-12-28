//! Complete two-layer synthesizer patch model.
//!
//! Format decisions follow this source hierarchy, in descending authority:
//!
//! 1. Sequential's official [Prophet Rev2 User's Guide], [Prophet '08 manual],
//!    and the official SysEx fixtures committed with this repository.
//! 2. Behavior verified across the complete official factory-program corpus.
//! 3. Independent editor implementations such as [Edisyn].
//! 4. Forum research, used only to corroborate the sources above.
//!
//! [Prophet Rev2 User's Guide]: https://www.sequential.com/wp-content/uploads/2019/05/Prophet-Rev2-Users-Guide-1.2.2.pdf
//! [Prophet '08 manual]: https://www.sequential.com/downloads/prophet_keyboard/doc/Prophet_08_Manual_v1.3.pdf
//! [Edisyn]: https://github.com/eclab/edisyn

use core::ops::{Deref, DerefMut};

#[cfg(feature = "serde")]
use noctum_core::sequencer::PatternBank;
#[cfg(feature = "serde")]
use serde::{Deserialize, Deserializer, Serialize};

#[cfg(feature = "serde")]
use crate::instrument::LayerSequence;
use crate::instrument::{
    LayerPatch, ProgramPatterns, ProgramSequences,
    sequencer::convert::{Misfit, rev2_sequence, write_patterns},
};

/// Lowest split-point note accepted by the official [Prophet Rev2 range].
///
/// [Prophet Rev2 range]: https://www.sequential.com/wp-content/uploads/2019/05/Prophet-Rev2-Users-Guide-1.2.2.pdf
pub const MIN_SPLIT_POINT: u8 = 0;

/// Highest split-point note accepted by the official [Prophet Rev2 range].
///
/// [Prophet Rev2 range]: https://www.sequential.com/wp-content/uploads/2019/05/Prophet-Rev2-Users-Guide-1.2.2.pdf
pub const MAX_SPLIT_POINT: u8 = 120;

/// Default split point used by a new program, within the official [Prophet Rev2 range].
///
/// [Prophet Rev2 range]: https://www.sequential.com/wp-content/uploads/2019/05/Prophet-Rev2-Users-Guide-1.2.2.pdf
pub const DEFAULT_SPLIT_POINT: u8 = 60;

/// Version of the stable patch-file JSON envelope.
#[cfg(feature = "serde")]
pub const PATCH_SCHEMA_VERSION: u8 = 2;

/// The version of a file with patterns. Programs without any keep the version
/// before, which earlier builds read. They refuse this one, where they would
/// drop the patterns.
#[cfg(feature = "serde")]
const PATTERNS_SCHEMA_VERSION: u8 = 3;

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayerId {
    #[default]
    A,
    B,
}

/// Prophet two-layer keyboard mode. Raw values follow the official [Prophet '08
/// manual], the official Rev2 factory corpus, and [Edisyn's live value order].
///
/// [Prophet '08 manual]: https://www.sequential.com/downloads/prophet_keyboard/doc/Prophet_08_Manual_v1.3.pdf
/// [Edisyn's live value order]: https://github.com/eclab/edisyn
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LayerMode {
    #[default]
    Normal,
    Stack,
    Split,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone)]
pub struct Patch {
    pub layer_a: LayerPatch,
    pub layer_b: LayerPatch,
    pub mode: LayerMode,
    #[cfg_attr(feature = "serde", serde(deserialize_with = "deserialize_split_point"))]
    pub split_point: u8,
}

/// A patch with its patterns, as a patch file holds them. It is for hosts with
/// plenty of memory: the engine takes the two apart.
#[derive(Debug, Clone, Default)]
pub struct Program {
    pub patch: Patch,
    pub patterns: ProgramPatterns,
}

impl Program {
    /// The program for a real Rev2. Where a layer's selected pattern would not
    /// play the same there, its sequence is empty and the reason comes with it:
    /// first for layer A, then for B.
    pub fn to_stored(&self) -> (StoredProgram, [Option<Misfit>; 2]) {
        let (patch, patterns) = (&self.patch, &self.patterns);
        let (layer_a, misfit_a) = rev2_sequence(&patterns.layer_a, patch.layer_a.clock_divide);
        let (layer_b, misfit_b) = rev2_sequence(&patterns.layer_b, patch.layer_b.clock_divide);
        let stored = StoredProgram {
            patch: patch.clone(),
            sequences: ProgramSequences { layer_a, layer_b },
        };
        (stored, [misfit_a, misfit_b])
    }
}

impl From<Patch> for Program {
    fn from(patch: Patch) -> Self {
        Self {
            patch,
            patterns: ProgramPatterns::default(),
        }
    }
}

impl Deref for Program {
    type Target = Patch;

    fn deref(&self) -> &Patch {
        &self.patch
    }
}

impl DerefMut for Program {
    fn deref_mut(&mut self) -> &mut Patch {
        &mut self.patch
    }
}

/// A program as a Rev2 stores it, with sequences in place of patterns.
#[derive(Debug, Clone, Default)]
pub struct StoredProgram {
    pub patch: Patch,
    pub sequences: ProgramSequences,
}

impl StoredProgram {
    /// Fills `patterns` with what the sequences play.
    pub fn write_patterns(&self, patterns: &mut ProgramPatterns) {
        for layer in [LayerId::A, LayerId::B] {
            write_patterns(
                self.sequences.layer(layer),
                self.patch.layer(layer).clock_divide,
                patterns.layer_mut(layer),
            );
        }
    }

    pub fn into_program(self) -> Program {
        let mut patterns = ProgramPatterns::default();
        self.write_patterns(&mut patterns);
        Program {
            patch: self.patch,
            patterns,
        }
    }
}

impl From<Patch> for StoredProgram {
    fn from(patch: Patch) -> Self {
        Self {
            patch,
            sequences: ProgramSequences::default(),
        }
    }
}

impl Deref for StoredProgram {
    type Target = Patch;

    fn deref(&self) -> &Patch {
        &self.patch
    }
}

impl DerefMut for StoredProgram {
    fn deref_mut(&mut self) -> &mut Patch {
        &mut self.patch
    }
}

/// Stable, versioned representation used for patch files.
///
/// Keeping this envelope in `noctum-hesper` gives the desktop app and host tools
/// one serialization contract without coupling the crate to `serde_json`.
#[cfg(feature = "serde")]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchFile {
    schema_version: u8,
    mode: LayerMode,
    split_point: u8,
    layers: PatchFileLayers,
}

#[cfg(feature = "serde")]
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchFileLayers {
    a: LayerFile,
    b: LayerFile,
}

/// A layer in a file: the fields of its patch, and its patterns beside them.
#[cfg(feature = "serde")]
#[derive(Serialize, Deserialize)]
struct LayerFile {
    #[serde(flatten)]
    patch: LayerPatch,
    #[serde(default, skip_serializing_if = "PatternBank::is_empty")]
    patterns: PatternBank,
    /// The sequences of a file from before patterns replaced them.
    #[serde(default, skip_serializing)]
    sequence: Option<LayerSequence>,
}

#[cfg(feature = "serde")]
impl LayerFile {
    fn into_parts(self) -> (LayerPatch, PatternBank) {
        let mut patterns = self.patterns;
        if patterns.is_empty()
            && let Some(mut sequence) = self.sequence
        {
            sequence.validate();
            write_patterns(&sequence, self.patch.clock_divide, &mut patterns);
        }
        (self.patch, patterns)
    }
}

#[cfg(feature = "serde")]
impl From<&Program> for PatchFile {
    fn from(program: &Program) -> Self {
        let mut file = Self::from(&program.patch);
        file.layers.a.patterns.clone_from(&program.patterns.layer_a);
        file.layers.b.patterns.clone_from(&program.patterns.layer_b);
        let ProgramPatterns { layer_a, layer_b } = &program.patterns;
        if !(layer_a.is_empty() && layer_b.is_empty()) {
            file.schema_version = PATTERNS_SCHEMA_VERSION;
        }
        file
    }
}

/// A file without patterns.
#[cfg(feature = "serde")]
impl From<&Patch> for PatchFile {
    fn from(patch: &Patch) -> Self {
        let layer = |patch: &LayerPatch| LayerFile {
            patch: patch.clone(),
            patterns: PatternBank::default(),
            sequence: None,
        };
        Self {
            schema_version: PATCH_SCHEMA_VERSION,
            mode: patch.mode,
            split_point: patch.split_point,
            layers: PatchFileLayers {
                a: layer(&patch.layer_a),
                b: layer(&patch.layer_b),
            },
        }
    }
}

#[cfg(feature = "serde")]
impl PatchFile {
    /// Converts a supported, valid file envelope into the engine patch model,
    /// without its patterns.
    pub fn into_patch(self) -> Option<Patch> {
        self.into_program().map(|program| program.patch)
    }

    /// As [`Self::into_patch`], with the patterns.
    pub fn into_program(self) -> Option<Program> {
        if self.split_point > MAX_SPLIT_POINT {
            return None;
        }
        let (patch_a, layer_a) = self.layers.a.into_parts();
        let (patch_b, layer_b) = self.layers.b.into_parts();
        let mut patch = Patch::new(patch_a, patch_b, self.mode, self.split_point);
        match self.schema_version {
            1 => migrate_shape_mod_v1_to_v2(&mut patch),
            PATCH_SCHEMA_VERSION | PATTERNS_SCHEMA_VERSION => {}
            _ => return None,
        }
        // A file is outside input: JSON can hold any number, and one too large
        // for `f32` arrives as infinity.
        patch.validate();
        let mut patterns = ProgramPatterns { layer_a, layer_b };
        patterns.validate();
        Some(Program { patch, patterns })
    }
}

#[cfg(feature = "serde")]
fn migrate_shape_mod_v1_to_v2(patch: &mut Patch) {
    const SCALE: f32 = 99.0 / 100.0;
    patch.layer_a.osc1.shape_mod *= SCALE;
    patch.layer_a.osc2.shape_mod *= SCALE;
    patch.layer_b.osc1.shape_mod *= SCALE;
    patch.layer_b.osc2.shape_mod *= SCALE;
}

impl Patch {
    pub fn new(layer_a: LayerPatch, layer_b: LayerPatch, mode: LayerMode, split_point: u8) -> Self {
        Self {
            layer_a,
            layer_b,
            mode,
            split_point: clamp_split_point(split_point),
        }
    }

    pub fn layer(&self, layer: LayerId) -> &LayerPatch {
        match layer {
            LayerId::A => &self.layer_a,
            LayerId::B => &self.layer_b,
        }
    }

    pub fn layer_mut(&mut self, layer: LayerId) -> &mut LayerPatch {
        match layer {
            LayerId::A => &mut self.layer_a,
            LayerId::B => &mut self.layer_b,
        }
    }

    pub fn set_split_point(&mut self, split_point: u8) {
        self.split_point = clamp_split_point(split_point);
    }

    /// Clamp externally populated fields to the supported patch contract.
    pub fn validate(&mut self) {
        self.set_split_point(self.split_point);
        self.layer_a.validate();
        self.layer_b.validate();
    }
}

impl Default for Patch {
    fn default() -> Self {
        Self::new(
            LayerPatch::default(),
            LayerPatch::default(),
            LayerMode::Normal,
            DEFAULT_SPLIT_POINT,
        )
    }
}

const fn clamp_split_point(split_point: u8) -> u8 {
    if split_point > MAX_SPLIT_POINT {
        MAX_SPLIT_POINT
    } else {
        split_point
    }
}

#[cfg(feature = "serde")]
fn deserialize_split_point<'de, D>(deserializer: D) -> Result<u8, D::Error>
where
    D: Deserializer<'de>,
{
    u8::deserialize(deserializer).map(clamp_split_point)
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "serde")]
    use noctum_core::sequencer::{PatternEdit, RowSettings};

    #[cfg(feature = "serde")]
    use crate::instrument::PolyVelocity;

    use super::*;

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_with_a_sequence_loads_it_as_a_pattern() {
        let mut stored = StoredProgram::default();
        let sequence = stored.sequences.layer_mut(LayerId::B);
        sequence.poly.steps[2].lanes[0].velocity = PolyVelocity::Velocity(90);
        for step in [0, 1] {
            sequence.poly.steps[step].lanes[0].velocity = PolyVelocity::Rest;
        }
        sequence.poly_length = 3;
        let mut file = serde_json::to_value(PatchFile::from(&stored.patch)).unwrap();
        file["layers"]["b"]["sequence"] =
            serde_json::to_value(stored.sequences.layer(LayerId::B)).unwrap();
        file["layers"]["a"]["sequence"] =
            serde_json::to_value(stored.sequences.layer(LayerId::A)).unwrap();
        let text = serde_json::to_string(&file).unwrap();
        let read: PatchFile = serde_json::from_str(&text).unwrap();
        let program = read.into_program().unwrap();
        assert!(program.patterns.layer_a.is_empty());
        assert!(!program.patterns.layer_b.is_empty());
        assert_eq!(program.patterns, stored.into_program().patterns);
    }

    #[test]
    fn default_patch_has_two_default_layers() {
        let patch = Patch::default();

        assert_eq!(patch.mode, LayerMode::Normal);
        assert_eq!(patch.split_point, DEFAULT_SPLIT_POINT);
        assert_eq!(patch.layer(LayerId::A).name, LayerPatch::default().name);
        assert_eq!(patch.layer(LayerId::B).name, LayerPatch::default().name);
    }

    #[test]
    fn split_point_is_clamped_at_model_boundaries() {
        let mut patch = Patch::new(
            LayerPatch::default(),
            LayerPatch::default(),
            LayerMode::Split,
            u8::MAX,
        );
        assert_eq!(patch.split_point, MAX_SPLIT_POINT);

        patch.split_point = u8::MAX;
        patch.validate();
        assert_eq!(patch.split_point, MAX_SPLIT_POINT);
    }

    #[test]
    fn validate_brings_directly_written_fields_back_into_range() {
        let mut patch = Patch::default();
        patch.layer_a.filter.cutoff = f32::INFINITY;
        patch.layer_a.filter.resonance = -3.0;
        patch.layer_a.amplifier.eg_release = f32::NAN;
        patch.layer_b.program_volume = f32::NAN;
        patch.layer_b.mod_matrix.free_slots[0].amount = f32::NAN;
        patch.layer_b.mod_matrix.free_slots[1].amount = 1e9;
        patch.layer_b.mod_matrix.dedicated[0].amount = f32::NEG_INFINITY;

        patch.validate();

        let default = LayerPatch::default();
        assert_eq!(
            patch.layer_a.filter.cutoff,
            crate::instrument::ParamId::Filter(crate::instrument::FilterParam::Cutoff)
                .spec()
                .max
        );
        assert_eq!(patch.layer_a.filter.resonance, 0.0);
        assert_eq!(
            patch.layer_a.amplifier.eg_release,
            default.amplifier.eg_release
        );
        assert_eq!(patch.layer_b.program_volume, default.program_volume);
        assert_eq!(patch.layer_b.mod_matrix.free_slots[0].amount, 0.0);
        assert_eq!(patch.layer_b.mod_matrix.free_slots[1].amount, 1.0);
        assert_eq!(patch.layer_b.mod_matrix.dedicated[0].amount, -1.0);
        let mut record = [0; crate::instrument::PATCH_RECORD_SIZE];
        assert_eq!(
            crate::instrument::PatchRecord::encode(&patch.into(), &mut record),
            Ok(())
        );
    }

    #[test]
    fn validate_leaves_a_valid_patch_unchanged() {
        let mut patch = Patch::default();
        patch.layer_a.set_param(
            crate::instrument::ParamId::Filter(crate::instrument::FilterParam::Cutoff),
            640.0,
        );
        patch.layer_a.set_param(
            crate::instrument::ParamId::Arp(crate::instrument::ArpParam::Range),
            2.0,
        );
        patch.layer_b.set_param(
            crate::instrument::ParamId::Filter(crate::instrument::FilterParam::Poles),
            0.0,
        );
        let mut before = [[0.0; crate::instrument::PARAM_COUNT]; 2];
        patch
            .layer_a
            .for_each_param(|id, value| before[0][id.index()] = value);
        patch
            .layer_b
            .for_each_param(|id, value| before[1][id.index()] = value);

        patch.validate();

        patch
            .layer_a
            .for_each_param(|id, value| assert_eq!(before[0][id.index()], value, "{id:?}"));
        patch
            .layer_b
            .for_each_param(|id, value| assert_eq!(before[1][id.index()], value, "{id:?}"));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn patch_file_with_out_of_range_numbers_loads_as_a_storable_patch() {
        let mut json = serde_json::to_value(PatchFile::from(&Patch::default())).unwrap();
        // Too large for `f32`: serde narrows it to infinity.
        json["layers"]["a"]["filter"]["cutoff"] = serde_json::json!(1e300);
        json["layers"]["b"]["amplifier"]["eg_release"] = serde_json::json!(-1e9);

        let patch = serde_json::from_value::<PatchFile>(json)
            .unwrap()
            .into_patch()
            .unwrap();

        assert_eq!(
            patch.layer_a.filter.cutoff,
            crate::instrument::ParamId::Filter(crate::instrument::FilterParam::Cutoff)
                .spec()
                .max
        );
        assert_eq!(
            patch.layer_b.amplifier.eg_release,
            crate::instrument::ParamId::Env(
                crate::instrument::EnvId::Amp,
                crate::instrument::EnvParam::Release
            )
            .spec()
            .min
        );
        let mut record = [0; crate::instrument::PATCH_RECORD_SIZE];
        assert_eq!(
            crate::instrument::PatchRecord::encode(&patch.into(), &mut record),
            Ok(())
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn patch_serde_round_trip_preserves_both_layers() {
        let mut patch = Patch::default();
        patch.layer_a.name.push_str("Layer A").unwrap();
        patch.layer_b.name.push_str("Layer B").unwrap();
        patch.layer_a.filter.cutoff = 321.0;
        patch.layer_b.filter.cutoff = 4_321.0;
        patch.mode = LayerMode::Stack;
        patch.set_split_point(72);

        let json = serde_json::to_string(&patch).unwrap();
        let decoded: Patch = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded.layer_a.name, patch.layer_a.name);
        assert_eq!(decoded.layer_b.name, patch.layer_b.name);
        assert_eq!(decoded.layer_a.filter.cutoff, patch.layer_a.filter.cutoff);
        assert_eq!(decoded.layer_b.filter.cutoff, patch.layer_b.filter.cutoff);
        assert_eq!(decoded.mode, patch.mode);
        assert_eq!(decoded.split_point, patch.split_point);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_pattern_is_saved_with_its_layer_and_left_out_when_unused() {
        let mut program = Program::default();
        let json = |program: &Program| serde_json::to_string(&PatchFile::from(program)).unwrap();
        assert!(!json(&program).contains("pattern"));
        program
            .patterns
            .layer_b
            .selected_mut()
            .apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            });
        let value: serde_json::Value = serde_json::from_str(&json(&program)).unwrap();
        assert!(value["layers"]["a"].get("patterns").is_none());
        assert!(value["layers"]["b"]["patterns"].is_object());
        assert_eq!(value["schema_version"], PATTERNS_SCHEMA_VERSION);
        let plain = serde_json::to_value(PatchFile::from(&Program::default())).unwrap();
        assert_eq!(plain["schema_version"], PATCH_SCHEMA_VERSION);
        let decoded = serde_json::from_value::<PatchFile>(value).unwrap();
        assert_eq!(decoded.into_program().unwrap().patterns, program.patterns);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_file_holds_the_fields_of_the_patch_unchanged() {
        let mut patch = Patch::default();
        patch.layer_a.filter.cutoff = 1_234.567_8;
        patch.layer_b.osc_mix = 0.1 + 0.2;
        let file = serde_json::to_value(PatchFile::from(&patch)).unwrap();
        assert_eq!(
            file["layers"]["a"],
            serde_json::to_value(&patch.layer_a).unwrap()
        );
        let decoded = serde_json::from_value::<PatchFile>(file).unwrap();
        let decoded = decoded.into_patch().unwrap();
        for (layer, original) in [
            (&decoded.layer_a, &patch.layer_a),
            (&decoded.layer_b, &patch.layer_b),
        ] {
            assert_eq!(
                serde_json::to_string(layer).unwrap(),
                serde_json::to_string(original).unwrap()
            );
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_clamps_an_out_of_range_split_point() {
        let json = serde_json::to_string(&Patch::default())
            .unwrap()
            .replace("\"split_point\":60", "\"split_point\":255");

        let decoded: Patch = serde_json::from_str(&json).unwrap();

        assert_eq!(decoded.split_point, MAX_SPLIT_POINT);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn patch_file_round_trip_preserves_the_versioned_contract() {
        let mut patch = Patch::default();
        patch.layer_a.name.push_str("Layer A").unwrap();
        patch.layer_b.name.push_str("Layer B").unwrap();
        patch.mode = LayerMode::Split;
        patch.set_split_point(48);

        let json = serde_json::to_string(&PatchFile::from(&patch)).unwrap();
        let decoded = serde_json::from_str::<PatchFile>(&json)
            .unwrap()
            .into_patch()
            .unwrap();

        assert_eq!(decoded.layer_a.name, patch.layer_a.name);
        assert_eq!(decoded.layer_b.name, patch.layer_b.name);
        assert_eq!(decoded.mode, patch.mode);
        assert_eq!(decoded.split_point, patch.split_point);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn patch_file_v1_migrates_shape_mod_onto_percent_scale() {
        let mut patch = Patch::default();
        patch.layer_a.osc1.shape_mod = 50.0 / 99.0;
        patch.layer_a.osc2.shape_mod = 1.0;
        let mut file = PatchFile::from(&patch);
        file.schema_version = 1;
        file.layers.a.patch.osc1.shape_mod = 50.0 / 99.0;
        file.layers.a.patch.osc2.shape_mod = 1.0;

        let decoded = file.into_patch().unwrap();
        assert!((decoded.layer_a.osc1.shape_mod - 0.5).abs() < 1.0e-6);
        assert!((decoded.layer_a.osc2.shape_mod - 0.99).abs() < 1.0e-6);
    }
}
