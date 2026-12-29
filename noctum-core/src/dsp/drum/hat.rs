//! A hi-hat or cymbal: six square waves out of tune with each other, and noise, with
//! all but the highs taken away.

use noctum_placement::{audio_rate, control_rate};

use crate::dsp::{
    drum::parts::{Decay, OddPartials, Phase, Rise, TwoPole, noise},
    rng::DspRng,
};

const SQUARES: usize = 6;
/// Pitches of the squares over the lowest, at a `spread` of 1.
const RATIOS: [f32; SQUARES] = [1.0, 1.483, 1.80, 2.546, 2.63, 3.897];
const SQUARES_GAIN: f32 = 0.3;
const NOISE_GAIN: f32 = 1.1;
/// Level and time of the slow and the fast part of the decay.
const PARTS: [(f32, f32); 2] = [(0.65, 1.0), (0.35, 0.2)];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HatSettings {
    /// Pitch of the lowest square.
    pub frequency_hz: f32,
    /// How far the others are from it: 0 is unison.
    pub spread: f32,
    /// From 0, squares alone, to 1, noise alone.
    pub noise: f32,
    pub highpass_hz: f32,
    pub attack_seconds: f32,
    pub decay_seconds: f32,
}

/// One hit of a hat.
pub struct Hat {
    settings: HatSettings,
    pitches: [f32; SQUARES],
    phases: [Phase; SQUARES],
    partials: OddPartials,
    attack: Rise,
    decays: [Decay; 2],
    highpasses: [TwoPole; 2],
    random: DspRng,
}

impl Hat {
    /// Hits with the same `seed` are the same.
    #[control_rate]
    pub fn new(settings: HatSettings, sample_rate: f32, seed: u64) -> Self {
        let corner = settings.highpass_hz;
        Self {
            settings,
            pitches: RATIOS
                .map(|ratio| settings.frequency_hz * (1.0 + (ratio - 1.0) * settings.spread)),
            phases: [Phase::new(sample_rate); SQUARES],
            partials: OddPartials::new(sample_rate),
            attack: Rise::new(settings.attack_seconds, sample_rate),
            decays: PARTS
                .map(|(level, time)| Decay::new(level, time * settings.decay_seconds, sample_rate)),
            highpasses: [
                TwoPole::new(corner, 0.8, sample_rate),
                TwoPole::new(0.8 * corner, 1.2, sample_rate),
            ],
            random: DspRng::new(seed, 4),
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        let mut squares = 0.0;
        if self.settings.noise < 1.0 {
            for (phase, hz) in self.phases.iter_mut().zip(self.pitches) {
                squares += self.partials.at(phase.next(hz), hz, 1.0);
            }
        }
        let share = self.settings.noise;
        let source =
            (1.0 - share) * SQUARES_GAIN * squares + share * NOISE_GAIN * noise(&mut self.random);
        let [first, second] = &mut self.highpasses;
        let highs = second.next(first.next(source).high).high;
        let level = if self.attack.is_up() {
            self.decays.iter_mut().map(Decay::next).sum()
        } else {
            self.attack.next()
        };
        highs * level
    }

    pub fn is_over(&self) -> bool {
        self.decays[0].is_over()
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::parts::testing::{RATES, partial, play, rms};

    use super::*;

    const SETTINGS: HatSettings = HatSettings {
        frequency_hz: 700.0,
        spread: 1.0,
        noise: 0.3,
        highpass_hz: 6_500.0,
        attack_seconds: 0.0,
        decay_seconds: 0.05,
    };

    #[test]
    fn it_has_highs_only_at_every_rate() {
        for rate in RATES {
            let mut hat = Hat::new(SETTINGS, rate, 1);
            let played = play(&mut hat, Hat::next_sample, Hat::is_over, rate, 2.0);
            // The lowest square and its eleventh partial, over an equal square's.
            let low = partial(&played, 700.0, rate, 0.0, 0.1);
            let high = 11.0 * partial(&played, 7_700.0, rate, 0.0, 0.1);
            assert!(high > 50.0 * low, "{rate}: {low} {high}");
        }
    }

    #[test]
    fn a_slow_attack_swells() {
        let settings = HatSettings {
            attack_seconds: 0.03,
            ..SETTINGS
        };
        let mut hat = Hat::new(settings, 48_000.0, 1);
        let played = play(&mut hat, Hat::next_sample, Hat::is_over, 48_000.0, 2.0);
        assert!(rms(&played[960..1_440]) > 2.0 * rms(&played[..480]));
    }
}
