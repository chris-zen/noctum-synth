//! The parameters of a kit, described for hosts, and those that patterns can move.

use noctum_core::{
    control::ModDestinationIndex,
    param::{ParamIndex, ParamKind, ParamSpec, ParamTable, ParamUnit},
};

use crate::{
    kit::{CHOKE_GROUPS, FIRST_VOICE_NOTE, VOICES},
    model::Model,
};

/// A parameter of a kit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamId {
    /// One of a voice, which counts from 0.
    Voice(u8, VoiceParam),
    Bpm,
}

impl ParamId {
    const COUNT: usize = VOICES * VoiceParam::ALL.len() + 1;

    /// Every parameter in index order.
    pub fn all() -> impl Iterator<Item = Self> + Clone {
        (0..Self::COUNT as u16).filter_map(|index| Self::from_index(ParamIndex(index)))
    }

    pub fn from_index(index: ParamIndex) -> Option<Self> {
        let position = index.position();
        let (voice, param) = (
            position / VoiceParam::ALL.len(),
            position % VoiceParam::ALL.len(),
        );
        if voice < VOICES {
            Some(Self::Voice(voice as u8, VoiceParam::ALL[param]))
        } else {
            (position == Self::Bpm.index().position()).then_some(Self::Bpm)
        }
    }

    pub const fn index(self) -> ParamIndex {
        let voice_params = VoiceParam::ALL.len() as u16;
        ParamIndex(match self {
            Self::Voice(voice, param) => voice as u16 * voice_params + param as u16,
            Self::Bpm => VOICES as u16 * voice_params,
        })
    }

    pub fn spec(self) -> &'static ParamSpec {
        &SPECS[self.index().position()]
    }
}

impl From<ParamId> for ParamIndex {
    fn from(id: ParamId) -> Self {
        id.index()
    }
}

/// What each voice has. The numbers are part of [`pattern_target_index`], so a new one
/// goes at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceParam {
    Model,
    Tune,
    Decay,
    Color,
    Shape,
    /// The first of [`Model::own_knobs`].
    Own1,
    Own2,
    Level,
    Pan,
    Drive,
    Choke,
    Note,
    Mute,
}

impl VoiceParam {
    pub const ALL: [Self; 13] = [
        Self::Model,
        Self::Tune,
        Self::Decay,
        Self::Color,
        Self::Shape,
        Self::Own1,
        Self::Own2,
        Self::Level,
        Self::Pan,
        Self::Drive,
        Self::Choke,
        Self::Note,
        Self::Mute,
    ];

    const fn is_target(self) -> bool {
        !matches!(self, Self::Model | Self::Choke | Self::Note | Self::Mute)
    }
}

/// Numbers that each voice has for its targets, some for parameters to come.
const TARGETS_PER_VOICE: u8 = 16;

/// The number of a parameter in a row of a pattern and in a file, which never changes,
/// or `None` for one that patterns leave alone. A step at full amount and value moves a
/// parameter from one end to the other.
pub fn pattern_target_index(id: ParamId) -> Option<ModDestinationIndex> {
    match id {
        ParamId::Voice(voice, param) if usize::from(voice) < VOICES && param.is_target() => {
            Some(ModDestinationIndex(voice * TARGETS_PER_VOICE + param as u8))
        }
        _ => None,
    }
}

/// The parameter with that number.
pub fn pattern_target(index: ModDestinationIndex) -> Option<ParamId> {
    let (voice, param) = (index.0 / TARGETS_PER_VOICE, index.0 % TARGETS_PER_VOICE);
    let param = *VoiceParam::ALL.get(usize::from(param))?;
    (usize::from(voice) < VOICES && param.is_target()).then_some(ParamId::Voice(voice, param))
}

