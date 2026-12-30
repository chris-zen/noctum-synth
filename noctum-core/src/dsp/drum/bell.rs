//! A cowbell, a clave or a bell: two tones an interval apart, as two square waves or
//! with one that modulates the phase of the other.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::drum::parts::{Decay, OddPartials, Phase, Rise, TwoPole},
    math::F32,
};

const ATTACK_SECONDS: f32 = 0.0004;
const STRIKE_SECONDS: f32 = 0.03;
/// How long the phase moves further at first.
const STRIKE_INDEX_SECONDS: f32 = 0.025;
const SQUARES_GAIN: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BellSettings {
    pub frequency_hz: f32,
    /// Pitch of the second tone over the first.
    pub interval: f32,
    pub decay_seconds: f32,
    /// How much louder and brighter the first moment is.
    pub strike: f32,
    /// From 0, two squares, to 1, phase modulation.
    pub modulation: f32,
    /// Middle of the band that the squares keep.
    pub band_hz: f32,
    /// How far the phase moves at first, in radians.
    pub index: f32,
}

/// One hit of a bell.
pub struct Bell {
    settings: BellSettings,
    phases: [Phase; 2],
    partials: OddPartials,
    attack: Rise,
    decays: [Decay; 3],
    index: [Decay; 2],
    band: TwoPole,
}

impl Bell {
    #[control_rate]
    pub fn new(settings: BellSettings, sample_rate: f32) -> Self {
        let decay = |level, seconds| Decay::new(level, seconds, sample_rate);
        let BellSettings {
            decay_seconds,
            strike,
            index,
            ..
        } = settings;
        Self {
            settings,
            phases: [Phase::new(sample_rate); 2],
            partials: OddPartials::new(sample_rate),
            attack: Rise::new(ATTACK_SECONDS, sample_rate),
            decays: [
                decay(0.55, decay_seconds),
                decay(1.4 * strike, STRIKE_SECONDS),
                decay(0.15, 0.3 * decay_seconds),
            ],
            index: [
                decay(index, 0.4 * decay_seconds),
                decay(3.0 * index * strike, STRIKE_INDEX_SECONDS),
            ],
            band: TwoPole::new(settings.band_hz, 0.9, sample_rate),
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        let BellSettings {
            frequency_hz,
            interval,
            modulation,
            ..
        } = self.settings;
        let second_hz = interval * frequency_hz;
        let first = self.phases[0].next(frequency_hz);
        let second = self.phases[1].next(second_hz);
        let level: f32 = self.decays.iter_mut().map(Decay::next).sum();
        let index: f32 = self.index.iter_mut().map(Decay::next).sum();
        let mut output = 0.0;
        if modulation < 1.0 {
            let squares = self.partials.at(first, frequency_hz, 1.0)
                + self.partials.at(second, second_hz, 1.0);
            output += (1.0 - modulation) * SQUARES_GAIN * self.band.next(squares).band;
        }
        if modulation > 0.0 {
            let moved = first + index * F32(second).sin().as_f32();
            output += modulation * F32(moved).sin().as_f32();
        }
        output * level * self.attack.next()
    }

    pub fn is_over(&self) -> bool {
        self.decays[0].is_over()
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::parts::testing::{RATES, partial, play};

    use super::*;

    const SETTINGS: BellSettings = BellSettings {
        frequency_hz: 540.0,
        interval: 1.48,
        decay_seconds: 0.3,
        strike: 0.5,
        modulation: 0.0,
        band_hz: 1_000.0,
        index: 2.0,
    };

    #[test]
    fn both_tones_sound_and_modulation_puts_partials_around_the_first() {
        for rate in RATES {
            let played = |modulation| {
                let settings = BellSettings {
                    modulation,
                    ..SETTINGS
                };
                let mut bell = Bell::new(settings, rate);
                play(&mut bell, Bell::next_sample, Bell::is_over, rate, 5.0)
            };
            let at = |played: &[f32], hz| partial(played, hz, rate, 0.02, 0.2);
            let squares = played(0.0);
            for hz in [540.0, 540.0 * 1.48] {
                assert!(
                    at(&squares, hz) > 10.0 * at(&squares, 640.0),
                    "{rate}: {hz}"
                );
            }
            let modulated = played(1.0);
            assert!(at(&modulated, 540.0 * 2.48) > 0.05, "{rate}");
        }
    }
}
