//! What the knobs and the velocity of a hit mean in hertz and seconds.

use noctum_core::dsp::drum::{
    BellSettings, BodyObject, BodySettings, ClapSettings, CloudSettings, CloudTiming, HatSettings,
    KickSettings, LooseParts, ParticleKind, Shell, SnareSettings, TomSettings,
};

use crate::model::{Knobs, Model};

/// How much darker the softest hit of an analog or particle drum is, in turns of Color.
const VELOCITY_COLOR: f32 = 0.3;
/// The level of those drums is the velocity to this power.
const VELOCITY_EXPONENT: f32 = 1.3;
/// Speed of the hardest blow on a body.
const FULL_SPEED: f32 = 1.1;

/// Wires over skins of a snare with Shape all the way up.
const WIRES_AT_END: f32 = 2.2;

const SHORTEST_DELAY_SECONDS: f32 = 0.02;
pub(crate) const LONGEST_DELAY_SECONDS: f32 = 2.0;

/// A blow of half a sine leaves out a mode whose period is two thirds of the contact,
/// or less by steps; this keeps the lowest one well clear of that.
const LONGEST_CONTACT_PERIODS: f32 = 0.9;
/// How many times longer, in octaves, the softest blow on a bar touches.
const SOFT_HIT_OCTAVES: f32 = 1.5;

/// `seconds`, bent smoothly to stay under the longest contact at `hz`.
fn not_over(seconds: f32, hz: f32) -> f32 {
    let share = seconds * hz / LONGEST_CONTACT_PERIODS;
    seconds / libm::powf(1.0 + share * share * share * share, 0.25)
}

/// What evens out the loudness of the models, and of bars and bells over their Tune.
fn trim_db(model: Model, knobs: Knobs) -> f32 {
    let high = knobs.tune - 0.5;
    match model {
        Model::Kick | Model::Tom => -2.0,
        // Their loudest sounds are at their peak already.
        Model::Snare | Model::Drops => 0.0,
        Model::Grains => 1.0,
        Model::Clap => 2.0,
        Model::Skin | Model::Wires => 3.0,
        // Wood is short, and so quieter than metal and glass.
        Model::Bar => -1.0 + 6.0 * (1.0 - 2.0 * knobs.shape).max(0.0) - 5.0 * high,
        Model::Bell => -6.0 * high,
        Model::Hat | Model::Plate | Model::Bubbles => 0.0,
    }
}

/// A hit, ready to play.
pub(crate) struct Hit {
    pub drum: Drum,
    /// Level that brings a hard hit of the model to about full scale, with the velocity
    /// for all but the bodies, which it strikes harder.
    pub gain: f32,
}

pub(crate) enum Drum {
    Kick(KickSettings),
    Snare(SnareSettings),
    Clap(ClapSettings),
    Hat(HatSettings),
    Tom(TomSettings),
    Bell(BellSettings),
    Body { settings: BodySettings, speed: f32 },
    Cloud(CloudSettings),
}

