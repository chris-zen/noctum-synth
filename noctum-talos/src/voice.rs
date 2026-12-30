//! One voice: the drum that it plays, its drive, its level and its place.

use noctum_core::dsp::drum::{Bell, Clap, DrumBody, Hat, Kick, ParticleCloud, Snare, Tom};
use noctum_placement::{audio_rate, control_rate};

use crate::{
    kit::VoiceSettings,
    laws::{Drum, Hit},
    model::{Knobs, Model, Style},
};

/// How fast a sound that another replaces fades, and one that is choked.
const REST_SECONDS: f32 = 0.002;
const CHOKE_SECONDS: f32 = 0.006;
/// How fast the level and the place follow their knobs while a drum sounds.
const MIX_SECONDS: f32 = 0.003;
const FLOOR: f32 = 1e-5;
/// Drive at its most makes a soft sound this much louder, less one.
const DRIVE_GAIN: f32 = 8.0;

/// What a frame of the voices adds up in.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Mix {
    pub sides: [f32; 2],
    pub delay: f32,
    pub reverb: f32,
}

pub(crate) struct Voice {
    sample_rate: f32,
    settings: VoiceSettings,
    /// What the last hit played.
    playing: Model,
    one_shot: Option<OneShot>,
    body: DrumBody,
    cloud: ParticleCloud,
    gain: f32,
    /// Of a one-shot that is choked, from 1.
    choke: Option<f32>,
    choke_fall: f32,
    /// A choke laid a hand on the body.
    damped: bool,
    /// What a sound that was replaced left, on its way to 0.
    rest: [f32; 2],
    rest_fall: f32,
    last: [f32; 2],
    /// Left and right, and drive.
    mix: [f32; 5],
    mix_target: [f32; 5],
    mix_share: f32,
    /// Counts the hits, so that no two have the same noise.
    seed: u64,
    /// The body was struck, and keeps the shape of that blow.
    struck: bool,
    /// What a body that was not struck is shaped by, for coupling.
    shaped: Option<(Model, Knobs)>,
}

impl Voice {
    pub fn new(sample_rate: f32, index: usize, settings: VoiceSettings) -> Self {
        let fall = |seconds: f32| libm::expf(-1.0 / (seconds * sample_rate));
        let seed = (index as u64) << 32;
        let mix = mix_of(&settings);
        Self {
            sample_rate,
            playing: settings.model,
            settings,
            one_shot: None,
            body: DrumBody::new(sample_rate),
            cloud: ParticleCloud::new(sample_rate, seed),
            gain: 0.0,
            choke: None,
            choke_fall: fall(CHOKE_SECONDS),
            damped: false,
            rest: [0.0; 2],
            rest_fall: fall(REST_SECONDS),
            last: [0.0; 2],
            mix,
            mix_target: mix,
            mix_share: 1.0 - fall(MIX_SECONDS),
            seed,
            struck: false,
            shaped: None,
        }
    }

    pub fn settings(&self) -> &VoiceSettings {
        &self.settings
    }

    #[cfg(test)]
    pub fn hit_count(&self) -> u64 {
        self.seed & 0xffff_ffff
    }

    /// The knobs and the model wait for the next hit.
    pub fn set(&mut self, settings: &VoiceSettings) {
        self.settings = *settings;
        self.mix_target = mix_of(settings);
    }

    #[control_rate]
    pub fn hit(&mut self, velocity: f32, semitones: f32) {
        let VoiceSettings { model, knobs, .. } = self.settings;
        if self.is_over() {
            self.mix = self.mix_target;
        }
        let hit = Hit::new(model, knobs, velocity, semitones);
        // Bodies and clouds go on under a new hit of their own. All else is replaced.
        let style = model.style();
        if style != self.playing.style() || style == Style::Analog {
            self.replace();
        }
        self.playing = model;
        self.damped = false;
        self.gain = hit.gain;
        self.seed += 1;
        let (rate, seed) = (self.sample_rate, self.seed);
        self.one_shot = match hit.drum {
            Drum::Kick(settings) => Some(OneShot::Kick(Kick::new(settings, rate, seed))),
            Drum::Snare(settings) => Some(OneShot::Snare(Snare::new(settings, rate, seed))),
            Drum::Clap(settings) => Some(OneShot::Clap(Clap::new(settings, rate, seed))),
            Drum::Hat(settings) => Some(OneShot::Hat(Hat::new(settings, rate, seed))),
            Drum::Tom(settings) => Some(OneShot::Tom(Tom::new(settings, rate, seed))),
            Drum::Bell(settings) => Some(OneShot::Bell(Bell::new(settings, rate))),
            Drum::Body { settings, speed } => {
                self.body.strike(&settings, speed);
                self.struck = true;
                None
            }
            Drum::Cloud(mut settings) => {
                // In the particles, as a cloud that still sounds had another velocity.
                settings.level *= hit.gain;
                self.gain = 1.0;
                self.cloud.hit(&settings);
                None
            }
        };
    }

