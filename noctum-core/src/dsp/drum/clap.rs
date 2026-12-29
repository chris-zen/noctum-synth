//! Hands that clap one after another: bursts of noise, and the room after the last.

use noctum_placement::{audio_rate, control_rate};

use crate::dsp::{
    drum::parts::{Decay, TwoPole, noise},
    rng::DspRng,
};

pub const MAX_CLAP_HANDS: usize = 8;
const BURST_SECONDS: f32 = 0.005;
const BAND_GAIN: f32 = 1.6;
const AIR_GAIN: f32 = 0.6;
/// Corner of the air over the pitch of the hands.
const AIR_RATIO: f32 = 3.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClapSettings {
    /// Middle of the band of the hands.
    pub frequency_hz: f32,
    /// Width of that band over its middle.
    pub width: f32,
    /// How many hands, up to [`MAX_CLAP_HANDS`].
    pub hands: usize,
    /// Time from one to the next, and how much later each may come, as a share of it.
    pub gap_seconds: f32,
    pub looseness: f32,
    /// What rings on after the last one, and how loud it starts, from 0 to 1.
    pub tail_seconds: f32,
    pub tail: f32,
    /// Level of the highs over the band.
    pub air: f32,
}

/// One clap.
pub struct Clap {
    /// The samples at which hands meet. What is not used is never reached.
    bursts: [u32; MAX_CLAP_HANDS],
    last_burst: u32,
    position: u32,
    burst: Decay,
    tail: Decay,
    tail_level: f32,
    air: f32,
    band: TwoPole,
    highpass: TwoPole,
    random: DspRng,
}

impl Clap {
    /// Hits with the same `seed` are the same.
    #[control_rate]
    pub fn new(settings: ClapSettings, sample_rate: f32, seed: u64) -> Self {
        let mut random = DspRng::new(seed, 3);
        let hands = settings.hands.clamp(1, MAX_CLAP_HANDS);
        let mut bursts = [u32::MAX; MAX_CLAP_HANDS];
        for (hand, burst) in bursts[..hands].iter_mut().enumerate() {
            let late = if hand == 0 {
                0.0
            } else {
                settings.looseness * random.f32()
            };
            let seconds = settings.gap_seconds * (hand as f32 + late);
            *burst = (seconds * sample_rate) as u32;
        }
        Self {
            last_burst: bursts[..hands].iter().copied().max().unwrap_or(0),
            bursts,
            position: 0,
            burst: Decay::new(0.0, BURST_SECONDS, sample_rate),
            tail: Decay::new(0.0, settings.tail_seconds, sample_rate),
            tail_level: settings.tail,
            air: AIR_GAIN * settings.air,
            band: TwoPole::new(settings.frequency_hz, settings.width, sample_rate),
            highpass: TwoPole::new(AIR_RATIO * settings.frequency_hz, 1.0, sample_rate),
            random,
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        if self.position <= self.last_burst {
            if self.bursts.contains(&self.position) {
                self.burst.raise_to(1.0);
            }
            if self.position == self.last_burst {
                self.tail.raise_to(self.tail_level);
            }
            self.position += 1;
        }
        let level = self.burst.next().max(self.tail.next());
        let noise = noise(&mut self.random);
        let band = self.band.next(noise).band;
        let air = self.highpass.next(noise).high;
        level * (BAND_GAIN * band + self.air * air)
    }

    pub fn is_over(&self) -> bool {
        self.position > self.last_burst && self.burst.is_over() && self.tail.is_over()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::dsp::drum::parts::testing::{RATES, play, rms};

    use super::*;

    const SETTINGS: ClapSettings = ClapSettings {
        frequency_hz: 1_100.0,
        width: 0.6,
        hands: 4,
        gap_seconds: 0.02,
        looseness: 0.0,
        tail_seconds: 0.1,
        tail: 0.2,
        air: 0.3,
    };

    #[test]
    fn every_hand_is_heard_at_every_rate() {
        for rate in RATES {
            let mut clap = Clap::new(SETTINGS, rate, 1);
            let played = play(&mut clap, Clap::next_sample, Clap::is_over, rate, 3.0);
            let part = |from: f32| {
                let start = (from * rate) as usize;
                rms(&played[start..start + (0.004 * rate) as usize])
            };
            for hand in 0..3 {
                let time = 0.02 * hand as f32;
                assert!(part(time) > 3.0 * part(time + 0.015), "{rate}: hand {hand}");
            }
        }
    }

    #[test]
    fn loose_hands_come_later_than_tight_ones() {
        let last = |looseness| -> Vec<u32> {
            let settings = ClapSettings {
                looseness,
                ..SETTINGS
            };
            let claps = (0..8).map(|seed| Clap::new(settings, 48_000.0, seed));
            claps.map(|clap| clap.last_burst).collect()
        };
        assert_eq!(last(0.0), [2_880; 8]);
        assert!(last(0.6).iter().all(|&burst| burst >= 2_880));
        assert!(last(0.6).iter().any(|&burst| burst > 3_000));
    }
}
