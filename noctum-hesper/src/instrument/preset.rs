//! Hesper's programs in the Noctum preset format.
//!
//! The two layers become two layers of the format, with key ranges in place of
//! the keyboard mode: Normal plays only the first, Stack both over all keys and
//! Split each its side of the split point. The program's name is that of the
//! first layer.

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

#[cfg(feature = "json")]
pub mod json;

use noctum_core::sequencer::PatternBank;
use noctum_protocol::format::{
    Common, Decoder, Error, Header, Hesper, Layer, Mod, Omissions, Sink, Sound, Target, Writer,
    instrument,
};

use crate::instrument::{
    ChordMemory, LayerId, LayerMode, LayerPatch, ModDestination, ModSource, PARAM_POSITIONS, Patch,
    ProgramPatterns, patch::PatchName, program::DEFAULT_SPLIT_POINT,
};

/// The version of [`PARAM_POSITIONS`] and what its values mean.
pub const REVISION: u32 = 1;

const LAYERS: [LayerId; 2] = [LayerId::A, LayerId::B];
const ALL_KEYS: (u32, u32) = (0, 127);
/// A range without keys, for a split at the lowest one.
const NO_KEYS: (u32, u32) = (1, 0);

/// Writes `patch` and `patterns` to `sink`.
pub fn write(patch: &Patch, patterns: &ProgramPatterns, sink: &mut impl Sink) -> Result<(), Error> {
    let mut header = Header::default();
    header.r#instrument = instrument::HESPER;
    header.r#revision = REVISION;
    header
        .r#name
        .push_str(&patch.layer_a.name)
        .map_err(|_| Error::Full)?;
    let mut writer = Writer::new(sink, &header)?;
    for id in LAYERS {
        writer.layer(&mut layer_message(patch, id)?, patterns.layer(id))?;
    }
    writer.finish()
}

/// Reads a program into `patch` and `patterns`, which hold no program after an
/// error.
pub fn read(
    bytes: &[u8],
    patch: &mut Patch,
    patterns: &mut ProgramPatterns,
) -> Result<Omissions, Error> {
    *patch = Patch::default();
    patterns.layer_a.clear();
    patterns.layer_b.clear();
    let mut program = Program {
        patch,
        patterns,
        keys: [None; 2],
        split_point: None,
    };
    let mut decoder = Decoder::new();
    decoder.push(bytes, &mut program)?;
    let mut omissions = decoder.finish()?;
    set_mode(
        program.patch,
        program.keys,
        program.split_point,
        &mut omissions,
    )?;
    Ok(omissions)
}

fn layer_message(patch: &Patch, id: LayerId) -> Result<Layer, Error> {
    let layer = patch.layer(id);
    let second = id == LayerId::B;
    let split = u32::from(patch.split_point);
    let (enabled, (low, high)) = keys_of(patch, id);

    let mut common = Common::default();
    common
        .r#name
        .push_str(&layer.name)
        .map_err(|_| Error::Full)?;
    common.r#enabled = enabled;
    common.r#key_low = low;
    common.r#key_high = high;
    common.r#volume = layer.program_volume;
    common.r#pan = layer.pan;
    common.r#transpose = layer.transpose.into();

    let mut sound = Hesper::default();
    for param in PARAM_POSITIONS {
        sound.r#values.push(0.0).map_err(|_| Error::Full)?;
        let value = sound.r#values.last_mut().ok_or(Error::Full)?;
        layer.for_each_param(|id, now| {
            if id == param {
                *value = now;
            }
        });
    }
    for route in changed_routes(layer) {
        sound
            .r#mods
            .push(message_of(route))
            .map_err(|_| Error::Full)?;
    }
    for &interval in layer.unison_chord.intervals() {
        sound
            .r#chord
            .push(interval.into())
            .map_err(|_| Error::Full)?;
    }
    if !second && keeps_split_point(patch) {
        sound.set_split_point(split);
    }

    let mut message = Layer::default();
    message.set_common(common);
    message.r#sound = Some(Sound::Hesper(sound));
    Ok(message)
}

