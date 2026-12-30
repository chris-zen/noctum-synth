//! What changed between two programs, so that a turned knob is sent as one
//! value and not as the whole program.

use alloc::vec::Vec;

use noctum_core::sequencer::PatternBank;

use crate::format::{Error, Header, Layer, Omissions, Sound, Target, read};

/// Above this many values the whole program is the better way.
const MOST_PARAMS: usize = 16;

/// A value of a layer's sound that changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Param {
    pub layer: u8,
    /// Its place in the instrument's list of the preset format.
    pub position: u32,
    pub value: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Diff {
    Same,
    /// Only these values.
    Params(Vec<Param>),
    /// Something else changed too.
    Program,
}

pub fn diff(old: &[u8], new: &[u8]) -> Diff {
    if old == new {
        return Diff::Same;
    }
    let (Ok(old), Ok(mut new)) = (Program::read(old), Program::read(new)) else {
        return Diff::Program;
    };
    if old.layers.len() != new.layers.len() {
        return Diff::Program;
    }
    let mut params = Vec::new();
    for (layer, (old, new)) in old.layers.iter().zip(&mut new.layers).enumerate() {
        let (Some(old), Some(new)) = (values_of(old), values_of_mut(new)) else {
            continue;
        };
        if old.len() != new.len() {
            return Diff::Program;
        }
        for (position, (&old, new)) in old.iter().zip(new).enumerate() {
            if old.to_bits() != new.to_bits() {
                params.push(Param {
                    layer: layer as u8,
                    position: position as u32,
                    value: *new,
                });
                *new = old;
            }
        }
    }
    // With the values put back, anything that still differs is something else.
    if old != new || params.len() > MOST_PARAMS {
        Diff::Program
    } else if params.is_empty() {
        Diff::Same
    } else {
        Diff::Params(params)
    }
}

fn values_of(layer: &Layer) -> Option<&[f32]> {
    match layer.r#sound.as_ref()? {
        Sound::Hesper(sound) => Some(&sound.r#values),
        Sound::Selkie(sound) => Some(&sound.r#values),
        _ => None,
    }
}

fn values_of_mut(layer: &mut Layer) -> Option<&mut [f32]> {
    match layer.r#sound.as_mut()? {
        Sound::Hesper(sound) => Some(&mut sound.r#values),
        Sound::Selkie(sound) => Some(&mut sound.r#values),
        _ => None,
    }
}

#[derive(PartialEq, Default)]
struct Program {
    header: Header,
    layers: Vec<Layer>,
    banks: Vec<PatternBank>,
}

impl Program {
    fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut program = Self::default();
        read(bytes, &mut program)?;
        Ok(program)
    }
}

impl Target for Program {
    fn header(&mut self, header: &Header) -> Result<(), Error> {
        self.header = header.clone();
        Ok(())
    }

    fn layer(&mut self, _: usize, layer: &Layer, _: &mut Omissions) -> Result<bool, Error> {
        self.layers.push(layer.clone());
        self.banks.push(PatternBank::default());
        Ok(true)
    }

    fn patterns(&mut self, index: usize) -> Option<&mut PatternBank> {
        self.banks.get_mut(index)
    }
}
