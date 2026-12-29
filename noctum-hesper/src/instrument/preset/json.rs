//! Hesper's programs in the JSON form of the preset format.

use alloc::{borrow::ToOwned, string::ToString, vec::Vec};

use noctum_protocol::{
    format::{Error, Omissions},
    json::{Document, Layer, Value},
};

use crate::instrument::{
    ChordMemory, LayerId, LayerParam, PARAM_POSITIONS, ParamId, Patch, Program, ProgramPatterns,
    patch::PatchName,
    preset::{
        LAYERS, REVISION, Route, changed_routes, finite, keeps_split_point, keys_of, set_mode,
        set_route,
    },
};

/// The name of the instrument in a file.
const INSTRUMENT: &str = "hesper";
const SPLIT_POINT: &str = "split_point";

/// A Hesper program as a file holds it.
pub type File = Document<Route>;

/// The program has no name of its own: its first layer names it.
pub fn to_file(program: &Program) -> File {
    let mut file = File::new(INSTRUMENT, REVISION);
    if keeps_split_point(&program.patch) {
        file.global.insert(
            SPLIT_POINT.to_owned(),
            Value::Number(program.split_point.into()),
        );
    }
    for id in LAYERS {
        file.layers
            .push(layer_of(&program.patch, &program.patterns, id));
    }
    file
}

fn layer_of(patch: &Patch, patterns: &ProgramPatterns, id: LayerId) -> Layer<Route> {
    let layer = patch.layer(id);
    let (enabled, (low, high)) = keys_of(patch, id);
    let mut values = [0.0; crate::instrument::PARAM_COUNT];
    layer.for_each_param(|param, value| values[param.index()] = value);
    Layer {
        name: layer.name.as_str().to_owned(),
        enabled,
        keys: [low as u8, high as u8],
        transpose: layer.transpose,
        volume: layer.program_volume,
        pan: layer.pan,
        params: PARAM_POSITIONS
            .iter()
            .map(|&param| {
                let spec = param.spec();
                (spec.key.to_string(), Value::of(spec, values[param.index()]))
            })
            .collect(),
        mods: changed_routes(layer).collect(),
        chord: layer.unison_chord.intervals().to_vec(),
        patterns: patterns.layer(id).clone(),
        ..Layer::default()
    }
}

/// The program in a file, with what it holds that this build cannot play.
pub fn from_file(file: File) -> Result<(Program, Omissions), Error> {
    file.check(INSTRUMENT, REVISION)?;
    let mut program = Program::default();
    let mut omissions = Omissions::default();
    let split_point = match file.global.get(SPLIT_POINT) {
        Some(&Value::Number(split)) => Some(split as u32),
        Some(_) => return Err(Error::Damaged),
        None => None,
    };
    omissions.settings |= file.global.keys().any(|key| key != SPLIT_POINT);
    let mut keys = [None; 2];
    omissions.layers = file.layers.len() > LAYERS.len();
    for ((id, keys), layer) in LAYERS.into_iter().zip(&mut keys).zip(file.layers) {
        *keys = Some((layer.enabled, layer.keys[0].into(), layer.keys[1].into()));
        read_layer(layer, &mut program, id, &mut omissions)?;
    }
    set_mode(&mut program.patch, keys, split_point, &mut omissions)?;
    if program.patch.layer_a.name.is_empty() {
        for char in file.name.chars() {
            omissions.settings |= program.patch.layer_a.name.push(char).is_err();
        }
    }
    program.patterns.validate();
    Ok((program, omissions))
}

fn read_layer(
    from: Layer<Route>,
    program: &mut Program,
    id: LayerId,
    omissions: &mut Omissions,
) -> Result<(), Error> {
    let layer = program.patch.layer_mut(id);
    let mut known = 0;
    for param in PARAM_POSITIONS {
        let spec = param.spec();
        let Some(value) = from.params.get(spec.key) else {
            continue;
        };
        known += 1;
        match value.number(spec) {
            Some(value) => layer.set_param(param, value),
            None => omissions.settings = true,
        }
    }
    omissions.settings |= from.params.len() > known || from.channel != 0 || from.voices != 0;
    layer.set_param(ParamId::Layer(LayerParam::ProgramVolume), from.volume);
    layer.pan = finite(from.pan).clamp(-1.0, 1.0);
    layer.transpose = from.transpose;
    for route in from.mods {
        set_route(route, layer, omissions);
    }
    let chord: Vec<u8> = from.chord;
    omissions.settings |= chord.len() > 16;
    layer.unison_chord = ChordMemory::from_intervals(&chord[..chord.len().min(16)]);
    layer.name = PatchName::new();
    for char in from.name.chars() {
        omissions.settings |= layer.name.push(char).is_err();
    }
    *program.patterns.layer_mut(id) = from.patterns;
    Ok(())
}
