//! A mallet: a mass that hits a surface and is thrown back by it, as a
//! Hertzian contact does with the loss of Hunt and Crossley.
//!
//! The head that is pressed in by `x` pushes back with `k x^p (1 + a x')`. The
//! force of a blow is the excitation. A harder blow is a shorter one, with the
//! duration going as the speed to the power of `-(p - 1) / (p + 1)`, and so it
//! is brighter. A mallet may bounce, and while it is held it may roll.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{WhiteNoise, exciter::REFERENCE_SAMPLE_RATE, linear_ramp::LinearRamp},
    math::{F32, TAU},
};

/// The exponent `p` of the contact is 5/2, that of a head of felt or yarn: a
/// hard sphere has 3/2, and felt stiffens faster. [`push`] computes the power.
const EXPONENT: f32 = 2.5;
/// The loss `a`, for a compression and a speed of 1.
const HYSTERESIS: f32 = 0.3;
/// How long a contact with these two lasts, in units of the compression it
/// would reach without the loss over the speed it starts with.
const CONTACT_LENGTH: f32 = 2.818;
/// `-(p - 1) / (p + 1)`.
const SPEED_EXPONENT: f32 = -(EXPONENT - 1.0) / (EXPONENT + 1.0);
/// Largest step of the integration, in the same units. A short contact takes
/// several steps for a sample, whose force is their mean.
const MAX_STEP: f32 = 0.25;
/// Most steps for a sample.
const MAX_STEPS: u32 = 8;
/// Shorter contacts would be a click of one sample, unlike at another rate.
const MIN_CONTACT_SAMPLES: f32 = 2.5;
/// A bounce below this share of the blow of the key is left out.
const LAST_BOUNCE: f32 = 0.1;
/// How far the blows of a roll stray from their time, as a share of it: a roll
/// that is exact would sound as a note of its own.
const ROLL_JITTER: f32 = 0.15;
/// Time constant in which a blow that another cuts short falls away.
const TAIL_SECONDS: f32 = 0.001;
/// How far the noise of the roughest head moves the force, both ways. Only the
/// step of that from one sample to the next is added, so that the crackle adds
/// up to nothing and every blow pushes the same.
const ROUGH_GAIN: f32 = 3.0;
/// Below this the output is silent, not on its way there for ever.
const FLOOR: f32 = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MalletExciterSettings {
    /// How long a blow at full speed touches.
    pub contact_seconds: f32,
    /// The longest contact of a slower blow.
    pub longest_contact_seconds: f32,
    /// About the peak of a blow at full speed; a slower one is as much lower as
    /// it is slower.
    pub level: f32,
    /// From 0, a smooth head, to 1, one whose contact crackles.
    pub roughness: f32,
    /// Share of its speed that the mallet keeps for a bounce; 0 strikes once.
    pub rebound: f32,
    /// Time in the air after a bounce at full speed; a slower one is shorter.
    pub bounce_seconds: f32,
    /// Blows per second of a roll.
    pub roll_hz: f32,
    /// Speed of the blows of a roll, over that of the key: 0 is no roll. With a
    /// roll, a release ends all blows that are still to come.
    pub roll_speed: f32,
    /// Corner of a highpass that takes the push out of the blows, which a
    /// resonator without fixed ends would add up.
    pub highpass_hz: f32,
}

impl MalletExciterSettings {
    /// How long a blow at `speed`, from 0 to 1, touches.
    pub fn contact_at(&self, speed: f32) -> f32 {
        let longer = F32(speed.clamp(0.01, 1.0))
            .powf(F32(SPEED_EXPONENT))
            .as_f32();
        (self.contact_seconds * longer).min(self.longest_contact_seconds)
    }
}

/// The blow under way.
#[derive(Clone, Copy)]
struct Contact {
    /// How far the head is pressed in, and how fast that grows.
    compression: f32,
    speed: f32,
    step: f32,
    steps: u32,
    level: f32,
}

