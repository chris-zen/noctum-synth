//! A bass drum: a sine whose pitch drops, driven, and a click.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        drum::parts::{Decay, Phase, Rise, TwoPole, noise},
        rng::DspRng,
    },
    math::F32,
};

const ATTACK_SECONDS: f32 = 0.0008;
/// The drop has a slow part and a fast one: how far each starts over the pitch, and
/// how long it takes.
const SLOW_DROP: (f32, f32) = (3.0, 0.03);
const FAST_DROP: (f32, f32) = (9.0, 0.005);
const CLICK_SECONDS: f32 = 0.0035;
const CLICK_GAIN: f32 = 1.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KickSettings {
    pub frequency_hz: f32,
    pub decay_seconds: f32,
    /// How far the pitch starts above `frequency_hz`: at 1, 12 times it.
    pub drop: f32,
    /// How far the sine is driven into saturation, from 1. It also holds the level.
    pub drive: f32,
    pub click: f32,
    pub click_hz: f32,
    /// Corner of the lowpass over all of it.
    pub lowpass_hz: f32,
}

/// One hit of a bass drum.
pub struct Kick {
    settings: KickSettings,
    phase: Phase,
    drops: [Decay; 2],
    attack: Rise,
    decay: Decay,
    /// Has the end of a driven drum fade too, from the gain that brings it back to
    /// full scale.
    fade: Decay,
    click: Decay,
    click_band: TwoPole,
    lowpass: TwoPole,
    random: DspRng,
}

impl Kick {
    /// Hits with the same `seed` are the same.
    #[control_rate]
    pub fn new(settings: KickSettings, sample_rate: f32, seed: u64) -> Self {
        let decay = |level, seconds| Decay::new(level, seconds, sample_rate);
        Self {
            settings,
            phase: Phase::new(sample_rate),
            drops: [SLOW_DROP, FAST_DROP].map(|(level, seconds)| decay(level, seconds)),
            attack: Rise::new(ATTACK_SECONDS, sample_rate),
            decay: decay(settings.drive, settings.decay_seconds),
            fade: decay(
                1.0 / libm::tanhf(settings.drive),
                2.5 * settings.decay_seconds,
            ),
            click: decay(CLICK_GAIN * settings.click, CLICK_SECONDS),
            click_band: TwoPole::new(settings.click_hz, 0.9, sample_rate),
            lowpass: TwoPole::new(settings.lowpass_hz, 1.3, sample_rate),
            random: DspRng::new(seed, 1),
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        let drop: f32 = self.drops.iter_mut().map(Decay::next).sum();
        let hz = self.settings.frequency_hz * (1.0 + self.settings.drop * drop);
        let sine = F32(self.phase.next(hz)).sin().as_f32();
        let driven = F32(sine * self.decay.next() * self.attack.next()).tanh();
        let body = driven.as_f32() * self.fade.next();
        let click = self.click_band.next(noise(&mut self.random)).band * self.click.next();
        self.lowpass.next(body + click).low
    }

    pub fn is_over(&self) -> bool {
        self.decay.is_over()
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::parts::testing::{RATES, partial, play, rms};

    use super::*;

    const SETTINGS: KickSettings = KickSettings {
        frequency_hz: 50.0,
        decay_seconds: 0.2,
        drop: 0.5,
        drive: 2.0,
        click: 0.5,
        click_hz: 3_000.0,
        lowpass_hz: 5_000.0,
    };

    #[test]
    fn it_settles_at_its_pitch_at_every_rate() {
        for rate in RATES {
            let mut kick = Kick::new(SETTINGS, rate, 1);
            let played = play(&mut kick, Kick::next_sample, Kick::is_over, rate, 4.0);
            let at = |hz| partial(&played, hz, rate, 0.25, 0.4);
            assert!(at(50.0) > 3.0 * at(45.0).max(at(55.0)), "{rate}");
            let loudness = rms(&played[(0.1 * rate) as usize..(0.3 * rate) as usize]);
            assert!((0.33..0.37).contains(&loudness), "{rate}: {loudness}");
        }
    }

    #[test]
    fn the_pitch_drops() {
        let rate = 48_000.0;
        let mut kick = Kick::new(SETTINGS, rate, 1);
        let played = play(&mut kick, Kick::next_sample, Kick::is_over, rate, 4.0);
        let crossings = |from: usize, to: usize| {
            let pairs = played[from..to].windows(2);
            pairs.filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count()
        };
        assert!(crossings(0, 2_400) >= 5);
        assert!(crossings(12_000, 14_400) <= 3);
    }
}
