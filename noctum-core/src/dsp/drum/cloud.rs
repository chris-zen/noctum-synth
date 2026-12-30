//! A hit that lets many short sounds go: drops, bubbles, grains of sand.

use noctum_placement::{audio_rate, control_rate};

use crate::{
    dsp::{
        drum::parts::{Decay, Rise, TwoPole},
        rng::DspRng,
    },
    math::{F32, TAU},
};

/// Particles that sound at once. When more are due, the quietest makes room.
const PARTICLES: usize = 128;
/// Hits that let particles go at once.
const HITS: usize = 2;
/// A particle under this has ended.
const PARTICLE_FLOOR: f32 = 2e-4;
const HIGHEST_HZ: f32 = 16_000.0;
/// The longest that a cloud lets grains go, over the time of its decay.
const LAST_GRAIN: f32 = 3.5;

/// Pitches of the second resonance of a [`Shell`] over the first, and the damping and
/// the gain of each.
const SHELL_RATIO: f32 = 2.7;
const SHELL_DAMPING: [f32; 2] = [0.09, 0.12];
const SHELL_GAIN: [f32; 2] = [3.5, 2.0];
/// What the shell takes from the plain sound.
const SHELL_DRY_LOSS: f32 = 0.75;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CloudSettings {
    pub kind: ParticleKind,
    /// How many particles a hit lets go.
    pub count: u16,
    pub timing: CloudTiming,
    /// Their pitches are spread evenly by ear between these.
    pub lowest_hz: f32,
    pub highest_hz: f32,
    /// How long the lowest one rings.
    pub ring_seconds: f32,
    pub level: f32,
    pub shell: Option<Shell>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParticleKind {
    /// A sine that starts softly. The first one comes with the hit, in the middle; the
    /// others are spread over the stereo field, and higher ones ring shorter.
    Bubble {
        /// How far the pitch rises while it falls to 1/e, as a share of it.
        rise: f32,
        /// Pitch of the first one on the way from the lowest to the highest: up to
        /// this, at random.
        first: f32,
        /// Level of the others at most, over the first.
        others: f32,
        /// How many of its periods the first one takes to rise.
        onset_periods: f32,
    },
    /// A click with a pitch, as loud as chance has it, in the middle.
    Grain,
}

/// When the particles come.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CloudTiming {
    /// Most at first, all within these seconds.
    Rush { seconds: f32 },
    /// Fewer and fewer.
    Decay { seconds: f32 },
}

/// What holds the grains, and resonates with them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shell {
    pub frequency_hz: f32,
    /// From 0, unheard, to 1.
    pub amount: f32,
}

/// The clouds of one voice. Hits add up.
pub struct ParticleCloud {
    sample_rate: f32,
    particles: heapless::Vec<Particle, PARTICLES>,
    hits: [Option<Emission>; HITS],
    shell_amount: f32,
    shell: [TwoPole; 2],
    /// What the shell rings with. It ends some time after the last particle.
    shell_level: f32,
    /// A cloud that was cut short fades out.
    cut: Option<Decay>,
    random: DspRng,
}

impl ParticleCloud {
    pub fn new(sample_rate: f32, seed: u64) -> Self {
        Self {
            sample_rate,
            particles: heapless::Vec::new(),
            hits: [None; HITS],
            shell_amount: 0.0,
            shell: SHELL_DAMPING.map(|damping| TwoPole::new(500.0, damping, sample_rate)),
            shell_level: 0.0,
            cut: None,
            random: DspRng::new(seed, 6),
        }
    }

