//! A kit: what each voice plays, and how it is mixed.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use noctum_core::tempo::{DEFAULT_TEMPO_BPM, DelaySync};

use crate::{
    model::{Knobs, Model},
    param::{KitParam, ParamId, VoiceParam},
};

pub const VOICES: usize = 8;
/// Choke groups are numbered from 1 to this.
pub const CHOKE_GROUPS: u8 = 4;
/// The notes below this change the pattern, so no voice has one.
pub const FIRST_VOICE_NOTE: u8 = 16;

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kit {
    /// Tempo of the patterns in beats per minute, unless they follow MIDI clock.
    pub bpm: f32,
    /// Saturation of all voices together, from 0, none, to 1.
    pub drive: f32,
    /// How loud it is with its effects, from 0 to 1.
    pub level: f32,
    /// How much the drums move each other, from 0, not at all, to 1.
    #[cfg_attr(feature = "serde", serde(default))]
    pub coupling: f32,
    pub delay: DelaySettings,
    pub reverb: ReverbSettings,
    pub voices: [VoiceSettings; VOICES],
}

impl Default for Kit {
    fn default() -> Self {
        let voice = |model: Model, level, pan| VoiceSettings {
            level,
            pan,
            ..VoiceSettings::new(model)
        };
        let hat = |decay, note| {
            let hat = voice(Model::Hat, 0.26, -0.3);
            VoiceSettings {
                knobs: Knobs { decay, ..hat.knobs },
                choke: 1,
                note,
                ..hat
            }
        };
        Self {
            bpm: DEFAULT_TEMPO_BPM,
            drive: 0.0,
            level: 1.0,
            coupling: 0.0,
            delay: DelaySettings::DEFAULT,
            reverb: ReverbSettings::DEFAULT,
            voices: [
                voice(Model::Kick, 0.95, 0.0),
                voice(Model::Snare, 0.81, -0.05),
                voice(Model::Clap, 0.45, 0.1),
                hat(0.22, 42),
                hat(0.68, 46),
                voice(Model::Skin, 0.5, 0.35),
                voice(Model::Plate, 0.25, 0.5),
                voice(Model::Drops, 0.4, -0.5),
            ],
        }
    }
}

impl Kit {
    pub fn param(&self, id: ParamId) -> f32 {
        match id {
            ParamId::Voice(voice, param) => self
                .voices
                .get(usize::from(voice))
                .map_or(0.0, |voice| voice.param(param)),
            ParamId::Kit(param) => match param {
                KitParam::Bpm => self.bpm,
                KitParam::Drive => self.drive,
                KitParam::Level => self.level,
                KitParam::DelayTime => self.delay.time,
                KitParam::DelaySync => self.delay.sync as u8 as f32,
                KitParam::DelayFeedback => self.delay.feedback,
                KitParam::DelayTone => self.delay.tone,
                KitParam::ReverbDecay => self.reverb.decay,
                KitParam::ReverbTone => self.reverb.tone,
                KitParam::Coupling => self.coupling,
            },
        }
    }

    /// Sets a parameter within its range; NaN changes nothing. Another model sets its
    /// own knobs too: see [`VoiceSettings::change_model`].
    pub fn set_param(&mut self, id: ParamId, value: f32) {
        if value.is_nan() {
            return;
        }
        let value = id.spec().clamp(value);
        match id {
            ParamId::Voice(voice, param) => {
                if let Some(voice) = self.voices.get_mut(usize::from(voice)) {
                    voice.set_in_range(param, value);
                }
            }
            ParamId::Kit(param) => match param {
                KitParam::Bpm => self.bpm = value,
                KitParam::Drive => self.drive = value,
                KitParam::Level => self.level = value,
                KitParam::DelayTime => self.delay.time = value,
                KitParam::DelaySync => self.delay.sync = DelaySync::ALL[value as usize],
                KitParam::DelayFeedback => self.delay.feedback = value,
                KitParam::DelayTone => self.delay.tone = value,
                KitParam::ReverbDecay => self.reverb.decay = value,
                KitParam::ReverbTone => self.reverb.tone = value,
                KitParam::Coupling => self.coupling = value,
            },
        }
    }

    /// With every value in range, for a kit from outside. A NaN becomes the default of
    /// its model.
    #[must_use]
    pub fn validated(&self) -> Self {
        let mut kit = Self::default();
        for (voice, given) in kit.voices.iter_mut().zip(&self.voices) {
            *voice = VoiceSettings::new(given.model);
        }
        ParamId::all().for_each(|id| kit.set_param(id, self.param(id)));
        kit
    }
}

/// The delay that the voices send to: mono, with darkening repeats.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelaySettings {
    /// From 20 ms to 2 s by equal ratios.
    pub time: f32,
    /// A note value takes the place of `time`.
    pub sync: DelaySync,
    pub feedback: f32,
    pub tone: f32,
}

impl DelaySettings {
    pub const DEFAULT: Self = Self {
        time: 0.6,
        sync: DelaySync::EighthDotted,
        feedback: 0.4,
        tone: 0.6,
    };
}

/// The reverb that the voices send to.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbSettings {
    pub decay: f32,
    pub tone: f32,
}

