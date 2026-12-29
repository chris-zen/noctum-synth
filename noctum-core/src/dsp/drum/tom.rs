//! A tom: a wave whose pitch bends down, from round to hollow, and noise for its skin.

use noctum_placement::{audio_rate, control_rate};

use crate::dsp::{
    drum::parts::{Decay, OddPartials, Phase, Rise, TwoPole, noise},
    rng::DspRng,
};

const ATTACK_SECONDS: f32 = 0.0007;
/// The bend has a slow part and a fast one: how far each starts over the pitch, and
/// how long it takes.
const SLOW_BEND: (f32, f32) = (1.4, 0.045);
const FAST_BEND: (f32, f32) = (1.5, 0.008);
const NOISE_GAIN: f32 = 0.8;
const HIGHEST_NOISE_HZ: f32 = 6_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TomSettings {
    pub frequency_hz: f32,
    pub decay_seconds: f32,
    /// How far the pitch starts above `frequency_hz`: at 1, almost four times it.
    pub bend: f32,
    /// Level of the odd partials, over those of a square wave.
    pub hollowness: f32,
    pub noise: f32,
    pub lowpass_hz: f32,
}

/// One hit of a tom.
pub struct Tom {
    settings: TomSettings,
    phase: Phase,
    partials: OddPartials,
    bends: [Decay; 2],
    attack: Rise,
    decay: Decay,
    noises: [Decay; 2],
    lowpass: TwoPole,
    noise_lowpass: TwoPole,
    random: DspRng,
}

impl Tom {
    /// Hits with the same `seed` are the same.
    #[control_rate]
    pub fn new(settings: TomSettings, sample_rate: f32, seed: u64) -> Self {
        let decay = |level, seconds| Decay::new(level, seconds, sample_rate);
        let noise = NOISE_GAIN * settings.noise;
        Self {
            settings,
            phase: Phase::new(sample_rate),
            partials: OddPartials::new(sample_rate),
            bends: [SLOW_BEND, FAST_BEND].map(|(level, seconds)| decay(level, seconds)),
            attack: Rise::new(ATTACK_SECONDS, sample_rate),
            decay: decay(1.0, settings.decay_seconds),
            noises: [
                decay(noise, 0.01),
                decay(0.35 * noise, 0.5 * settings.decay_seconds),
            ],
            lowpass: TwoPole::new(settings.lowpass_hz, 1.2, sample_rate),
            noise_lowpass: TwoPole::new(
                settings.lowpass_hz.min(HIGHEST_NOISE_HZ),
                1.0,
                sample_rate,
            ),
            random: DspRng::new(seed, 5),
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        let bend: f32 = self.bends.iter_mut().map(Decay::next).sum();
        let hz = self.settings.frequency_hz * (1.0 + self.settings.bend * bend);
        let wave = self
            .partials
            .at(self.phase.next(hz), hz, self.settings.hollowness);
        let wave = wave * self.decay.next() * self.attack.next();
        let level: f32 = self.noises.iter_mut().map(Decay::next).sum();
        let skin = self.noise_lowpass.next(noise(&mut self.random)).low * level;
        self.lowpass.next(wave).low + skin
    }

    pub fn is_over(&self) -> bool {
        self.decay.is_over()
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::parts::testing::{RATES, partial, play};

    use super::*;

    const SETTINGS: TomSettings = TomSettings {
        frequency_hz: 100.0,
        decay_seconds: 0.25,
        bend: 0.5,
        hollowness: 0.0,
        noise: 0.0,
        lowpass_hz: 3_000.0,
    };

    #[test]
    fn it_settles_at_its_pitch_and_a_hollow_one_has_odd_partials() {
        for rate in RATES {
            let played = |hollowness| {
                let settings = TomSettings {
                    hollowness,
                    ..SETTINGS
                };
                let mut tom = Tom::new(settings, rate, 1);
                play(&mut tom, Tom::next_sample, Tom::is_over, rate, 4.0)
            };
            let at = |played: &[f32], hz| partial(played, hz, rate, 0.4, 0.3);
            let (round, hollow) = (played(0.0), played(1.0));
            assert!(at(&round, 100.0) > 3.0 * at(&round, 85.0), "{rate}");
            assert!(at(&round, 300.0) < 0.02 * at(&round, 100.0), "{rate}");
            assert!(at(&hollow, 300.0) > 0.25 * at(&hollow, 100.0), "{rate}");
            assert!(at(&hollow, 200.0) < 0.02 * at(&hollow, 100.0), "{rate}");
        }
    }
}