    /// Lets the particles of another hit go.
    #[control_rate]
    pub fn hit(&mut self, settings: &CloudSettings) {
        if self.cut.is_some() {
            self.stop();
        }
        self.shell_amount = 0.0;
        if let Some(shell) = settings.shell {
            self.shell_amount = shell.amount;
            let pitches = [shell.frequency_hz, SHELL_RATIO * shell.frequency_hz];
            for ((filter, hz), damping) in self.shell.iter_mut().zip(pitches).zip(SHELL_DAMPING) {
                filter.set(hz, damping, self.sample_rate);
            }
        }
        let emission = Emission {
            settings: *settings,
            left: settings.count.max(1),
            share: 0.0,
            seconds: 0.0,
            next_seconds: 0.0,
        };
        let left = |hit: &Option<Emission>| hit.map_or(0, |hit| hit.left);
        if let Some(slot) = self.hits.iter_mut().min_by_key(|hit| left(hit)) {
            *slot = Some(emission);
        }
    }

    /// Fades all of it out in some milliseconds.
    pub fn cut(&mut self, seconds: f32) {
        if self.is_over() || self.cut.is_some() {
            return;
        }
        self.cut = Some(Decay::new(1.0, seconds, self.sample_rate));
    }

    /// The next sample, left and right.
    #[audio_rate]
    pub fn next_sample(&mut self) -> (f32, f32) {
        for slot in 0..HITS {
            while let Some(particle) = self.next_particle(slot) {
                self.add(particle);
            }
        }
        let (mut left, mut right) = (0.0, 0.0);
        let mut index = 0;
        while index < self.particles.len() {
            let particle = &mut self.particles[index];
            let sample = particle.next();
            left += sample * particle.left;
            right += sample * particle.right;
            if particle.level < PARTICLE_FLOOR {
                self.particles.swap_remove(index);
            } else {
                index += 1;
            }
        }
        if self.shell_amount > 0.0 {
            // Only grains have a shell, and those are in the middle.
            let dry = left;
            let mut wet = 0.0;
            for (filter, gain) in self.shell.iter_mut().zip(SHELL_GAIN) {
                wet += gain * filter.next(dry).band;
            }
            self.shell_level = (0.999 * self.shell_level).max(wet.abs());
            left = (1.0 - SHELL_DRY_LOSS * self.shell_amount) * dry + self.shell_amount * wet;
            right = left;
        }
        let Some(cut) = &mut self.cut else {
            return (left, right);
        };
        let gain = cut.next();
        if cut.is_over() {
            self.stop();
        }
        (left * gain, right * gain)
    }

    pub fn is_over(&self) -> bool {
        self.particles.is_empty()
            && self.hits.iter().all(Option::is_none)
            && (self.shell_amount == 0.0 || self.shell_level < PARTICLE_FLOOR)
    }

    /// Silences it at once.
    pub fn stop(&mut self) {
        self.particles.clear();
        self.hits = [None; HITS];
        self.shell_level = 0.0;
        for filter in &mut self.shell {
            *filter = TwoPole::new(500.0, 0.1, self.sample_rate);
        }
        self.cut = None;
    }

    /// The particle that hit `slot` lets go now, if one is due.
    #[inline]
    fn next_particle(&mut self, slot: usize) -> Option<Particle> {
        let hit = self.hits[slot].as_mut()?;
        if hit.seconds < hit.next_seconds {
            hit.seconds += 1.0 / self.sample_rate;
            return None;
        }
        let particle = hit.particle(self.sample_rate, &mut self.random);
        hit.left -= 1;
        if hit.left == 0 || !hit.plan(&mut self.random) {
            self.hits[slot] = None;
        }
        Some(particle)
    }

    fn add(&mut self, particle: Particle) {
        if let Err(particle) = self.particles.push(particle) {
            let quietest = self
                .particles
                .iter_mut()
                .min_by(|one, other| one.level.total_cmp(&other.level));
            if let Some(quietest) = quietest
                && quietest.level < particle.level
            {
                *quietest = particle;
            }
        }
    }
}

/// A hit that still has particles to let go.
#[derive(Clone, Copy)]
struct Emission {
    settings: CloudSettings,
    left: u16,
    /// The last of the random numbers, in rising order, that the times come from.
    share: f32,
    seconds: f32,
    next_seconds: f32,
}