impl Hit {
    /// `velocity` is from 0 to 1, and `semitones` move the pitch.
    pub fn new(model: Model, knobs: Knobs, velocity: f32, semitones: f32) -> Self {
        let Knobs {
            tune,
            decay,
            color,
            shape,
            own: [first, second],
        } = knobs.bounded();
        let transpose = libm::exp2f(semitones / 12.0);
        let bright = (color + VELOCITY_COLOR * (velocity - 1.0)).clamp(0.0, 1.0);
        let pitch = |low, high| transpose * between(low, high, tune);
        let drum = match model {
            Model::Kick => Drum::Kick(KickSettings {
                frequency_hz: pitch(32.0, 110.0),
                decay_seconds: between(0.05, 0.9, decay),
                drop: first * velocity,
                drive: between(1.0, 9.0, shape),
                click: second * (1.0 + 2.0 * shape * shape),
                click_hz: between(1_200.0, 6_000.0, bright),
                lowpass_hz: between(500.0, 14_000.0, bright),
            }),
            Model::Snare => {
                let [skin_level, wire_level] = snare_levels(shape);
                Drum::Snare(SnareSettings {
                    frequency_hz: pitch(110.0, 330.0),
                    decay_seconds: between(0.05, 0.5, decay),
                    bend: 1.6 * second * velocity,
                    skin_level,
                    wire_level,
                    snap: 1.8 * first,
                    highpass_hz: between(300.0, 2_500.0, bright),
                    lowpass_hz: between(3_500.0, 16_000.0, bright),
                })
            }
            Model::Clap => Drum::Clap(ClapSettings {
                frequency_hz: pitch(650.0, 2_600.0),
                width: between(0.35, 1.0, shape),
                hands: 2 + (6.0 * first) as usize,
                gap_seconds: between(0.006, 0.024, shape),
                looseness: 0.6 * shape,
                crowd: (2.0 * shape - 1.0).max(0.0),
                tail_seconds: between(0.03, 0.6, decay),
                tail: 0.25 + 0.75 * second,
                air: 0.08 + 0.82 * libm::powf(bright, 1.6),
            }),
            Model::Hat => Drum::Hat(HatSettings {
                frequency_hz: pitch(420.0, 1_240.0),
                spread: 0.15 + 1.3 * first,
                noise: shape,
                highpass_hz: between(3_500.0, 9_500.0, bright),
                attack_seconds: 0.03 * second * second,
                decay_seconds: between(0.012, 1.1, decay),
            }),
            Model::Tom => Drum::Tom(TomSettings {
                frequency_hz: pitch(55.0, 320.0),
                decay_seconds: between(0.06, 0.8, decay),
                bend: first * velocity,
                hollowness: 1.2 * shape,
                noise: second,
                lowpass_hz: between(400.0, 9_000.0, bright),
            }),
            Model::Bell => Drum::Bell(BellSettings {
                frequency_hz: pitch(180.0, 1_500.0),
                interval: between(1.15, 2.9, first),
                decay_seconds: between(0.03, 1.4, decay),
                strike: second,
                modulation: shape,
                band_hz: between(700.0, 7_000.0, bright),
                index: between(0.3, 4.0, bright),
            }),
            Model::Skin => {
                let frequency_hz = pitch(50.0, 420.0);
                body(
                    velocity,
                    BodySettings {
                        object: BodyObject::Skin {
                            position: 0.05 + 0.85 * shape,
                        },
                        frequency_hz,
                        ring_seconds: between(0.12, 2.2, decay),
                        damping_hz: frequency_hz * between(0.8, 8.0, color),
                        tilt: 0.15 * (color - 0.5),
                        contact_seconds: not_over(between(0.004_5, 0.000_18, second), frequency_hz),
                        tension: 4.0 * first * first,
                        bloom: 0.0,
                        loose: LooseParts::default(),
                    },
                )
            }
            Model::Wires => {
                let frequency_hz = pitch(110.0, 380.0);
                body(
                    velocity,
                    BodySettings {
                        object: BodyObject::Skin {
                            position: 0.05 + 0.85 * shape,
                        },
                        frequency_hz,
                        ring_seconds: between(0.12, 2.2, decay),
                        damping_hz: frequency_hz * between(0.8, 8.0, color),
                        tilt: 0.15 * (color - 0.5),
                        contact_seconds: between(0.002_5, 0.000_5, color),
                        tension: 0.5,
                        bloom: 0.0,
                        loose: LooseParts {
                            count: (3 + (12.0 * second) as usize).max(10),
                            mass: between(0.05, 0.01, second),
                            return_hz: between(9.0, 60.0, second),
                            gap: between(0.000_01, 0.000_08, second),
                            level: 1.8 * libm::powf(first, 1.6),
                            // Wires lie tight; what hangs loose is a chain.
                            ring: (1.0 - second / 0.6).max(0.0),
                        },
                    },
                )
            }
            Model::Bar => {
                let frequency_hz = pitch(130.0, 1_500.0);
                // Wood to metal, then metal to glass.
                let metal = (2.0 * shape).min(1.0);
                let glass = (2.0 * shape - 1.0).max(0.0);
                body(
                    velocity,
                    BodySettings {
                        object: BodyObject::Bar {
                            position: 0.06 + 0.44 * first,
                            glass,
                        },
                        frequency_hz,
                        ring_seconds: between(0.1, 1.0, decay)
                            * between(1.0, 7.0, metal)
                            * (1.0 - 0.55 * glass),
                        damping_hz: frequency_hz
                            * between(0.7, 20.0, metal)
                            * between(0.4, 2.5, color),
                        tilt: 0.25 * (color - 0.3) + 0.2 * glass,
                        contact_seconds: not_over(
                            between(0.002, 0.000_08, second)
                                * libm::exp2f(SOFT_HIT_OCTAVES * (1.0 - velocity)),
                            frequency_hz,
                        ),
                        tension: 0.0,
                        bloom: 0.0,
                        loose: LooseParts::default(),
                    },
                )
            }
            Model::Plate => {
                let loose = if second > 0.0 {
                    LooseParts {
                        count: 2 + (5.0 * second) as usize,
                        mass: 0.037_5 * (10.0 * second).min(1.0),
                        return_hz: 14.0,
                        gap: 0.000_02,
                        level: 0.72 * second,
                        ring: 0.0,
                    }
                } else {
                    LooseParts::default()
                };
                body(
                    velocity,
                    BodySettings {
                        object: BodyObject::Plate {
                            spacing_hz: between(230.0, 75.0, shape) * pitch(0.8, 1.3),
                        },
                        frequency_hz: between(520.0, 62.0, shape) * pitch(0.6, 1.7),
                        ring_seconds: between(0.08, 7.0, decay),
                        damping_hz: between(1_500.0, 16_000.0, color),
                        tilt: 0.05 + 0.45 * color,
                        contact_seconds: between(0.001_2, 0.000_12, color),
                        tension: 0.0,
                        bloom: 6.0 * first * first,
                        loose,
                    },
                )
            }
            Model::Drops => {
                let count = between(2.0, 150.0, first);
                let lowest_hz = pitch(350.0, 2_600.0);
                let seconds = between(0.004, 0.6, second);
                let ring_seconds = between(0.05, 0.004, shape) * between(0.25, 16.0, decay);
                Drum::Cloud(CloudSettings {
                    kind: ParticleKind::Bubble {
                        rise: 0.05 + 0.35 * (1.0 - shape),
                        first: 0.3,
                        others: 0.8,
                        onset_periods: 0.35,
                    },
                    count: count as u16,
                    timing: CloudTiming::Rush { seconds },
                    lowest_hz,
                    highest_hz: lowest_hz * between(1.5, 9.0, bright),
                    ring_seconds,
                    level: cloud_level(count, ring_seconds, seconds),
                    shell: None,
                })
            }
            Model::Bubbles => {
                // Near one bubble, Scatter brings a few more, so that it has something to spread.
                let company = 3.0 * second * (1.0 - 5.0 * shape).max(0.0);
                let count = 1.0 + company + 44.0 * shape * shape;
                let lowest_hz = pitch(42.0, 420.0);
                let seconds = between(0.02, 0.9, second);
                let ring_seconds = between(0.03, 0.4, decay);
                Drum::Cloud(CloudSettings {
                    kind: ParticleKind::Bubble {
                        rise: 1.1 * first,
                        first: 0.0,
                        others: 0.55,
                        onset_periods: 0.35 * libm::exp2f(-3.0 * (bright - 0.2)),
                    },
                    count: count as u16,
                    timing: CloudTiming::Rush { seconds },
                    lowest_hz,
                    highest_hz: lowest_hz * between(1.5, 12.0, bright),
                    ring_seconds,
                    level: cloud_level(count, ring_seconds, seconds),
                    shell: None,
                })
            }
            Model::Grains => {
                let count = between(12.0, 700.0, first);
                let seconds = 0.5 * between(0.02, 0.9, decay);
                let ring_seconds = between(0.000_6, 0.006, shape);
                let at_once = particles_at_once(count, ring_seconds, seconds);
                let lowest_hz = between(7_000.0, 900.0, shape) * pitch(0.6, 1.6);
                Drum::Cloud(CloudSettings {
                    kind: ParticleKind::Grain,
                    count: count as u16,
                    timing: CloudTiming::Decay { seconds },
                    lowest_hz,
                    highest_hz: lowest_hz * between(1.6, 3.2, bright),
                    ring_seconds,
                    level: 1.1_f32
                        .min(7.2 / libm::sqrtf(count))
                        .min(2.2 / libm::sqrtf(at_once)),
                    shell: Some(Shell {
                        frequency_hz: pitch(260.0, 2_200.0),
                        amount: libm::sqrtf(second),
                    }),
                })
            }
        };
        // What brings a hard hit to about full scale.
        let gain = match drum {
            Drum::Snare(_) => 0.75,
            Drum::Clap(ClapSettings {
                frequency_hz,
                width,
                ..
            }) => 2.1 / libm::sqrtf(0.25 + width * frequency_hz / 1_000.0),
            Drum::Hat(_) => 1.2,
            Drum::Cloud(CloudSettings {
                shell: Some(shell), ..
            }) => 1.0 + 0.8 * shell.amount,
            _ => 1.0,
        };
        let loudness = match drum {
            Drum::Body { .. } => 1.0,
            _ => libm::powf(velocity, VELOCITY_EXPONENT),
        };
        Self {
            drum,
            gain: gain * loudness * libm::powf(10.0, trim_db(model, knobs.bounded()) / 20.0),
        }
    }
}