impl ReverbSettings {
    pub const DEFAULT: Self = Self {
        decay: 0.4,
        tone: 0.56,
    };
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceSettings {
    pub model: Model,
    pub knobs: Knobs,
    /// From 0 to 1, where a hard hit reaches about full scale.
    pub level: f32,
    /// From -1, left, to 1, right.
    pub pan: f32,
    /// Saturation, from 0, none, to 1.
    pub drive: f32,
    /// A hit silences the other voices of its group. 0 is in none.
    pub choke: u8,
    /// The MIDI note that plays it, from [`FIRST_VOICE_NOTE`]. Voices with the same one
    /// play together.
    pub note: u8,
    /// Takes no hits. What sounds rings on.
    pub mute: bool,
    /// How much of it goes to the delay and to the reverb, from 0 to 1.
    pub delay: f32,
    pub reverb: f32,
}

impl VoiceSettings {
    /// `model` at its default knobs, in the middle.
    pub const fn new(model: Model) -> Self {
        Self {
            model,
            knobs: model.default_knobs(),
            level: 0.6,
            pan: 0.0,
            drive: 0.0,
            choke: 0,
            note: model.default_note(),
            mute: false,
            delay: 0.0,
            reverb: 0.0,
        }
    }

    /// Plays another model. The knobs that all models share stay, and its own ones go
    /// to their defaults.
    pub fn change_model(&mut self, model: Model) {
        if model != self.model {
            self.model = model;
            self.knobs.own = model.default_knobs().own;
        }
    }

    pub(crate) fn param(&self, param: VoiceParam) -> f32 {
        match param {
            VoiceParam::Model => self.model as u8 as f32,
            VoiceParam::Tune => self.knobs.tune,
            VoiceParam::Decay => self.knobs.decay,
            VoiceParam::Color => self.knobs.color,
            VoiceParam::Shape => self.knobs.shape,
            VoiceParam::Own1 => self.knobs.own[0],
            VoiceParam::Own2 => self.knobs.own[1],
            VoiceParam::Level => self.level,
            VoiceParam::Pan => self.pan,
            VoiceParam::Drive => self.drive,
            VoiceParam::Choke => f32::from(self.choke),
            VoiceParam::Note => f32::from(self.note),
            VoiceParam::Mute => f32::from(u8::from(self.mute)),
            VoiceParam::Delay => self.delay,
            VoiceParam::Reverb => self.reverb,
        }
    }

    /// `value` is one that the parameter can have.
    pub(crate) fn set_in_range(&mut self, param: VoiceParam, value: f32) {
        match param {
            VoiceParam::Model => self.change_model(Model::ALL[value as usize]),
            VoiceParam::Tune => self.knobs.tune = value,
            VoiceParam::Decay => self.knobs.decay = value,
            VoiceParam::Color => self.knobs.color = value,
            VoiceParam::Shape => self.knobs.shape = value,
            VoiceParam::Own1 => self.knobs.own[0] = value,
            VoiceParam::Own2 => self.knobs.own[1] = value,
            VoiceParam::Level => self.level = value,
            VoiceParam::Pan => self.pan = value,
            VoiceParam::Drive => self.drive = value,
            VoiceParam::Choke => self.choke = value as u8,
            VoiceParam::Note => self.note = libm::roundf(value) as u8,
            VoiceParam::Mute => self.mute = value != 0.0,
            VoiceParam::Delay => self.delay = value,
            VoiceParam::Reverb => self.reverb = value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_of_model_keeps_the_shared_knobs() {
        let mut voice = VoiceSettings::new(Model::Kick);
        voice.knobs = Knobs::new(0.1, 0.2, 0.3, 0.4, [0.5, 0.6]);
        voice.change_model(Model::Kick);
        assert_eq!(voice.knobs.own, [0.5, 0.6]);
        voice.change_model(Model::Bar);
        let own = Model::Bar.default_knobs().own;
        assert_eq!(voice.knobs, Knobs::new(0.1, 0.2, 0.3, 0.4, own));
    }

    #[test]
    fn every_parameter_is_set_and_read_back() {
        for id in ParamId::all() {
            let spec = id.spec();
            for value in [spec.min, spec.max] {
                let mut kit = Kit::default();
                kit.set_param(id, value);
                assert_eq!(kit.param(id), value, "{}", spec.key);
                kit.set_param(id, f32::NAN);
                assert_eq!(kit.param(id), value, "{}", spec.key);
                let others = ParamId::all().filter(|other| *other != id);
                let changed =
                    others.filter(|&other| kit.param(other) != Kit::default().param(other));
                let is_model = matches!(id, ParamId::Voice(_, VoiceParam::Model));
                assert!(
                    changed.count() <= if is_model { 2 } else { 0 },
                    "{}",
                    spec.key
                );
            }
        }
    }

    #[test]
    fn a_kit_from_outside_comes_into_range() {
        assert_eq!(Kit::default().validated(), Kit::default());
        let mut kit = Kit {
            bpm: f32::INFINITY,
            ..Kit::default()
        };
        kit.voices[2].level = f32::NAN;
        kit.voices[3].note = 3;
        kit.voices[4].choke = 200;
        let kit = kit.validated();
        assert_eq!(kit.bpm, 250.0);
        assert_eq!(kit.voices[2].level, 0.6);
        assert_eq!(kit.voices[3].note, FIRST_VOICE_NOTE);
        assert_eq!(kit.voices[4].choke, CHOKE_GROUPS);
    }
}