impl Emission {
    /// Finds when the next particle comes. Returns whether one does.
    fn plan(&mut self, random: &mut DspRng) -> bool {
        // The lowest of `left` random numbers above the last one.
        let lowest = 1.0
            - F32(1.0 - random.f32())
                .powf(F32(1.0 / f32::from(self.left)))
                .as_f32();
        self.share += (1.0 - self.share) * lowest;
        match self.settings.timing {
            CloudTiming::Rush { seconds } => {
                self.next_seconds = seconds * self.share * self.share;
                true
            }
            CloudTiming::Decay { seconds } => {
                let later = -libm::logf((1.0 - self.share).max(1e-6));
                self.next_seconds = seconds * later;
                later < LAST_GRAIN
            }
        }
    }

    fn particle(&self, sample_rate: f32, random: &mut DspRng) -> Particle {
        let CloudSettings {
            kind,
            count,
            timing,
            lowest_hz,
            highest_hz,
            ring_seconds,
            level,
            ..
        } = self.settings;
        let octaves = libm::log2f((highest_hz / lowest_hz).max(1.0));
        let pitch = |share: f32| lowest_hz * libm::exp2f(octaves * share);
        let is_first = self.left == count.max(1);
        let (hz, amplitude, ring, rise, pan, attack, phase);
        match kind {
            ParticleKind::Bubble {
                rise: bubble_rise,
                first,
                others,
                onset_periods,
            } => {
                hz = pitch(random.f32() * if is_first { first } else { 1.0 });
                let lower = lowest_hz / hz;
                let loudness = if is_first {
                    1.0
                } else {
                    others * (0.25 + 0.75 * random.f32())
                };
                let passed = match timing {
                    CloudTiming::Rush { seconds } | CloudTiming::Decay { seconds } => {
                        self.next_seconds / seconds.max(1e-6)
                    }
                };
                amplitude = loudness * libm::powf(lower, 0.2) * (1.0 - 0.5 * passed.min(1.0));
                ring = ring_seconds * libm::powf(lower, 0.55);
                rise = bubble_rise;
                pan = if is_first {
                    0.0
                } else {
                    0.7 * (2.0 * random.f32() - 1.0)
                };
                attack = (if is_first { onset_periods } else { 0.35 } / hz).max(0.0004);
                phase = 0.0;
            }
            ParticleKind::Grain => {
                hz = pitch(random.f32());
                let chance = random.f32();
                let (CloudTiming::Rush { seconds } | CloudTiming::Decay { seconds }) = timing;
                let fade = libm::expf(-self.next_seconds / (2.4 * seconds.max(1e-6)));
                amplitude = (0.2 + 0.8 * chance * chance) * fade;
                ring = ring_seconds * (0.5 + random.f32());
                rise = 0.0;
                pan = 0.0;
                attack = 0.0;
                phase = TAU * random.f32();
            }
        }
        let step = TAU * hz / sample_rate;
        let highest = TAU * HIGHEST_HZ.min(0.45 * sample_rate) / sample_rate;
        let samples = (ring * sample_rate).max(1.0);
        Particle {
            phase,
            step: step.min(highest),
            step_rise: step * rise / samples,
            highest_step: highest,
            level: level * amplitude,
            fall: libm::expf(-1.0 / samples),
            attack: Rise::new(attack, sample_rate),
            starts_at_once: attack == 0.0,
            left: libm::sqrtf(1.0 - pan),
            right: libm::sqrtf(1.0 + pan),
        }
    }
}

struct Particle {
    phase: f32,
    step: f32,
    step_rise: f32,
    highest_step: f32,
    level: f32,
    fall: f32,
    attack: Rise,
    starts_at_once: bool,
    left: f32,
    right: f32,
}