/// Levels of the skins and the wires of a snare, of the same power at every `shape`.
/// The ear finds the wires louder than the skins, so they come in slowly, and the
/// skins stay to be heard at the end.
fn snare_levels(shape: f32) -> [f32; 2] {
    let (skins, wires) = (3.0 - 2.0 * shape, WIRES_AT_END * shape);
    let scale = 0.8 / libm::hypotf(skins, wires);
    [scale * skins, scale * wires]
}

fn body(velocity: f32, settings: BodySettings) -> Drum {
    Drum::Body {
        settings,
        speed: FULL_SPEED * velocity,
    }
}

/// Speed that the hardest hit of a kick gives the shared mass at full Coupling.
const HARDEST_PUSH: f32 = 16.0;

/// How stiff the springs between the bodies are for the Coupling knob.
pub(crate) fn coupling_springs(coupling: f32) -> f32 {
    0.6 * coupling
}

/// The speed that a hit of a drum without a body gives the shared mass. Only the drums
/// that are low and strong do.
pub(crate) fn coupling_push(model: Model, velocity: f32, coupling: f32) -> f32 {
    let weight = match model {
        Model::Kick => 1.0,
        Model::Tom => 0.75,
        Model::Snare => 0.6,
        _ => 0.0,
    };
    HARDEST_PUSH * weight * velocity * coupling * libm::sqrtf(coupling)
}

