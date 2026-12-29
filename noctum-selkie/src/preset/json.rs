//! Selkie's programs in the JSON form of the preset format.

use alloc::{borrow::ToOwned, string::ToString, vec::Vec};

use noctum_protocol::{
    format::{Error, Omissions},
    json::{Document, Layer, Value},
};

use crate::{
    multi::{self, MAX_TIMBRES, Multi},
    param::ParamId,
    patch::Patch,
    preset::{Name, REVISION},
    program::Program,
    zone::Zone,
};

/// The name of the instrument in a file.
const INSTRUMENT: &str = "selkie";

/// A Selkie program as a file holds it. Its routes are among the parameters.
pub type File = Document<()>;

pub fn to_file(setup: &Multi, name: &str) -> File {
    let mut file = File::new(INSTRUMENT, REVISION);
    file.name = name.to_owned();
    for layer in setup.layers() {
        let zone = layer.zone;
        file.layers.push(Layer {
            keys: [zone.low, zone.high],
            transpose: zone.transpose,
            channel: zone.channel,
            volume: zone.level,
            pan: zone.pan,
            params: ParamId::ALL
                .into_iter()
                .map(|id| {
                    let spec = id.spec();
                    let value = Value::of(spec, layer.program.patch.param(id));
                    (spec.key.to_string(), value)
                })
                .collect(),
            patterns: layer.program.patterns.clone(),
            ..Layer::default()
        });
    }
    file
}

/// The program in a file and its name, with what it holds that this build
/// cannot play.
pub fn from_file(file: File) -> Result<(Multi, Name, Omissions), Error> {
    file.check(INSTRUMENT, REVISION)?;
    if file.layers.is_empty() {
        return Err(Error::Damaged);
    }
    let mut omissions = Omissions::default();
    let mut name = Name::new();
    for char in file.name.chars() {
        omissions.settings |= name.push(char).is_err();
    }
    omissions.settings |= !file.global.is_empty();
    omissions.layers = file.layers.len() > MAX_TIMBRES;
    let layers: Vec<_> = file
        .layers
        .into_iter()
        .take(MAX_TIMBRES)
        .map(|layer| read_layer(layer, &mut omissions))
        .collect();
    // A count between those that Selkie has is filled up with init patches.
    omissions.settings |= multi::timbre_count_of(layers.len()) != layers.len();
    Ok((Multi::from_layers(layers), name, omissions))
}

fn read_layer(from: Layer<()>, omissions: &mut Omissions) -> multi::Layer {
    let mut patch = Patch::DEFAULT;
    let mut known = 0;
    for id in ParamId::ALL {
        let spec = id.spec();
        let Some(value) = from.params.get(spec.key) else {
            continue;
        };
        known += 1;
        match value.number(spec) {
            Some(value) => patch.set_param(id, value),
            None => omissions.settings = true,
        }
    }
    let [low, high] = from.keys;
    let zone = Zone {
        low,
        high,
        channel: from.channel,
        level: from.volume,
        pan: from.pan,
        transpose: from.transpose,
    };
    let validated = zone.validated();
    // What the engine cannot do.
    omissions.settings |= from.params.len() > known
        || validated != zone
        || !from.enabled
        || !from.name.is_empty()
        || from.voices != 0
        || !from.mods.is_empty()
        || !from.chord.is_empty();
    let mut patterns = from.patterns;
    patterns.validate();
    multi::Layer {
        program: Program { patch, patterns },
        zone: validated,
    }
}