impl Particle {
    #[inline]
    fn next(&mut self) -> f32 {
        let gain = if self.starts_at_once {
            1.0
        } else {
            self.attack.next()
        };
        let sample = F32(self.phase).sin().as_f32() * self.level * gain;
        self.phase += self.step;
        if self.phase >= TAU {
            self.phase -= TAU;
        }
        self.step = (self.step + self.step_rise).min(self.highest_step);
        self.level *= self.fall;
        sample
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::dsp::drum::parts::testing::{RATES, rms};

    use super::*;

    const BUBBLES: CloudSettings = CloudSettings {
        kind: ParticleKind::Bubble {
            rise: 0.3,
            first: 0.0,
            others: 0.6,
            onset_periods: 0.35,
        },
        count: 30,
        timing: CloudTiming::Rush { seconds: 0.3 },
        lowest_hz: 300.0,
        highest_hz: 2_000.0,
        ring_seconds: 0.03,
        level: 0.4,
        shell: None,
    };
    const GRAINS: CloudSettings = CloudSettings {
        kind: ParticleKind::Grain,
        count: 400,
        timing: CloudTiming::Decay { seconds: 0.05 },
        lowest_hz: 4_000.0,
        highest_hz: 9_000.0,
        ring_seconds: 0.001,
        level: 0.15,
        shell: Some(Shell {
            frequency_hz: 600.0,
            amount: 0.8,
        }),
    };

    #[test]
    fn it_lets_all_go_in_time_and_ends() {
        for rate in RATES {
            for (settings, last) in [(BUBBLES, 0.3), (GRAINS, 0.2)] {
                let mut cloud = ParticleCloud::new(rate, 1);
                cloud.hit(&settings);
                let mut emitting = 0;
                let mut samples = 0;
                while !cloud.is_over() {
                    let (left, right) = cloud.next_sample();
                    assert!(left.abs() < 4.0 && right.abs() < 4.0);
                    samples += 1;
                    if cloud.hits[0].is_some() {
                        emitting = samples;
                    }
                    assert!((samples as f32) < 2.0 * rate, "it goes on");
                }
                assert!(emitting as f32 <= (last + 0.001) * rate);
                assert!(emitting as f32 > 0.5 * last * rate);
            }
        }
    }

    #[test]
    fn most_come_at_first() {
        let mut cloud = ParticleCloud::new(48_000.0, 3);
        cloud.hit(&BUBBLES);
        for _ in 0..48 * 75 {
            cloud.next_sample();
        }
        // A quarter of the time has half of the particles.
        let left = cloud.hits[0].unwrap().left;
        assert!((8..=22).contains(&left), "{left}");
    }

    #[test]
    fn no_two_hits_are_alike() {
        let mut cloud = ParticleCloud::new(48_000.0, 1);
        let mut hit = || {
            cloud.hit(&BUBBLES);
            let played: Vec<f32> = (0..48_000).map(|_| cloud.next_sample().0).collect();
            played
        };
        let (first, second) = (hit(), hit());
        assert!(first != second);
        let loudness = rms(&first[..24_000]) / rms(&second[..24_000]);
        assert!((0.5..2.0).contains(&loudness), "{loudness}");
    }

    #[test]
    fn many_hits_at_once_stay_within_the_particles_there_are() {
        let mut cloud = ParticleCloud::new(48_000.0, 1);
        let settings = CloudSettings {
            count: 700,
            ring_seconds: 0.2,
            timing: CloudTiming::Rush { seconds: 0.01 },
            ..BUBBLES
        };
        for _ in 0..20 {
            cloud.hit(&settings);
            for _ in 0..100 {
                let (left, _) = cloud.next_sample();
                assert!(left.is_finite());
            }
        }
        assert_eq!(cloud.particles.len(), PARTICLES);
    }

    #[test]
    fn a_cut_ends_it_soon() {
        let mut cloud = ParticleCloud::new(48_000.0, 1);
        cloud.hit(&BUBBLES);
        (0..1_000).for_each(|_| _ = cloud.next_sample());
        cloud.cut(0.005);
        (0..48 * 70).for_each(|_| _ = cloud.next_sample());
        assert!(cloud.is_over());
        assert_eq!(cloud.next_sample(), (0.0, 0.0));
    }
}