/// The parameters of a voice, whose names have its number in them.
macro_rules! voice_specs {
    ($voice:literal, $number:literal) => {{
        const GROUP: &str = concat!("voice_", $number);
        macro_rules! knob {
            ($param:ident, $key:literal, $label:literal, $description:literal) => {
                amount(
                    ParamId::Voice($voice, VoiceParam::$param),
                    concat!("voice_", $number, "_", $key),
                    concat!("Voice ", $number, " ", $label),
                    GROUP,
                    $description,
                )
            };
        }
        [
            ParamSpec {
                kind: ParamKind::Choice {
                    count: Model::ALL.len(),
                    label: |index| Model::ALL[index].label(),
                },
                max: (Model::ALL.len() - 1) as f32,
                ..knob!(Model, "model", "Model", "The drum that the voice plays. Another one keeps Tune, Decay, Color and Shape, and sets the two knobs of its own to its defaults.")
            },
            knob!(Tune, "tune", "Tune", "Pitch or size."),
            knob!(Decay, "decay", "Decay", "How long the drum sounds."),
            knob!(Color, "color", "Color", "From dark to bright."),
            knob!(Shape, "shape", "Shape", "The character of the model. Kick: clean to saturated. Snare: drum to noise. Clap: tight to loose, then to a crowd. Hat: metallic to noise. Tom: round to hollow. Bell: two squares to phase modulation. Skin and Wires: struck in the centre to the edge. Bar: wood to metal to glass. Plate: small and thin to large and heavy. Drops: drips to splash. Bubbles: one to boiling. Grains: fine sand to gravel."),
            knob!(Own1, "own_1", "Own 1", "The first knob of the model's own. Kick: Punch. Snare: Snap. Clap: Hands. Hat: Spread. Tom and Skin: Bend. Bell: Interval. Wires: Wires. Bar: Position. Plate: Bloom. Drops and Grains: Density. Bubbles: Rise."),
            knob!(Own2, "own_2", "Own 2", "The second knob of the model's own. Kick: Click. Snare: Bend. Clap: Tail. Hat: Attack. Tom: Noise. Bell: Strike. Skin and Bar: Mallet. Wires: Tightness, from chains to wires. Plate: Rattle. Drops and Bubbles: Scatter. Grains: Shell."),
            knob!(Level, "level", "Level", "How loud the voice is."),
            ParamSpec {
                kind: ParamKind::Continuous(ParamUnit::Bipolar),
                min: -1.0,
                ..knob!(Pan, "pan", "Pan", "From left to right.")
            },
            knob!(Drive, "drive", "Drive", "Saturation, which brings up what is soft."),
            ParamSpec {
                kind: ParamKind::Choice {
                    count: CHOKE_GROUPS as usize + 1,
                    label: |index| ["Off", "1", "2", "3", "4"][index],
                },
                max: CHOKE_GROUPS as f32,
                ..knob!(Choke, "choke", "Choke", "A hit cuts off the other voices of its group, as a closed hat does an open one.")
            },
            ParamSpec {
                kind: ParamKind::Continuous(ParamUnit::NoteIndex),
                min: FIRST_VOICE_NOTE as f32,
                max: 127.0,
                ..knob!(Note, "note", "Note", "The MIDI note that plays the voice. Notes 0 to 15 change the pattern.")
            },
            ParamSpec {
                kind: ParamKind::Toggle,
                ..knob!(Mute, "mute", "Mute", "Takes no hits. What sounds rings on.")
            },
        ]
    }};
}

/// Every [`ParamId`], described for hosts.
pub static PARAMS: ParamTable = ParamTable::new(&SPECS);

static SPECS: [ParamSpec; ParamId::COUNT] = {
    let voices = [
        voice_specs!(0, "1"),
        voice_specs!(1, "2"),
        voice_specs!(2, "3"),
        voice_specs!(3, "4"),
        voice_specs!(4, "5"),
        voice_specs!(5, "6"),
        voice_specs!(6, "7"),
        voice_specs!(7, "8"),
    ];
    let bpm = ParamSpec {
        kind: ParamKind::Continuous(ParamUnit::Bpm),
        min: 30.0,
        max: 250.0,
        ..amount(
            ParamId::Bpm,
            "bpm",
            "BPM",
            "clock",
            "Tempo of the patterns. While the instrument follows MIDI clock, that sets the tempo.",
        )
    };
    let mut specs = [bpm; ParamId::COUNT];
    let mut index = 0;
    while index + 1 < specs.len() {
        specs[index] = voices[index / VoiceParam::ALL.len()][index % VoiceParam::ALL.len()];
        index += 1;
    }
    specs
};

const fn amount(
    id: ParamId,
    key: &'static str,
    label: &'static str,
    group: &'static str,
    description: &'static str,
) -> ParamSpec {
    ParamSpec {
        index: id.index(),
        key,
        label,
        group,
        kind: ParamKind::Continuous(ParamUnit::Amount),
        min: 0.0,
        max: 1.0,
        description,
        hidden: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keys_and_specs_belong_together() {
        assert_eq!(ParamId::all().count(), PARAMS.specs().len());
        for (index, id) in ParamId::all().enumerate() {
            assert_eq!(id.index().position(), index);
            assert_eq!(id.spec().index, id.index());
            let found = PARAMS.from_key(id.spec().key).unwrap();
            assert_eq!(found.index, id.index(), "two are called {}", found.key);
        }
        assert_eq!(ParamId::from_index(ParamIndex(ParamId::COUNT as u16)), None);
        let level = ParamId::Voice(3, VoiceParam::Level).spec();
        assert_eq!((level.key, level.group), ("voice_4_level", "voice_4"));
    }

    #[test]
    fn targets_keep_their_numbers() {
        let targets = ParamId::all().filter_map(|id| Some((id, pattern_target_index(id)?)));
        assert_eq!(targets.clone().count(), 9 * VOICES);
        for (id, index) in targets {
            assert_eq!(pattern_target(index), Some(id));
        }
        // They are in files.
        let number = |voice, param| pattern_target_index(ParamId::Voice(voice, param));
        assert_eq!(number(0, VoiceParam::Tune), Some(ModDestinationIndex(1)));
        assert_eq!(number(7, VoiceParam::Drive), Some(ModDestinationIndex(121)));
        assert_eq!(number(0, VoiceParam::Model), None);
        for index in [0, 10, 15, 128, 255] {
            assert_eq!(pattern_target(ModDestinationIndex(index)), None, "{index}");
        }
    }
}