    /// Moves a body that rings to another pitch, without a blow. Any other drum is hit.
    #[control_rate]
    pub fn slide(&mut self, velocity: f32, semitones: f32) {
        let VoiceSettings { model, knobs, .. } = self.settings;
        let rings = !self.damped && !self.body.is_over();
        if model != self.playing || !rings {
            self.hit(velocity, semitones);
        } else if let Drum::Body { settings, .. } = Hit::new(model, knobs, velocity, semitones).drum
        {
            self.body.retune(&settings);
        }
    }

    /// Ends it at once, with a click.
    pub fn stop(&mut self) {
        self.replace();
        self.rest = [0.0; 2];
        self.last = [0.0; 2];
    }

    /// Ends it as another voice of its choke group does: a hand on a body, and a fast
    /// fade of the rest.
    pub fn choke(&mut self) {
        match self.playing.style() {
            Style::Analog => {
                if self.one_shot.is_some() && self.choke.is_none() {
                    self.choke = Some(1.0);
                }
            }
            Style::Modal => {
                self.damped = true;
                self.body.damp();
            }
            Style::Particle => self.cloud.cut(CHOKE_SECONDS),
        }
    }

    pub fn is_over(&self) -> bool {
        self.one_shot.is_none()
            && self.body.is_over()
            && self.cloud.is_over()
            && self.rest == [0.0; 2]
    }

    /// Gets a body that was not struck yet ready for coupling to move it.
    #[control_rate]
    pub fn shape_for_coupling(&mut self) {
        let VoiceSettings { model, knobs, .. } = self.settings;
        if self.struck || model.style() != Style::Modal || self.shaped == Some((model, knobs)) {
            return;
        }
        if self.playing.style() != Style::Modal {
            if !self.is_over() {
                return;
            }
            self.playing = model;
        }
        let hit = Hit::new(model, knobs, 1.0, 0.0);
        if let Drum::Body { settings, .. } = hit.drum {
            self.body.prepare(&settings);
            self.gain = hit.gain;
            self.mix = self.mix_target;
            self.shaped = Some((model, knobs));
        }
    }

    /// The body that coupling moves, if the voice plays one.
    pub fn coupled_body(&mut self) -> Option<&mut DrumBody> {
        let coupled = self.playing.style() == Style::Modal && !self.settings.mute;
        coupled.then_some(&mut self.body)
    }

    /// Adds the next sample to `output`.
    #[audio_rate]
    pub fn add_next(&mut self, output: &mut Mix) {
        let mut sample = match self.playing.style() {
            Style::Analog => [self.next_of_one_shot(); 2],
            Style::Modal => [self.body.next_sample(); 2],
            Style::Particle => self.cloud.next_sample().into(),
        };
        for (sample, rest) in sample.iter_mut().zip(&mut self.rest) {
            *sample = *sample * self.gain + *rest;
            *rest *= self.rest_fall;
            if rest.abs() < FLOOR {
                *rest = 0.0;
            }
        }
        self.last = sample;
        for (value, target) in self.mix.iter_mut().zip(self.mix_target) {
            *value += self.mix_share * (target - *value);
        }
        let [left, right, drive, delay, reverb] = self.mix;
        let left = left * saturate(sample[0], drive);
        let right = right * saturate(sample[1], drive);
        output.sides[0] += left;
        output.sides[1] += right;
        let middle = 0.5 * (left + right);
        output.delay += delay * middle;
        output.reverb += reverb * middle;
    }

    fn next_of_one_shot(&mut self) -> f32 {
        let Some(drum) = &mut self.one_shot else {
            return 0.0;
        };
        let mut sample = drum.next_sample();
        let mut is_over = drum.is_over();
        if let Some(gain) = &mut self.choke {
            sample *= *gain;
            *gain *= self.choke_fall;
            is_over |= *gain < FLOOR;
        }
        if is_over {
            self.one_shot = None;
            self.choke = None;
        }
        sample
    }

    /// Stops what sounds, and has it fade from where it is.
    fn replace(&mut self) {
        self.rest = self.last;
        self.one_shot = None;
        self.choke = None;
        self.body.stop();
        self.cloud.stop();
    }
}

enum OneShot {
    Kick(Kick),
    Snare(Snare),
    Clap(Clap),
    Hat(Hat),
    Tom(Tom),
    Bell(Bell),
}

impl OneShot {
    #[inline]
    fn next_sample(&mut self) -> f32 {
        match self {
            Self::Kick(drum) => drum.next_sample(),
            Self::Snare(drum) => drum.next_sample(),
            Self::Clap(drum) => drum.next_sample(),
            Self::Hat(drum) => drum.next_sample(),
            Self::Tom(drum) => drum.next_sample(),
            Self::Bell(drum) => drum.next_sample(),
        }
    }