// The effects. All knobs are from 0 to 1.

/// The time between echoes without sync.
pub fn delay_time_seconds(time: f32) -> f32 {
    between(SHORTEST_DELAY_SECONDS, LONGEST_DELAY_SECONDS, time)
}

/// The gain of a repeat.
pub(crate) fn delay_feedback(feedback: f32) -> f32 {
    0.9 * feedback
}

/// The corner of the lowpass that each repeat goes through.
pub fn delay_tone_hz(tone: f32) -> f32 {
    between(500.0, 16_000.0, tone)
}

/// The time that the reverb takes to fall by 60 dB.
pub fn reverb_decay_seconds(decay: f32) -> f32 {
    between(0.3, 10.0, decay)
}

/// Where the reverb starts to lose its highs.
pub fn reverb_tone_hz(tone: f32) -> f32 {
    between(1_000.0, 12_000.0, tone)
}

/// The time that a glide of a pattern row takes, for a glide time from 0 to 1.
pub fn glide_seconds(time: f32) -> f32 {
    0.002 * libm::powf(1_000.0, time)
}

/// Level of a cloud: the more sounds at once, the quieter each is.
fn cloud_level(count: f32, ring_seconds: f32, seconds: f32) -> f32 {
    libm::powf(particles_at_once(count, ring_seconds, seconds), -0.45)
}

