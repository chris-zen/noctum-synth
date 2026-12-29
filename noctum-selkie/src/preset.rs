//! Selkie's programs in the Noctum preset format: one layer a timbre, with its
//! zone. A value's place in the sound is the number of its [`ParamId`].

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

#[cfg(feature = "json")]
pub mod json;

use alloc::vec::Vec;

use noctum_core::sequencer::PatternBank;
use noctum_protocol::format::{
    Common, Decoder, Error, Header, Layer, Omissions, Selkie, Sink, Sound, Target, Writer,
    instrument,
};

use crate::{
    multi::{self, MAX_TIMBRES, Multi},
    param::ParamId,
    patch::Patch,
    program::Program,
    zone::Zone,
};

/// The version of the parameters and what their values mean.
pub const REVISION: u32 = 1;

/// The name of a program, which Selkie does not keep in it.
pub type Name = heapless::String<32>;

/// Writes `setup` under `name` to `sink`.
pub fn write(setup: &Multi, name: &str, sink: &mut impl Sink) -> Result<(), Error> {
    let mut header = Header::default();
    header.r#instrument = instrument::SELKIE;
    header.r#revision = REVISION;
    for char in name.chars() {
        if header.r#name.push(char).is_err() {
            break;
        }
    }
    let mut writer = Writer::new(sink, &header)?;
    for layer in setup.layers() {
        let zone = layer.zone;
        let mut common = Common::default();
        common.r#enabled = true;
        common.r#key_low = zone.low.into();
        common.r#key_high = zone.high.into();
        common.r#channel = zone.channel.into();
        common.r#volume = zone.level;
        common.r#pan = zone.pan;
        common.r#transpose = zone.transpose.into();
        let mut sound = Selkie::default();
        for id in ParamId::ALL {
            sound
                .r#values
                .push(layer.program.patch.param(id))
                .map_err(|_| Error::Full)?;
        }
        let mut message = Layer::default();
        message.set_common(common);
        message.r#sound = Some(Sound::Selkie(sound));
        writer.layer(&mut message, &layer.program.patterns)?;
    }
    writer.finish()
}

/// Reads a program and its name.
pub fn read(bytes: &[u8]) -> Result<(Multi, Name, Omissions), Error> {
    let mut reader = Reader::default();
    let mut decoder = Decoder::new();
    decoder.push(bytes, &mut reader)?;
    let mut omissions = decoder.finish()?;
    if reader.layers.is_empty() {
        return Err(Error::Damaged);
    }
    // A count between those that Selkie has is filled up with init patches.
    omissions.settings |= multi::timbre_count_of(reader.layers.len()) != reader.layers.len();
    Ok((Multi::from_layers(reader.layers), reader.name, omissions))
}

#[derive(Default)]
struct Reader {
    name: Name,
    layers: Vec<multi::Layer>,
}

impl Target for Reader {
    fn header(&mut self, header: &Header) -> Result<(), Error> {
        if header.r#instrument != instrument::SELKIE {
            return Err(Error::Instrument);
        }
        if header.r#revision > REVISION {
            return Err(Error::Unsupported);
        }
        self.name = header.r#name.clone();
        Ok(())
    }

    fn layer(
        &mut self,
        _index: usize,
        message: &Layer,
        omissions: &mut Omissions,
    ) -> Result<bool, Error> {
        if self.layers.len() == MAX_TIMBRES {
            return Ok(false);
        }
        let Some(Sound::Selkie(sound)) = &message.r#sound else {
            return Err(Error::Instrument);
        };
        let common = message.common().ok_or(Error::Damaged)?;
        let mut patch = Patch::DEFAULT;
        for (id, &value) in ParamId::ALL.into_iter().zip(&sound.r#values) {
            patch.set_param(id, value);
        }
        let key = |key: u32| u8::try_from(key).map_err(|_| Error::Damaged);
        let zone = Zone {
            low: key(common.r#key_low)?,
            high: key(common.r#key_high)?,
            channel: key(common.r#channel)?,
            level: common.r#volume,
            pan: common.r#pan,
            transpose: i8::try_from(common.r#transpose).map_err(|_| Error::Damaged)?,
        };
        let validated = zone.validated();
        // What the engine cannot do.
        omissions.settings |= sound.r#values.len() > ParamId::ALL.len()
            || validated != zone
            || !common.r#enabled
            || !common.r#name.is_empty()
            || common.r#voices != 0
            || message.mpe().is_some()
            || !message.r#assets.is_empty();
        self.layers.push(multi::Layer {
            program: Program {
                patch,
                patterns: PatternBank::default(),
            },
            zone: validated,
        });
        Ok(true)
    }

    fn patterns(&mut self, index: usize) -> Option<&mut PatternBank> {
        let layer = self.layers.get_mut(index)?;
        Some(&mut layer.program.patterns)
    }
}
