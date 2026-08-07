//! Shared Rev2 patch JSON schema for synth-tools binaries.

use serde::Serialize;
use synth_core::{LayerMode, LayerPatch, Patch};

pub const PATCH_SCHEMA_VERSION: u8 = 1;

#[derive(Serialize)]
pub struct PatchLayersFile {
    pub a: LayerPatch,
    pub b: LayerPatch,
}

#[derive(Serialize)]
pub struct PatchFile {
    pub schema_version: u8,
    pub mode: LayerMode,
    pub split_point: u8,
    pub layers: PatchLayersFile,
}

impl From<&Patch> for PatchFile {
    fn from(patch: &Patch) -> Self {
        Self {
            schema_version: PATCH_SCHEMA_VERSION,
            mode: patch.mode,
            split_point: patch.split_point,
            layers: PatchLayersFile {
                a: patch.layer_a.clone(),
                b: patch.layer_b.clone(),
            },
        }
    }
}

pub fn to_pretty_json(patch: &Patch) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&PatchFile::from(patch))
}
