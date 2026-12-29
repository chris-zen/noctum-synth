//! Talos's programs in the JSON form of the preset format.

use alloc::{borrow::ToOwned, string::ToString};

use noctum_protocol::{
    format::{Error, Omissions},
    json::{Document, Layer, Value},
};

use crate::{
    kit::Kit,
    param::{ParamId, VoiceParam},
    preset::{Name, REVISION},
    program::{Program, free_from_keys},
};

/// The name of the instrument in a file.
const INSTRUMENT: &str = "talos";

/// A Talos program as a file holds it: one layer with the whole kit.
pub type File = Document<()>;

pub fn to_file(program: &Program, name: &str) -> File {
    let mut file = File::new(INSTRUMENT, REVISION);
    file.name = name.to_owned();
    file.layers.push(Layer {
        params: ParamId::all()
            .map(|id| {
                let spec = id.spec();
                let value = Value::of(spec, program.kit.param(id));
                (spec.key.to_string(), value)
            })
            .collect(),
        patterns: program.patterns.clone(),
        ..Layer::default()
    });
    file
}

/// The program in a file and its name, with what it holds that this build
/// cannot play.
pub fn from_file(file: File) -> Result<(Program, Name, Omissions), Error> {
    file.check(INSTRUMENT, REVISION)?;
    let mut omissions = Omissions::default();
    let mut name = Name::new();
    for char in file.name.chars() {
        omissions.settings |= name.push(char).is_err();
    }
    omissions.settings |= !file.global.is_empty();
    omissions.layers = file.layers.len() > 1;
    let layer = file.layers.into_iter().next().ok_or(Error::Damaged)?;

    let mut kit = Kit::default();
    let mut known = 0;
    // A voice's model comes first in the order of the parameters.
    for id in ParamId::all() {
        let spec = id.spec();
        let Some(value) = layer.params.get(spec.key) else {
            continue;
        };
        known += 1;
        match value
            .number(spec)
            .filter(|&value| spec.clamp(value) == value)
        {
            Some(value) => {
                kit.set_param(id, value);
                if let ParamId::Voice(voice, VoiceParam::Model) = id {
                    let settings = &mut kit.voices[usize::from(voice)];
                    settings.knobs = settings.model.default_knobs();
                }
            }
            None => omissions.settings = true,
        }
    }
    // What the engine cannot do.
    omissions.settings |= layer.params.len() > known
        || !layer.enabled
        || !layer.name.is_empty()
        || layer.keys != [0, 127]
        || layer.channel != 0
        || layer.voices != 0
        || layer.volume != 1.0
        || layer.pan != 0.0
        || layer.transpose != 0
        || !layer.mods.is_empty()
        || !layer.chord.is_empty();
    let mut patterns = layer.patterns;
    patterns.validate();
    free_from_keys(&mut patterns);
    Ok((Program { kit, patterns }, name, omissions))
}