/// The mallet of one voice.
pub struct MalletExciter {
    sample_rate: f32,
    settings: MalletExciterSettings,
    noise: WhiteNoise<1>,
    noise_gain: f32,
    roughness: LinearRamp,
    highpass: f32,
    contact: Option<Contact>,
    /// Speed of the last blow, over full speed.
    blow: f32,
    /// Velocity of the key.
    velocity: f32,
    held: bool,
    /// Speed of a blow that starts with the next sample, or after `wait`.
    next_blow: Option<f32>,
    wait: u32,
    /// The push of the sample before, without the crackle, and what the head's
    /// noise made of it.
    push: f32,
    crackle: f32,
    /// What is left of a blow that was cut short.
    tail: f32,
    tail_fall: f32,
    /// The highpass's input and output of the sample before.
    force: f32,
    output: f32,
    has_settings: bool,
}

impl MalletExciter {
    /// Seeds the noise for `voice`, so that voices do not sound the same.
    pub fn new_seeded(sample_rate: f32, voice: usize) -> Self {
        let rate_share = sample_rate / REFERENCE_SAMPLE_RATE;
        Self {
            sample_rate,
            settings: MalletExciterSettings {
                contact_seconds: 0.001,
                longest_contact_seconds: 0.001,
                level: 1.0,
                roughness: 0.0,
                rebound: 0.0,
                bounce_seconds: 0.1,
                roll_hz: 10.0,
                roll_speed: 0.0,
                highpass_hz: 20.0,
            },
            noise: WhiteNoise::new_seeded(voice, 3),
            // It spreads up to half the sample rate, and its steps shrink as
            // the rate grows.
            noise_gain: ROUGH_GAIN * rate_share * F32(rate_share).sqrt().as_f32(),
            roughness: LinearRamp::new(0.0),
            highpass: 1.0,
            contact: None,
            blow: 0.0,
            velocity: 0.0,
            held: false,
            next_blow: None,
            wait: 0,
            push: 0.0,
            crackle: 0.0,
            tail: 0.0,
            tail_fall: libm::expf(-1.0 / (TAIL_SECONDS * sample_rate)),
            force: 0.0,
            output: 0.0,
            has_settings: false,
        }
    }

    /// Applies new settings. A blow that is under way goes on as it began; the
    /// roughness moves over `ramp_samples`.
    #[control_rate]
    pub fn set(&mut self, settings: &MalletExciterSettings, ramp_samples: u32) {
        let ramp_samples = if self.has_settings { ramp_samples } else { 0 };
        self.has_settings = true;
        self.settings = *settings;
        self.roughness
            .set_target(settings.roughness.clamp(0.0, 1.0), ramp_samples);
        self.highpass = libm::expf(-TAU * settings.highpass_hz / self.sample_rate);
    }

    /// Strikes a key from the next sample, with the settings as they are then.
    // Out of line: inlined, it would slow a strike of the other engines.
    #[inline(never)]
    pub fn strike(&mut self, velocity: f32) {
        self.hold(velocity);
        // The push of a blow that is cut short falls away.
        if self.contact.take().is_some() {
            self.tail = self.push;
        }
        self.next_blow = Some(self.velocity);
        self.wait = 0;
    }

    /// Takes over a key that is held, without a blow: a roll goes on.
    pub fn hold(&mut self, velocity: f32) {
        self.velocity = velocity.clamp(0.0, 1.0);
        self.held = true;
    }

    /// Ends a roll. The bounces of a mallet that does not roll go on.
    pub fn release(&mut self) {
        self.held = false;
        if self.settings.roll_speed > 0.0 && self.wait > 0 {
            self.wait = 0;
            self.next_blow = None;
        }
    }

    /// Forgets the note before.
    pub fn reset(&mut self) {
        self.contact = None;
        self.next_blow = None;
        self.wait = 0;
        self.held = false;
        self.push = 0.0;
        self.crackle = 0.0;
        self.tail = 0.0;
        self.force = 0.0;
        self.output = 0.0;
    }

