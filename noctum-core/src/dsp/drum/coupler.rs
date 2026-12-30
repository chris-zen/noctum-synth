//! A mass that bodies hang on by springs, so that a blow on one moves the others: the
//! wires under a skin buzz when a drum next to it is struck.
//!
//! The springs get stiffer as they stretch and give back what they take, and the mass
//! loses some of its motion, so coupling adds no energy. Drums that have no body can push
//! the mass.

use noctum_placement::audio_rate;

use crate::math::{F32, PI, TAU};

use super::DrumBody;

/// Bodies that [`couple`] moves together; others go on by themselves.
pub const MAX_COUPLED: usize = 8;
/// Over the mass of a skin.
const MASS: f32 = 0.3;
/// The swing of the mass on its own spring, and how fast that dies.
const SWING_HZ: f32 = 30.0;
const DAMPING: f32 = 20.0;
/// The springs to the bodies at their stiffest, and the way at which one is twice as
/// stiff.
const SPRING_HZ: f32 = 170.0;
const SPRING_WAY: f32 = 0.0012;
const PUSH_SECONDS: f32 = 0.004;
const PUSHES: usize = 4;
/// It rests when it swings less than this, in square speed.
const RESTING: f32 = 1e-6;

/// The mass that the bodies share.
#[derive(Debug, Clone, Copy, Default)]
pub struct Coupler {
    way: f32,
    speed: f32,
    /// What the springs pull with in this step.
    force: f32,
    /// Blows of drums that have no body: their speed, and how long ago each came.
    pushes: [Option<(f32, f32)>; PUSHES],
    /// Of the springs, in square radians a second.
    stiffness: f32,
}

impl Coupler {
    /// How stiff the springs are, from 0, apart, to 1.
    pub fn set_amount(&mut self, amount: f32) {
        let spring = TAU * SPRING_HZ * amount.clamp(0.0, 1.0);
        self.stiffness = spring * spring;
    }

    /// A blow on the mass that leaves it with `speed`.
    pub fn push(&mut self, speed: f32) {
        let age = |push: &Option<(f32, f32)>| push.map_or(f32::INFINITY, |(_, seconds)| seconds);
        let oldest = self
            .pushes
            .iter_mut()
            .max_by(|one, other| age(one).total_cmp(&age(other)));
        if let Some(slot) = oldest {
            *slot = Some((speed, 0.0));
        }
    }

    /// Whether it moves enough to move a body.
    pub fn is_moving(&self) -> bool {
        let swung = TAU * SWING_HZ * self.way;
        self.pushes.iter().any(Option::is_some) || self.speed * self.speed + swung * swung > RESTING
    }

    /// Brings it to rest at once.
    pub fn stop(&mut self) {
        self.way = 0.0;
        self.speed = 0.0;
        self.force = 0.0;
        self.pushes = [None; PUSHES];
    }

    /// Takes the pull of a spring to a point at `way`, and returns the force that the
    /// point gets back, the other way round.
    #[inline]
    pub(super) fn pull(&mut self, way: f32) -> f32 {
        let apart = way - self.way;
        let stretch = apart / SPRING_WAY;
        let force = self.stiffness * apart * (1.0 + stretch * stretch);
        self.force += force;
        force
    }

    /// Moves it on by `dt` seconds.
    #[inline]
    fn step(&mut self, dt: f32) {
        let swing = TAU * SWING_HZ;
        let mut force = self.force - MASS * (self.way * swing * swing + self.speed * DAMPING);
        for slot in &mut self.pushes {
            if let Some((speed, seconds)) = slot {
                let shape = F32(PI * *seconds / PUSH_SECONDS).sin().0;
                force += MASS * *speed * PI / (2.0 * PUSH_SECONDS) * shape;
                *seconds += dt;
                if *seconds >= PUSH_SECONDS {
                    *slot = None;
                }
            }
        }
        self.speed += dt * force / MASS;
        self.way += dt * self.speed;
        self.force = 0.0;
    }

    #[cfg(test)]
    pub(super) fn energy(&self) -> f32 {
        let swing = TAU * SWING_HZ;
        0.5 * MASS * (self.speed * self.speed + swing * swing * self.way * self.way)
    }
}