    fn is_over(&self) -> bool {
        match self {
            Self::Kick(drum) => drum.is_over(),
            Self::Snare(drum) => drum.is_over(),
            Self::Clap(drum) => drum.is_over(),
            Self::Hat(drum) => drum.is_over(),
            Self::Tom(drum) => drum.is_over(),
            Self::Bell(drum) => drum.is_over(),
        }
    }
}

/// The gains of the left and the right, whose power stays the same, and the drive.
/// Left, right, drive, and the sends to the delay and the reverb.
fn mix_of(settings: &VoiceSettings) -> [f32; 5] {
    let level = settings.level.clamp(0.0, 1.0);
    let pan = settings.pan.clamp(-1.0, 1.0);
    [
        level * libm::sqrtf(1.0 - pan),
        level * libm::sqrtf(1.0 + pan),
        settings.drive.clamp(0.0, 1.0),
        settings.delay.clamp(0.0, 1.0),
        settings.reverb.clamp(0.0, 1.0),
    ]
}

/// Leaves full scale where it is and brings what is below up to it.
#[inline]
fn saturate(sample: f32, drive: f32) -> f32 {
    let gain = DRIVE_GAIN * drive;
    sample * (1.0 + gain) / (1.0 + gain * sample.abs())
}

/// The same for both sides at once, so that the louder one does not pull the drums over.
#[inline]
pub(crate) fn saturate_sides(sides: [f32; 2], drive: f32) -> [f32; 2] {
    // Many drums at once are loud already, so it sets in slowly.
    let gain = DRIVE_GAIN * drive * drive;
    let loudest = sides[0].abs().max(sides[1].abs());
    let gain = (1.0 + gain) / (1.0 + gain * loudest);
    sides.map(|side| side * gain)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use crate::{model::Knobs, sound::FACTORY_SOUNDS};

    use super::*;

    const RATE: f32 = 48_000.0;

    #[test]
    fn hard_hits_of_the_factory_sounds_are_about_as_loud() {
        for sound in &FACTORY_SOUNDS {
            let mut voice = voice(sound.model, sound.knobs, RATE);
            voice.hit(1.0, 0.0);
            let peak = peak(&play(&mut voice, 0.5));
            let name = sound.name;
            assert!(
                (0.6..1.6).contains(&peak),
                "{:?} {name}: {peak}",
                sound.model
            );
        }
    }

    #[test]
    fn the_mallet_of_a_bar_does_not_make_it_jump_in_level() {
        for sound in FACTORY_SOUNDS
            .iter()
            .filter(|sound| sound.model == Model::Bar)
        {
            let loudness = |mallet| {
                let knobs = Knobs {
                    own: [sound.knobs.own[0], mallet],
                    ..sound.knobs
                };
                let mut voice = voice(sound.model, knobs, RATE);
                voice.hit(1.0, 0.0);
                let played = play(&mut voice, 0.1);
                let power: f32 = played.iter().map(|sample| sample * sample).sum();
                10.0 * libm::log10f(power)
            };
            let levels: Vec<f32> = (0..=20).map(|step| loudness(step as f32 / 20.0)).collect();
            for pair in levels.windows(2) {
                assert!(
                    (pair[1] - pair[0]).abs() < 3.0,
                    "{}: {levels:?}",
                    sound.name
                );
            }
        }
    }

    #[test]
    fn every_corner_of_the_knobs_sounds_and_ends() {
        for (rate, velocity) in [(44_100.0, 1.0), (96_000.0, 0.1)] {
            for model in Model::ALL {
                for corner in corners() {
                    let mut voice = voice(model, corner, rate);
                    voice.hit(velocity, 0.0);
                    let peak = peak(&play(&mut voice, 0.3));
                    let sounds = 0.02 * velocity..4.0;
                    assert!(
                        sounds.contains(&peak),
                        "{rate}: {model:?} {corner:?}: {peak}"
                    );
                }
            }
        }
    }

    #[test]
    fn all_die_out() {
        for model in Model::ALL {
            for own in [[0.0; 2], [1.0; 2]] {
                let knobs = Knobs {
                    decay: 1.0,
                    own,
                    ..model.default_knobs()
                };
                let mut voice = voice(model, knobs, RATE);
                voice.hit(1.0, 0.0);
                let ends = (0..90).any(|_| {
                    play(&mut voice, 0.2);
                    voice.is_over()
                });
                assert!(ends, "{model:?} {own:?}");
                assert!(peak(&play(&mut voice, 0.01)) < 1e-6, "{model:?}");
            }
        }
    }

    #[test]
    fn a_choke_ends_every_model_soon_and_softly() {
        for model in Model::ALL {
            let mut voice = voice(
                model,
                Knobs {
                    decay: 0.8,
                    ..model.default_knobs()
                },
                RATE,
            );
            voice.hit(1.0, 0.0);
            let before = play(&mut voice, 0.05);
            voice.choke();
            let choked = play(&mut voice, 0.1);
            assert!(
                step(&before[4_700..], &choked) <= largest_step(&before),
                "{model:?}"
            );
            let after = peak(&play(&mut voice, 0.1));
            assert!(after < 0.01, "{model:?}: {after}");
        }
    }

    #[test]
    fn a_choked_voice_plays_its_next_hit_in_full() {
        for model in Model::ALL {
            let mut voice = voice(model, model.default_knobs(), RATE);
            voice.hit(1.0, 0.0);
            let first = peak(&play(&mut voice, 0.05));
            voice.choke();
            play(&mut voice, 0.002);
            voice.hit(1.0, 0.0);
            let second = peak(&play(&mut voice, 0.05));
            assert!(second > 0.5 * first, "{model:?}: {first} {second}");
        }
    }

    #[test]
    fn a_model_replaces_another_without_a_step() {
        for model in Model::ALL {
            let mut voice = voice(
                model,
                Knobs {
                    decay: 0.8,
                    ..model.default_knobs()
                },
                RATE,
            );
            voice.hit(1.0, 0.0);
            let before = play(&mut voice, 0.03);
            // Starts from nothing, so what is left of the other is all there is.
            let mut settings = *voice.settings();
            settings.change_model(if model == Model::Kick {
                Model::Tom
            } else {
                Model::Kick
            });
            voice.set(&settings);
            voice.hit(0.01, 0.0);
            let after = play(&mut voice, 0.01);
            assert!(step(&before, &after) <= largest_step(&before), "{model:?}");
        }
    }

    #[test]
    fn a_slide_moves_a_body_that_rings_and_hits_all_else() {
        for model in Model::ALL {
            let mut voice = voice(model, model.default_knobs(), RATE);
            voice.slide(1.0, 0.0);
            let hit = peak(&play(&mut voice, 0.05));
            assert!(hit > 0.3, "{model:?}: {hit}");
            play(&mut voice, 0.05);
            let before = peak(&play(&mut voice, 0.02));
            voice.slide(1.0, 5.0);
            let after = peak(&play(&mut voice, 0.02));
            if model.style() == Style::Modal {
                assert!(after < 1.5 * before, "{model:?}: {before} {after}");
            } else {
                assert!(after > 0.3, "{model:?}: {after}");
            }
        }
    }

    #[test]
    fn drive_lifts_what_is_soft_and_leaves_full_scale() {
        for sample in [-1.0, 0.0, 1.0] {
            assert_eq!(saturate(sample, 1.0), sample);
        }
        assert_eq!(saturate(0.3, 0.0), 0.3);
        assert!(saturate(0.1, 0.5) > 0.3);
    }

    #[test]
    fn the_sides_have_one_power() {
        let mut settings = VoiceSettings::new(Model::Kick);
        for pan in [-1.0, -0.4, 0.0, 0.7, 1.0] {
            settings.pan = pan;
            let [left, right, ..] = mix_of(&settings);
            let power = left * left + right * right;
            assert!((power - 2.0 * settings.level * settings.level).abs() < 1e-5);
        }
    }

    /// All settings of the knobs at an end each.
    fn corners() -> impl Iterator<Item = Knobs> {
        (0..64).map(|bits| {
            let knob = |bit: u32| ((bits >> bit) & 1) as f32;
            Knobs::new(knob(0), knob(1), knob(2), knob(3), [knob(4), knob(5)])
        })
    }

    fn voice(model: Model, knobs: Knobs, rate: f32) -> Voice {
        let settings = VoiceSettings {
            knobs,
            level: 1.0,
            ..VoiceSettings::new(model)
        };
        Voice::new(rate, 0, settings)
    }

    /// Left and right in turn.
    fn play(voice: &mut Voice, seconds: f32) -> Vec<f32> {
        let mut played = vec![];
        for _ in 0..(seconds * voice.sample_rate) as usize {
            let mut output = Mix::default();
            voice.add_next(&mut output);
            let output = output.sides;
            assert!(output.iter().all(|sample| sample.is_finite()));
            played.extend(output);
        }
        played
    }

    fn peak(samples: &[f32]) -> f32 {
        samples
            .iter()
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    /// From the last sample of one part to the first of the next, on the left.
    fn step(before: &[f32], after: &[f32]) -> f32 {
        (after[0] - before[before.len() - 2]).abs()
    }

    fn largest_step(samples: &[f32]) -> f32 {
        let steps = samples.windows(3).map(|three| (three[2] - three[0]).abs());
        steps.fold(0.0, f32::max)
    }
}
