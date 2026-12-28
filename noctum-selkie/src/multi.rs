//! Up to four timbres with their zones, as a patch file holds them.

use alloc::{vec, vec::Vec};

use crate::{param::ParamId, patch::Patch, program::Program, zone::Zone};

/// The most timbres a setup has. A build with fewer voices plays the first ones.
pub const MAX_TIMBRES: usize = 4;

/// One timbre: its sound with its patterns, and where it is played.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layer {
    pub program: Program,
    pub zone: Zone,
}

/// 1, 2 or 4 timbres that play together. They share the tempo.
#[derive(Debug, Clone, PartialEq)]
pub struct Multi {
    layers: Vec<Layer>,
}

/// The number of timbres that `count` is taken for: 1, 2 or 4.
pub const fn timbre_count_of(count: usize) -> usize {
    match count {
        0 | 1 => 1,
        2 => 2,
        _ => MAX_TIMBRES,
    }
}

impl Multi {
    /// The layers, padded with the init patch to a count that the engine has.
    pub(crate) fn from_layers(mut layers: Vec<Layer>) -> Self {
        let count = timbre_count_of(layers.len());
        layers.resize_with(count, Layer::default);
        let mut multi = Self { layers };
        multi.share_tempo(0);
        multi
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn count(&self) -> usize {
        self.layers.len()
    }

    /// The timbre `index`, or the last one.
    pub fn layer(&self, index: usize) -> &Layer {
        &self.layers[index.min(self.layers.len() - 1)]
    }

    pub fn layer_mut(&mut self, index: usize) -> &mut Layer {
        let last = self.layers.len() - 1;
        &mut self.layers[index.min(last)]
    }

    /// Has 1, 2 or 4 timbres. New ones get the init patch; those past the count are
    /// dropped.
    pub fn set_count(&mut self, count: usize) {
        self.layers
            .resize_with(timbre_count_of(count), Layer::default);
        self.share_tempo(0);
    }

    /// Sets a parameter of the timbre `index`; the tempo is set in all of them.
    pub fn set_param(&mut self, index: usize, id: ParamId, value: f32) {
        self.layer_mut(index).program.set_param(id, value);
        if id == ParamId::Bpm {
            self.share_tempo(index);
        }
    }

    /// Gives every timbre the tempo of `index`.
    pub fn share_tempo(&mut self, index: usize) {
        let bpm = self.layer(index).program.clock.bpm;
        for layer in &mut self.layers {
            layer.program.patch.clock.bpm = bpm;
        }
    }
}

impl From<Program> for Multi {
    fn from(program: Program) -> Self {
        Self {
            layers: vec![Layer {
                program,
                zone: Zone::DEFAULT,
            }],
        }
    }
}

impl From<Patch> for Multi {
    fn from(patch: Patch) -> Self {
        Program::from(patch).into()
    }
}

impl Default for Multi {
    fn default() -> Self {
        Program::default().into()
    }
}