/// About how many of `count` particles that come within `seconds` ring together, at
/// least one.
fn particles_at_once(count: f32, ring_seconds: f32, seconds: f32) -> f32 {
    (count * ring_seconds / (ring_seconds + seconds)).max(1.0)
}

/// From `low` to `high`, by equal ratios.
fn between(low: f32, high: f32, share: f32) -> f32 {
    low * libm::powf(high / low, share)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_octave_doubles_the_pitch_of_every_model() {
        for model in Model::ALL {
            let pitch =
                |semitones| pitch_of(&Hit::new(model, model.default_knobs(), 1.0, semitones).drum);
            let ratio = pitch(12.0) / pitch(0.0);
            assert!((ratio - 2.0).abs() < 1e-3, "{model:?}: {ratio}");
        }
    }

    #[test]
    fn a_softer_hit_is_quieter_on_every_model() {
        for model in Model::ALL {
            let force = |velocity| {
                let hit = Hit::new(model, model.default_knobs(), velocity, 0.0);
                match hit.drum {
                    Drum::Body { speed, .. } => speed * hit.gain,
                    _ => hit.gain,
                }
            };
            assert!(force(0.5) < 0.6 * force(1.0), "{model:?}");
        }
    }

    #[test]
    fn a_softer_hit_on_a_bar_is_a_softer_mallet() {
        let contact = |velocity| {
            let knobs = Model::Bar.default_knobs();
            match Hit::new(Model::Bar, knobs, velocity, 0.0).drum {
                Drum::Body { settings, .. } => settings.contact_seconds,
                _ => unreachable!(),
            }
        };
        assert!(contact(0.2) > 1.8 * contact(1.0));
    }

    #[test]
    fn a_blow_stays_shorter_than_the_period_of_the_lowest_mode() {
        for model in [Model::Skin, Model::Bar] {
            for tune in [0.0, 0.5, 1.0] {
                let knobs = Knobs {
                    tune,
                    own: [0.5, 0.0],
                    ..model.default_knobs()
                };
                let Drum::Body { settings, .. } = Hit::new(model, knobs, 0.1, 0.0).drum else {
                    unreachable!()
                };
                let periods = settings.contact_seconds * settings.frequency_hz;
                assert!(
                    periods < LONGEST_CONTACT_PERIODS,
                    "{model:?} {tune}: {periods}"
                );
            }
        }
    }

    #[test]
    fn scatter_gives_a_single_bubble_company() {
        let count = |scatter, shape| {
            let knobs = Knobs {
                shape,
                own: [0.0, scatter],
                ..Model::Bubbles.default_knobs()
            };
            match Hit::new(Model::Bubbles, knobs, 1.0, 0.0).drum {
                Drum::Cloud(settings) => settings.count,
                _ => unreachable!(),
            }
        };
        assert_eq!([count(0.0, 0.0), count(1.0, 0.0)], [1, 4]);
        assert_eq!(count(1.0, 0.5), count(0.0, 0.5));
    }

    #[test]
    fn the_wires_of_a_snare_come_in_slowly() {
        let share = |shape| {
            let [skins, wires] = snare_levels(shape);
            assert!((libm::hypotf(skins, wires) - 0.8).abs() < 1e-5, "{shape}");
            wires / skins
        };
        assert_eq!(snare_levels(0.0)[1], 0.0);
        assert!(share(0.1) < 0.09);
        assert!(share(0.3) < 0.3);
        assert!((share(0.5) - 0.55).abs() < 1e-5);
        assert!((share(1.0) - WIRES_AT_END).abs() < 1e-5);
    }

    fn pitch_of(drum: &Drum) -> f32 {
        match drum {
            Drum::Kick(settings) => settings.frequency_hz,
            Drum::Snare(settings) => settings.frequency_hz,
            Drum::Clap(settings) => settings.frequency_hz,
            Drum::Hat(settings) => settings.frequency_hz,
            Drum::Tom(settings) => settings.frequency_hz,
            Drum::Bell(settings) => settings.frequency_hz,
            Drum::Body { settings, .. } => settings.frequency_hz,
            Drum::Cloud(settings) => settings.lowest_hz,
        }
    }
}
