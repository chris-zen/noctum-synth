//! A snare drum: two sines for the skins and filtered noise for the wires.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        drum::parts::{Decay, Phase, TwoPole, noise},
        rng::DspRng,
    },
    math::F32,
};

/// Pitch of the second sine over the first.
const SECOND_RATIO: f32 = 1.83;
/// How long the two sines ring, as shares of the time of the wires.
const SKIN_RINGS: [f32; 2] = [0.8, 0.51];
const BEND_SECONDS: f32 = 0.014;
const SNAP_SECONDS: f32 = 0.008;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnareSettings {
    pub frequency_hz: f32,
    /// Of the wires. The skins fall a little faster.
    pub decay_seconds: f32,
    /// How far the pitch starts above `frequency_hz`, as a share of it.
    pub bend: f32,
    pub skin_level: f32,
    pub wire_level: f32,
    /// How much louder the wires start, for a few milliseconds.
    pub snap: f32,
    /// The band of the wires.
    pub highpass_hz: f32,
    pub lowpass_hz: f32,
}

/// One hit of a snare drum.
pub struct Snare {
    settings: SnareSettings,
    phases: [Phase; 2],
    bend: Decay,
    skins: [Decay; 2],
    wires: [Decay; 2],
    highpass: TwoPole,
    lowpass: TwoPole,
    random: DspRng,
}

impl Snare {
    /// Hits with the same `seed` are the same.
    #[control_rate]
    pub fn new(settings: SnareSettings, sample_rate: f32, seed: u64) -> Self {
        let decay = |level, seconds| Decay::new(level, seconds, sample_rate);
        let SnareSettings {
            decay_seconds,
            skin_level,
            wire_level,
            ..
        } = settings;
        Self {
            settings,
            phases: [Phase::new(sample_rate); 2],
            bend: decay(settings.bend, BEND_SECONDS),
            skins: [
                decay(skin_level, SKIN_RINGS[0] * decay_seconds),
                decay(0.5 * skin_level, SKIN_RINGS[1] * decay_seconds),
            ],
            wires: [
                decay(wire_level, decay_seconds),
                decay(wire_level * settings.snap, SNAP_SECONDS),
            ],
            highpass: TwoPole::new(settings.highpass_hz, 1.2, sample_rate),
            lowpass: TwoPole::new(settings.lowpass_hz, 1.1, sample_rate),
            random: DspRng::new(seed, 2),
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        let hz = self.settings.frequency_hz * (1.0 + self.bend.next());
        let [low, high] = &mut self.phases;
        let skins = F32(low.next(hz)).sin().as_f32() * self.skins[0].next()
            + F32(high.next(SECOND_RATIO * hz)).sin().as_f32() * self.skins[1].next();
        let wires = self.highpass.next(noise(&mut self.random)).high;
        let level: f32 = self.wires.iter_mut().map(Decay::next).sum();
        skins + self.lowpass.next(wires).low * level
    }

    pub fn is_over(&self) -> bool {
        self.skins[0].is_over() && self.wires.iter().all(Decay::is_over)
    }
}

#[cfg(test)]
mod tests {
    use crate::dsp::drum::parts::testing::{RATES, partial, play, rms};

    use super::*;

    const SETTINGS: SnareSettings = SnareSettings {
        frequency_hz: 180.0,
        decay_seconds: 0.12,
        bend: 0.5,
        skin_level: 0.6,
        wire_level: 0.6,
        snap: 0.7,
        highpass_hz: 1_000.0,
        lowpass_hz: 9_000.0,
    };

    #[test]
    fn it_has_its_pitch_at_every_rate_and_ends() {
        for rate in RATES {
            let settings = SnareSettings {
                wire_level: 0.0,
                ..SETTINGS
            };
            let mut snare = Snare::new(settings, rate, 1);
            let played = play(&mut snare, Snare::next_sample, Snare::is_over, rate, 3.0);
            let at = |hz| partial(&played, hz, rate, 0.06, 0.15);
            assert!(at(180.0) > 3.0 * at(155.0).max(at(205.0)), "{rate}");
        }
    }

    #[test]
    fn hits_differ_by_their_seed_only() {
        let hit = |seed| {
            let mut snare = Snare::new(SETTINGS, 48_000.0, seed);
            play(
                &mut snare,
                Snare::next_sample,
                Snare::is_over,
                48_000.0,
                3.0,
            )
        };
        assert!(hit(1) == hit(1));
        assert!(hit(1) != hit(2));
        let loudness = [1, 2].map(|seed| rms(&hit(seed)[..4_800]));
        assert!(
            (loudness[0] / loudness[1] - 1.0).abs() < 0.1,
            "{loudness:?}"
        );
    }
}
