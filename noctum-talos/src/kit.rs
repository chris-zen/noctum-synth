//! A kit: what each voice plays, and how it is mixed.

use crate::model::{Knobs, Model};

pub const VOICES: usize = 8;
/// Choke groups are numbered from 1 to this.
pub const CHOKE_GROUPS: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kit {
    pub voices: [VoiceSettings; VOICES],
}

impl Default for Kit {
    fn default() -> Self {
        let voice = |model: Model, level, pan| VoiceSettings {
            level,
            pan,
            ..VoiceSettings::new(model)
        };
        let hat = |decay| {
            let hat = voice(Model::Hat, 0.26, -0.3);
            VoiceSettings {
                knobs: Knobs { decay, ..hat.knobs },
                choke: 1,
                ..hat
            }
        };
        Self {
            voices: [
                voice(Model::Kick, 0.95, 0.0),
                voice(Model::Snare, 0.62, -0.05),
                voice(Model::Clap, 0.45, 0.1),
                hat(0.22),
                hat(0.68),
                voice(Model::Skin, 0.5, 0.35),
                voice(Model::Plate, 0.25, 0.5),
                voice(Model::Drops, 0.4, -0.5),
            ],
        }
    }
}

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
}

impl VoiceSettings {
    /// `model` at its default knobs, in the middle.
    pub fn new(model: Model) -> Self {
        Self {
            model,
            knobs: model.default_knobs(),
            level: 0.6,
            pan: 0.0,
            drive: 0.0,
            choke: 0,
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
}