    #[audio_rate]
    #[allow(clippy::should_implement_trait, reason = "never ends")]
    pub fn next(&mut self) -> f32 {
        if self.wait > 0 {
            self.wait -= 1;
        }
        if self.wait == 0 {
            if let Some(speed) = self.next_blow.take() {
                self.begin(speed);
            } else if self.contact.is_none() && self.held && self.settings.roll_speed > 0.0 {
                self.roll_on();
            }
        }
        let (mut push_now, mut crackle) = (0.0, 0.0);
        if let Some(mut contact) = self.contact {
            let mut sum = 0.0;
            let mut ended = false;
            for _ in 0..contact.steps {
                let push = push(contact.compression);
                // The contact starts with a compression of 0 and ends there.
                contact.speed -= contact.step
                    * 0.5
                    * (EXPONENT + 1.0)
                    * push
                    * (1.0 + HYSTERESIS * contact.speed);
                contact.compression += contact.step * contact.speed;
                sum += push;
                ended = contact.compression <= 0.0 && contact.speed < 0.0;
                if ended {
                    break;
                }
            }
            push_now = contact.level * sum / contact.steps as f32;
            let rough = self.roughness.next();
            if rough > 0.0 {
                let noise = self.noise_gain * self.noise.render_audio().lane(0);
                crackle = rough * noise * push_now;
            }
            if ended {
                self.contact = None;
                self.plan();
            } else {
                self.contact = Some(contact);
            }
        }
        self.tail *= self.tail_fall;
        self.push = push_now + self.tail;
        let force = self.push + crackle - self.crackle;
        self.crackle = crackle;
        let output = self.highpass * (self.output + force - self.force);
        self.force = force;
        self.output = if output.abs() < FLOOR { 0.0 } else { output };
        self.output
    }

    #[control_rate]
    fn begin(&mut self, speed: f32) {
        self.blow = speed;
        let seconds = self
            .settings
            .contact_at(speed)
            .max(MIN_CONTACT_SAMPLES / self.sample_rate);
        let step = CONTACT_LENGTH / (seconds * self.sample_rate);
        let steps = ((step / MAX_STEP) as u32 + 1).min(MAX_STEPS);
        self.contact = Some(Contact {
            compression: 0.0,
            speed: 1.0,
            step: step / steps as f32,
            steps,
            level: speed * self.settings.level,
        });
    }

    /// What comes after the blow that just ended: a bounce, the next blow of a
    /// roll, or nothing.
    #[control_rate]
    fn plan(&mut self) {
        let settings = self.settings;
        let rolls = settings.roll_speed > 0.0;
        if rolls && !self.held {
            return;
        }
        let bounce = settings.rebound * self.blow;
        let roll = settings.roll_speed * self.velocity;
        if bounce > roll && bounce >= LAST_BOUNCE * self.velocity {
            self.next_blow = Some(bounce);
            self.wait = self.samples(settings.bounce_seconds * bounce);
        } else if rolls {
            self.roll_on();
        }
    }

    fn roll_on(&mut self) {
        let stray = 1.0 + ROLL_JITTER * self.noise.render_audio().lane(0);
        self.next_blow = Some(self.settings.roll_speed * self.velocity);
        self.wait = self.samples(stray / self.settings.roll_hz.max(0.1));
    }

    fn samples(&self, seconds: f32) -> u32 {
        ((seconds * self.sample_rate) as u32).max(1)
    }
}