/// Whether a layer plays, and on which keys, in the program's keyboard mode.
fn keys_of(patch: &Patch, id: LayerId) -> (bool, (u32, u32)) {
    let second = id == LayerId::B;
    let split = u32::from(patch.split_point);
    match patch.mode {
        LayerMode::Normal => (!second, ALL_KEYS),
        LayerMode::Stack => (true, ALL_KEYS),
        LayerMode::Split if second => (true, (split, 127)),
        LayerMode::Split if split == 0 => (true, NO_KEYS),
        LayerMode::Split => (true, (0, split - 1)),
    }
}

/// Whether the split point has to be written down: the key ranges do not hold
/// it outside Split mode.
fn keeps_split_point(patch: &Patch) -> bool {
    patch.mode != LayerMode::Split && patch.split_point != DEFAULT_SPLIT_POINT
}

/// The routes of the matrix that are not as in the init patch: the free ones,
/// then those of the dedicated sources.
fn changed_routes(layer: &LayerPatch) -> impl Iterator<Item = Route> {
    let init = LayerPatch::default().mod_matrix;
    let matrix = &layer.mod_matrix;
    let free = matrix
        .free_slots
        .iter()
        .zip(init.free_slots)
        .map(|(now, init)| {
            let changed = (now.enabled, now.source, now.destination, now.amount)
                != (init.enabled, init.source, init.destination, init.amount);
            changed.then_some((now.enabled, now.source, now.destination, now.amount))
        });
    let dedicated = matrix
        .dedicated
        .iter()
        .zip(init.dedicated)
        .map(|(now, init)| {
            let changed = (now.enabled, now.destination, now.amount)
                != (init.enabled, init.destination, init.amount);
            changed.then_some((now.enabled, ModSource::Off, now.destination, now.amount))
        });
    free.chain(dedicated)
        .enumerate()
        .filter_map(|(slot, route)| {
            route.map(|(enabled, source, destination, amount)| Route {
                slot: slot as u32,
                enabled,
                source,
                destination,
                amount,
            })
        })
}

/// A route of the matrix: a free slot, or one of the dedicated sources after
/// them, whose source is fixed.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "json", derive(serde::Serialize, serde::Deserialize))]
pub struct Route {
    pub slot: u32,
    pub enabled: bool,
    pub source: ModSource,
    pub destination: ModDestination,
    pub amount: f32,
}

