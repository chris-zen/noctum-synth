//! The JSON form of a program, for hosts with a heap. It says the same as the
//! records, with names in place of positions, so that converting between the two
//! loses nothing.
//!
//! An instrument fills a [`Document`] with its sound. `R` is how it writes one
//! modulation route.

use alloc::{
    borrow::ToOwned,
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};

use noctum_core::{param::ParamKind, param::ParamSpec, sequencer::PatternBank};
use serde::{Deserialize, Serialize};

use crate::format::Error;

pub const FORMAT: &str = "noctum.program";
pub const VERSION: u32 = 1;

/// A program as a file holds it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document<R> {
    format: String,
    version: u32,
    pub instrument: String,
    /// The version of the instrument's parameters and what their values mean.
    pub revision: u32,
    /// Empty if the first layer names the program.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// What the instrument keeps for the program as a whole.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub global: BTreeMap<String, Value>,
    pub layers: Vec<Layer<R>>,
}

impl<R> Document<R> {
    pub fn new(instrument: &str, revision: u32) -> Self {
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            instrument: instrument.to_string(),
            revision,
            name: String::new(),
            author: String::new(),
            comment: String::new(),
            tags: Vec::new(),
            global: BTreeMap::new(),
            layers: Vec::new(),
        }
    }

    /// Whether this is a program of `instrument` that a build which knows its
    /// parameters up to `revision` can read.
    pub fn check(&self, instrument: &str, revision: u32) -> Result<(), Error> {
        if self.format != FORMAT {
            return Err(Error::NotAProgram);
        }
        if self.instrument != instrument {
            return Err(Error::Instrument);
        }
        if self.version > VERSION || self.revision > revision {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}

/// A layer: what every instrument has of one, and then its sound.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    default,
    bound(deserialize = "R: Deserialize<'de>")
)]
pub struct Layer<R> {
    pub name: String,
    pub enabled: bool,
    /// The lowest and the highest key. The first above the second is none.
    pub keys: [u8; 2],
    /// Semitones added to the keys.
    pub transpose: i8,
    /// 0 is any.
    pub channel: u8,
    /// 0 is the instrument's choice.
    pub voices: u8,
    pub volume: f32,
    /// -1 (left) to 1 (right).
    pub pan: f32,
    /// By [`ParamSpec::key`]. One that is missing is as in an untouched sound.
    pub params: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<R>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chord: Vec<u8>,
    #[serde(skip_serializing_if = "PatternBank::is_empty")]
    pub patterns: PatternBank,
}

impl<R> Default for Layer<R> {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            keys: [0, 127],
            transpose: 0,
            channel: 0,
            voices: 0,
            volume: 1.0,
            pan: 0.0,
            params: BTreeMap::new(),
            mods: Vec::new(),
            chord: Vec::new(),
            patterns: PatternBank::default(),
        }
    }
}

/// A value of a parameter: a switch, a number or the name of a choice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Switch(bool),
    Number(f32),
    Choice(String),
}

impl Value {
    /// How `value` is written for the parameter of `spec`. A switch or a choice
    /// that holds something else stays a number.
    pub fn of(spec: &ParamSpec, value: f32) -> Self {
        match spec.kind {
            ParamKind::Toggle if value == 0.0 || value == 1.0 => Self::Switch(value == 1.0),
            ParamKind::Choice { .. } if value >= 0.0 && value as usize as f32 == value => spec
                .choice_label(value as usize)
                .map_or(Self::Number(value), |label| Self::Choice(label.to_owned())),
            _ => Self::Number(value),
        }
    }

    /// The number this stands for, or `None` for a choice that `spec` lacks.
    pub fn number(&self, spec: &ParamSpec) -> Option<f32> {
        match self {
            Self::Switch(on) => Some(if *on { 1.0 } else { 0.0 }),
            Self::Number(value) => value.is_finite().then_some(*value),
            Self::Choice(label) => spec.choice_index(label).map(|index| index as f32),
        }
    }
}