/// `compression` to the power of [`EXPONENT`], while the head touches.
#[inline]
fn push(compression: f32) -> f32 {
    let compression = compression.max(0.0);
    compression * compression * F32(compression).sqrt().as_f32()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::*;

    /// A smooth mallet that strikes once, and whose push is left in.
    const SETTINGS: MalletExciterSettings = MalletExciterSettings {
        contact_seconds: 0.001,
        longest_contact_seconds: 0.01,
        level: 1.0,
        roughness: 0.0,
        rebound: 0.0,
        bounce_seconds: 0.05,
        roll_hz: 10.0,
        roll_speed: 0.0,
        highpass_hz: 0.0,
    };

    #[test]
    fn a_blow_lasts_as_long_as_asked_and_longer_when_slower_at_every_sample_rate() {
        for sample_rate in [44_100.0, 48_000.0, 96_000.0] {
            let [hard, soft] = [1.0, 0.25].map(|velocity| {
                let samples = play(sample_rate, &SETTINGS, velocity, 0.1);
                samples.iter().filter(|s| **s > 1e-4).count() as f32 / sample_rate
            });
            assert!((hard / 0.001 - 1.0).abs() < 0.08, "{sample_rate}: {hard}");
            // 4 to the power of 3/7.
            assert!(
                (soft / hard - 1.81).abs() < 0.1,
                "{sample_rate}: {soft} {hard}"
            );
        }
    }

    /// The area of a blow, its push, must not depend on the sample rate.
    #[test]
    fn a_blow_pushes_the_same_at_every_sample_rate() {
        for contact_seconds in [0.0001, 0.001, 0.008] {
            let [reference, others @ ..] = [48_000.0, 44_100.0, 96_000.0].map(|rate| {
                let settings = MalletExciterSettings {
                    contact_seconds,
                    ..SETTINGS
                };
                play(rate, &settings, 1.0, 0.1).iter().sum::<f32>() / rate
            });
            for push in others {
                assert!(
                    (push / reference - 1.0).abs() < 0.05,
                    "{contact_seconds}: {push} {reference}"
                );
            }
        }
    }

    #[test]
    fn it_bounces_less_each_time_and_rolls_only_while_held() {
        let blows = |settings: &MalletExciterSettings, releases: bool| {
            let mut mallet = MalletExciter::new_seeded(48_000.0, 0);
            mallet.set(settings, 0);
            mallet.strike(1.0);
            let mut peaks: Vec<f32> = Vec::new();
            let (mut peak, mut before) = (0.0_f32, 0.0_f32);
            for index in 0..96_000 {
                if releases && index == 48_000 {
                    mallet.release();
                }
                let sample = mallet.next();
                peak = peak.max(sample);
                if sample <= 1e-4 && before > 1e-4 {
                    peaks.push(peak);
                    peak = 0.0;
                }
                before = sample;
            }
            peaks
        };

        assert_eq!(blows(&SETTINGS, false).len(), 1);
        let bouncing = MalletExciterSettings {
            rebound: 0.6,
            ..SETTINGS
        };
        let bounces = blows(&bouncing, false);
        assert!((4..8).contains(&bounces.len()), "{bounces:?}");
        assert!(bounces.is_sorted_by(|a, b| a > b), "{bounces:?}");
        let rolling = MalletExciterSettings {
            roll_speed: 0.5,
            ..SETTINGS
        };
        let held = blows(&rolling, false).len();
        assert!((19..23).contains(&held), "{held}");
        let released = blows(&rolling, true).len();
        assert!((9..13).contains(&released), "{released}");
    }

    #[test]
    fn a_blow_that_cuts_another_short_does_not_step_the_output() {
        let mut mallet = MalletExciter::new_seeded(48_000.0, 0);
        let settings = MalletExciterSettings {
            contact_seconds: 0.004,
            ..SETTINGS
        };
        mallet.set(&settings, 0);
        mallet.strike(1.0);
        let mut before = 0.0;
        for index in 0..1_000 {
            if index == 96 {
                mallet.strike(1.0);
            }
            let sample = mallet.next();
            assert!(
                (sample - before).abs() < 0.03,
                "{index}: {before} to {sample}"
            );
            before = sample;
        }
    }

    #[test]
    fn a_rough_head_crackles() {
        let roughness = [0.0, 1.0].map(|roughness| {
            let settings = MalletExciterSettings {
                roughness,
                contact_seconds: 0.004,
                ..SETTINGS
            };
            play(48_000.0, &settings, 1.0, 0.01)
                .windows(3)
                .map(|s| (s[0] - 2.0 * s[1] + s[2]).abs())
                .sum::<f32>()
        });
        assert!(roughness[1] > 20.0 * roughness[0], "{roughness:?}");
    }

    /// A short blow has too few samples for its noise to even out, and a
    /// crackle that moved the push would make one strike loud and the next faint.
    #[test]
    fn every_blow_of_a_rough_head_pushes_the_same() {
        let settings = MalletExciterSettings {
            contact_seconds: 0.000_15,
            ..SETTINGS
        };
        let smooth: f32 = play(48_000.0, &settings, 1.0, 0.01).iter().sum();
        let rough = MalletExciterSettings {
            roughness: 1.0,
            ..settings
        };
        let mut mallet = MalletExciter::new_seeded(48_000.0, 0);
        mallet.set(&rough, 0);
        for strike in 0..100 {
            mallet.strike(1.0);
            let push: f32 = (0..480).map(|_| mallet.next()).sum();
            assert!(
                (push / smooth - 1.0).abs() < 0.001,
                "{strike}: {push} {smooth}"
            );
        }
    }

    fn play(
        sample_rate: f32,
        settings: &MalletExciterSettings,
        velocity: f32,
        seconds: f32,
    ) -> Vec<f32> {
        let mut mallet = MalletExciter::new_seeded(sample_rate, 0);
        mallet.set(settings, 0);
        mallet.strike(velocity);
        (0..(seconds * sample_rate) as usize)
            .map(|_| mallet.next())
            .collect()
    }
}