fn message_of(route: Route) -> Mod {
    let mut message = Mod::default();
    message.r#slot = route.slot;
    message.r#enabled = route.enabled;
    message.r#source = route.source.index() as u32;
    message.r#destination = route.destination.index() as u32;
    message.r#amount = route.amount;
    message
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

fn read_route(route: &Mod, layer: &mut LayerPatch, omissions: &mut Omissions) -> Result<(), Error> {
    let source = *ModSource::ALL
        .get(route.r#source as usize)
        .ok_or(Error::Unsupported)?;
    let destination = *ModDestination::ALL
        .get(route.r#destination as usize)
        .ok_or(Error::Unsupported)?;
    let route = Route {
        slot: route.r#slot,
        enabled: route.r#enabled,
        source,
        destination,
        amount: route.r#amount,
    };
    set_route(route, layer, omissions);
    Ok(())
}

fn set_route(route: Route, layer: &mut LayerPatch, omissions: &mut Omissions) {
    let amount = finite(route.amount).clamp(-1.0, 1.0);
    let matrix = &mut layer.mod_matrix;
    let slot = route.slot as usize;
    let free = matrix.free_slots.len();
    if let Some(into) = matrix.free_slots.get_mut(slot) {
        into.enabled = route.enabled;
        into.source = route.source;
        into.destination = route.destination;
        into.amount = amount;
    } else if let Some(into) = matrix.dedicated.get_mut(slot - free) {
        into.enabled = route.enabled;
        into.destination = route.destination;
        into.amount = amount;
    } else {
        omissions.settings = true;
    }
}

/// The keyboard mode that the key ranges of the layers come nearest to.
/// `keys` is whether each layer is on, and its lowest and highest key.
fn set_mode(
    patch: &mut Patch,
    keys: [Option<(bool, u32, u32)>; 2],
    split_point: Option<u32>,
    omissions: &mut Omissions,
) -> Result<(), Error> {
    let key = |key: u32| u8::try_from(key).map_err(|_| Error::Damaged);
    if let Some(split) = split_point {
        patch.set_split_point(key(split)?);
    }
    let [first, second] = keys;
    let (enabled, low, high) = first.ok_or(Error::Damaged)?;
    omissions.settings |= !enabled;
    let Some((true, second_low, second_high)) = second else {
        patch.mode = LayerMode::Normal;
        omissions.settings |= (low, high) != ALL_KEYS;
        return Ok(());
    };
    if (low, high) == ALL_KEYS && (second_low, second_high) == ALL_KEYS {
        patch.mode = LayerMode::Stack;
        return Ok(());
    }
    patch.mode = LayerMode::Split;
    patch.set_split_point(key(second_low)?);
    let below = match second_low {
        0 => NO_KEYS,
        split => (0, split - 1),
    };
    omissions.settings |=
        (low, high) != below || second_high != 127 || u32::from(patch.split_point) != second_low;
    Ok(())
}

struct Program<'a> {
    patch: &'a mut Patch,
    patterns: &'a mut ProgramPatterns,
    /// Whether each layer is on, and its keys.
    keys: [Option<(bool, u32, u32)>; 2],
    split_point: Option<u32>,
}

impl Target for Program<'_> {
    fn header(&mut self, header: &Header) -> Result<(), Error> {
        if header.r#instrument != instrument::HESPER {
            return Err(Error::Instrument);
        }
        if header.r#revision > REVISION {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    fn layer(
        &mut self,
        index: usize,
        message: &Layer,
        omissions: &mut Omissions,
    ) -> Result<bool, Error> {
        let Some(&id) = LAYERS.get(index) else {
            return Ok(false);
        };
        let Some(Sound::Hesper(sound)) = &message.r#sound else {
            return Err(Error::Instrument);
        };
        let common = message.common().ok_or(Error::Damaged)?;
        let layer = self.patch.layer_mut(id);
        let mut values = PARAM_POSITIONS.iter().zip(&sound.r#values);
        for (&param, &value) in &mut values {
            layer.set_param(param, value);
        }
        let volume =
            crate::instrument::ParamId::Layer(crate::instrument::LayerParam::ProgramVolume);
        layer.set_param(volume, common.r#volume);
        layer.pan = finite(common.r#pan).clamp(-1.0, 1.0);
        layer.transpose = i8::try_from(common.r#transpose).map_err(|_| Error::Damaged)?;
        for route in &sound.r#mods {
            read_route(route, layer, omissions)?;
        }
        let mut chord = [0; 16];
        let count = sound.r#chord.len().min(chord.len());
        for (to, &from) in chord.iter_mut().zip(&sound.r#chord) {
            *to = u8::try_from(from).map_err(|_| Error::Damaged)?;
        }
        layer.unison_chord = ChordMemory::from_intervals(&chord[..count]);
        layer.name = PatchName::new();
        for char in common.r#name.chars() {
            omissions.settings |= layer.name.push(char).is_err();
        }
        // What the engine cannot do yet.
        omissions.settings |= sound.r#values.len() > PARAM_POSITIONS.len()
            || common.r#channel != 0
            || common.r#voices != 0
            || message.mpe().is_some()
            || !message.r#assets.is_empty();
        self.keys[index] = Some((common.r#enabled, common.r#key_low, common.r#key_high));
        if index == 0 {
            self.split_point = sound.split_point().copied();
        }
        Ok(true)
    }

    fn patterns(&mut self, index: usize) -> Option<&mut PatternBank> {
        let &id = LAYERS.get(index)?;
        Some(self.patterns.layer_mut(id))
    }
}
