//! Talos's programs in the Noctum preset format: one layer, with each voice's
//! sound apart from its mix, so that a sound can also stand alone. A value's
//! place is that of its parameter in [`SOUND`], [`MIX`] or [`KitParam::ALL`];
//! a new parameter goes at the end of its list.

// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

#[cfg(feature = "json")]
pub mod json;

use noctum_core::sequencer::PatternBank;
use noctum_protocol::format::{
    Common, Decoder, Error, Header, Layer, Omissions, Sink, Sound, Talos, TalosSound, TalosVoice,
    Target, Writer, instrument,
};

use crate::{
    kit::{Kit, VOICES},
    param::{KitParam, ParamId, VoiceParam},
    program::{Program, free_from_keys},
};

/// The version of the parameters and what their values mean.
pub const REVISION: u32 = 1;

/// The name of a program, which Talos does not keep in it.
pub type Name = heapless::String<32>;

/// What makes a voice's sound.
pub const SOUND: [VoiceParam; 8] = [
    VoiceParam::Model,
    VoiceParam::Tune,
    VoiceParam::Decay,
    VoiceParam::Color,
    VoiceParam::Shape,
    VoiceParam::Own1,
    VoiceParam::Own2,
    VoiceParam::Drive,
];

/// How a voice is mixed and played.
pub const MIX: [VoiceParam; 7] = [
    VoiceParam::Level,
    VoiceParam::Pan,
    VoiceParam::Choke,
    VoiceParam::Note,
    VoiceParam::Mute,
    VoiceParam::Delay,
    VoiceParam::Reverb,
];

const _: () = assert!(SOUND.len() + MIX.len() == VoiceParam::ALL.len());

/// Writes `program` under `name` to `sink`.
pub fn write(program: &Program, name: &str, sink: &mut impl Sink) -> Result<(), Error> {
    let mut header = Header::default();
    header.r#instrument = instrument::TALOS;
    header.r#revision = REVISION;
    for char in name.chars() {
        if header.r#name.push(char).is_err() {
            break;
        }
    }
    let mut writer = Writer::new(sink, &header)?;

    let mut common = Common::default();
    common.r#enabled = true;
    common.r#key_high = 127;
    common.r#volume = 1.0;

    let mut talos = Talos::default();
    for voice in 0..VOICES as u8 {
        let value = |param| program.kit.param(ParamId::Voice(voice, param));
        let mut sound = TalosSound::default();
        for param in SOUND {
            sound.r#values.push(value(param)).map_err(|_| Error::Full)?;
        }
        let mut message = TalosVoice::default();
        message.set_sound(sound);
        for param in MIX {
            message.r#mix.push(value(param)).map_err(|_| Error::Full)?;
        }
        talos.r#voices.push(message).map_err(|_| Error::Full)?;
    }
    for param in KitParam::ALL {
        let value = program.kit.param(ParamId::Kit(param));
        talos.r#kit.push(value).map_err(|_| Error::Full)?;
    }

    let mut layer = Layer::default();
    layer.set_common(common);
    layer.r#sound = Some(Sound::Talos(talos));
    writer.layer(&mut layer, &program.patterns)?;
    writer.finish()
}

/// Reads a program and its name.
pub fn read(bytes: &[u8]) -> Result<(Program, Name, Omissions), Error> {
    let mut reader = Reader::default();
    let mut decoder = Decoder::new();
    decoder.push(bytes, &mut reader)?;
    let omissions = decoder.finish()?;
    let kit = reader.kit.ok_or(Error::Damaged)?;
    let mut patterns = reader.patterns;
    patterns.validate();
    free_from_keys(&mut patterns);
    Ok((Program { kit, patterns }, reader.name, omissions))
}

#[derive(Default)]
struct Reader {
    name: Name,
    kit: Option<Kit>,
    patterns: PatternBank,
}

impl Target for Reader {
    fn header(&mut self, header: &Header) -> Result<(), Error> {
        if header.r#instrument != instrument::TALOS {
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
        if self.kit.is_some() {
            return Ok(false);
        }
        let Some(Sound::Talos(talos)) = &message.r#sound else {
            return Err(Error::Instrument);
        };
        let common = message.common().ok_or(Error::Damaged)?;
        // What the engine cannot do.
        omissions.settings |= !common.r#enabled
            || !common.r#name.is_empty()
            || (common.r#key_low, common.r#key_high) != (0, 127)
            || common.r#channel != 0
            || common.r#voices != 0
            || common.r#volume != 1.0
            || common.r#pan != 0.0
            || common.r#transpose != 0
            || message.mpe().is_some()
            || !message.r#assets.is_empty()
            || talos.r#voices.len() > VOICES
            || talos.r#kit.len() > KitParam::ALL.len();

        let mut kit = Kit::default();
        for (voice, given) in (0..VOICES as u8).zip(&talos.r#voices) {
            let sound = given.sound().map_or(&[][..], |sound| &sound.r#values);
            omissions.settings |= sound.len() > SOUND.len() || given.r#mix.len() > MIX.len();
            // The model first: its knobs are what the others replace.
            for (param, &value) in SOUND
                .into_iter()
                .zip(sound)
                .chain(MIX.into_iter().zip(&given.r#mix))
            {
                set(&mut kit, ParamId::Voice(voice, param), value, omissions);
                if param == VoiceParam::Model {
                    let settings = &mut kit.voices[usize::from(voice)];
                    settings.knobs = settings.model.default_knobs();
                }
            }
        }
        for (param, &value) in KitParam::ALL.into_iter().zip(&talos.r#kit) {
            set(&mut kit, ParamId::Kit(param), value, omissions);
        }
        self.kit = Some(kit);
        Ok(true)
    }

    fn patterns(&mut self, index: usize) -> Option<&mut PatternBank> {
        (index == 0).then_some(&mut self.patterns)
    }
}

/// A value out of range would play as another one.
fn set(kit: &mut Kit, id: ParamId, value: f32, omissions: &mut Omissions) {
    omissions.settings |= id.spec().clamp(value) != value;
    kit.set_param(id, value);
}