/// Moves bodies that hang on `coupler` on by one sample, which each then gives as its
/// next. A body that was never given a shape stays at rest. All must be at one sample rate.
#[audio_rate]
pub fn couple(bodies: &mut [&mut DrumBody], coupler: &mut Coupler) {
    let Some(first) = bodies.first() else {
        coupler.stop();
        return;
    };
    let (steps, dt) = first.steps();
    let moving = coupler.is_moving();
    let mut heard = [(0.0, 0.0); MAX_COUPLED];
    for (body, (rest, _)) in bodies.iter_mut().zip(&mut heard) {
        *rest = body.begin(moving);
    }
    for _ in 0..steps {
        for (body, (_, sum)) in bodies.iter_mut().zip(&mut heard) {
            *sum += body.step_coupled(coupler);
        }
        coupler.step(dt);
    }
    for (body, (rest, sum)) in bodies.iter_mut().zip(heard) {
        body.end(rest, sum, moving);
    }
    if !coupler.is_moving() {
        coupler.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{BodyObject, BodySettings, LooseParts};
    use super::*;

    const RATE: f32 = 48_000.0;

    fn skin(frequency_hz: f32, loose: LooseParts) -> BodySettings {
        BodySettings {
            object: BodyObject::Skin { position: 0.3 },
            frequency_hz,
            ring_seconds: 0.3,
            damping_hz: 4.0 * frequency_hz,
            tilt: 0.0,
            contact_seconds: 0.001,
            tension: 0.5,
            bloom: 0.0,
            loose,
        }
    }

    /// Strikes the first of two bodies and returns the loudest sample of each.
    fn strike_one(amount: f32) -> [f32; 2] {
        let mut bodies = [DrumBody::new(RATE), DrumBody::new(RATE)];
        let mut coupler = Coupler::default();
        coupler.set_amount(amount);
        bodies[1].prepare(&skin(190.0, LooseParts::default()));
        bodies[0].strike(&skin(120.0, LooseParts::default()), 1.0);
        let mut peaks = [0.0_f32; 2];
        for _ in 0..(RATE as usize / 4) {
            let [first, second] = &mut bodies;
            couple(&mut [first, second], &mut coupler);
            for (peak, body) in peaks.iter_mut().zip(&mut bodies) {
                *peak = peak.max(body.next_sample().abs());
            }
        }
        peaks
    }

    #[test]
    fn a_blow_on_one_body_moves_another_only_when_coupled() {
        assert_eq!(strike_one(0.0)[1], 0.0);
        let [struck, moved] = strike_one(0.6);
        assert!(struck > 0.1 && moved > 0.01, "{struck} {moved}");
    }

    #[test]
    fn it_gains_no_energy_and_comes_to_rest() {
        let loose = LooseParts {
            count: 12,
            mass: 0.02,
            return_hz: 40.0,
            gap: 0.000_05,
            level: 1.0,
            ring: 0.0,
        };
        let mut bodies: [DrumBody; MAX_COUPLED] = core::array::from_fn(|_| DrumBody::new(RATE));
        let mut coupler = Coupler::default();
        coupler.set_amount(1.0);
        for (index, body) in bodies.iter_mut().enumerate() {
            body.strike(&skin(60.0 + 70.0 * index as f32, loose), 1.1);
        }
        coupler.push(30.0);
        let mut windows = [0.0_f32; 8];
        for window in &mut windows {
            for _ in 0..(RATE as usize / 4) {
                let mut all = bodies.each_mut();
                couple(&mut all, &mut coupler);
                for body in &mut bodies {
                    let sample = body.next_sample();
                    assert!(sample.is_finite() && sample.abs() < 8.0);
                    *window += sample * sample;
                }
            }
        }
        for pair in windows.windows(2) {
            assert!(pair[1] <= pair[0], "{windows:?}");
        }
        for _ in 0..(8.0 * RATE) as usize {
            couple(&mut bodies.each_mut(), &mut coupler);
            bodies.iter_mut().for_each(|body| {
                body.next_sample();
            });
        }
        assert!(!coupler.is_moving() && coupler.energy() == 0.0);
        assert!(bodies.iter().all(DrumBody::is_over));
    }
}
