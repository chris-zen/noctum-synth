//! A skin, a bar or a plate that rings by its modes, and does more than a plain bank
//! of modes when it is struck hard.
//!
//! Each mode is a mass on a spring. Three things join them:
//!
//! - *Tension*: the springs get stiffer with the energy in them, so a hard blow starts
//!   sharp and falls, as a skin does that is stretched.
//! - *Bloom*: a few points are held by springs whose force grows with the cube of the
//!   way, which moves energy to other modes, as in a cymbal.
//! - *Loose parts*: small masses lie against it and are thrown off and fall back, as the
//!   wires of a snare drum.
//!
//! The springs give back what they take, so none of it adds energy. It moves on in
//! steps of about 5 µs (Euler's symplectic method), with the stiffness of each mode
//! set so that its pitch is right in spite of that.

use noctum_placement::{audio_rate, control_rate};

use super::Coupler;

use crate::{
    dsp::rng::DspRng,
    math::{F32, PI, TAU},
};

/// A multiple of [`LANES`].
const MODES: usize = 96;
/// Modes that are worked on together.
const LANES: usize = 8;
/// The steps are at least this many a second.
const LOWEST_STEP_RATE: f32 = 176_000.0;
const SKIN_MODES: usize = 16;
const BAR_MODES: usize = 8;
const HIGHEST_MODE_HZ: f32 = 17_500.0;
/// Points of a plate whose springs harden.
const BLOOM_POINTS: usize = 6;
const MAX_LOOSE_PARTS: usize = 16;
const BLOWS: usize = 2;
/// The ring under a hand, to 60 dB down.
const HAND_SECONDS: f32 = 0.08;
/// What is left of a sound that another object cuts short fades in this time.
const REST_SECONDS: f32 = 0.003;
/// It sleeps when nothing over this was heard for [`QUIET_SECONDS`].
const FLOOR: f32 = 1e-5;
const QUIET_SECONDS: f32 = 0.05;
/// An output that nothing in range can give: the state is lost.
const RUNAWAY: f32 = 1e4;
/// Natural logarithm of 1000, 60 dB.
const LN_60_DB: f32 = 6.907_755;

/// The modes of a round skin: how many lines through the middle stand still, and the
/// zero of the Bessel function of that order.
const SKIN: [(u32, f32); SKIN_MODES] = [
    (0, 2.4048),
    (1, 3.8317),
    (2, 5.1356),
    (0, 5.5201),
    (3, 6.3802),
    (1, 7.0156),
    (4, 7.5883),
    (2, 8.4172),
    (0, 8.6537),
    (5, 8.7715),
    (3, 9.7610),
    (6, 9.9361),
    (1, 10.1735),
    (4, 11.0647),
    (7, 11.0864),
    (2, 11.6198),
];
/// Pitches of a bar with free ends over its first, and of a glass.
const BAR: [f32; BAR_MODES] = [1.0, 2.757, 5.404, 8.933, 13.34, 18.64, 24.81, 31.87];
const GLASS: [f32; BAR_MODES] = [1.0, 2.32, 4.25, 6.63, 9.38, 12.5, 16.0, 19.9];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodySettings {
    pub object: BodyObject,
    /// Of the lowest mode.
    pub frequency_hz: f32,
    /// Seconds for the lowest mode to fall by 60 dB.
    pub ring_seconds: f32,
    /// A mode this far above the lowest rings half as long.
    pub damping_hz: f32,
    /// How much louder higher modes are: by their ratio to this power.
    pub tilt: f32,
    /// How long a blow touches: a hard mallet is short and bright.
    pub contact_seconds: f32,
    pub tension: f32,
    pub bloom: f32,
    pub loose: LooseParts,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyObject {
    /// A round skin struck at `position`, from its middle, 0, to its edge, 1.
    Skin { position: f32 },
    /// A bar struck at `position` along it, from an end, 0, to the middle, 0.5. `glass`
    /// moves its partials from those of a bar, at 0, to those of a glass.
    Bar { position: f32, glass: f32 },
    /// A plate whose modes are about `spacing_hz` apart.
    Plate { spacing_hz: f32 },
}

impl BodyObject {
    fn is_like(self, other: Self) -> bool {
        core::mem::discriminant(&self) == core::mem::discriminant(&other)
    }
}

/// Small things that lie against the body.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LooseParts {
    /// At most 16; none leaves the rest without meaning.
    pub count: usize,
    /// Mass of each over that of the body.
    pub mass: f32,
    /// How fast they swing back.
    pub return_hz: f32,
    /// How far away they rest, over the way that a blow at full speed moves a mode of
    /// one radian a second.
    pub gap: f32,
    /// How loud their own rattle is.
    pub level: f32,
    /// From dry clicks, 0, to parts that ring as links of a chain do, 1.
    pub ring: f32,
}

/// The body of one voice.
pub struct DrumBody {
    /// Where it hangs on a [`Coupler`], and its mass.
    hang: [f32; MODES],
    mass: f32,
    /// The sample that [`couple`](super::couple) has made.
    made: Option<f32>,
    sample_rate: f32,
    steps: usize,
    step_seconds: f32,
    settings: Option<BodySettings>,
    /// Modes in use, up to a multiple of [`LANES`].
    count: usize,
    modes: Modes,
    bloom: f32,
    points: [[f32; MODES]; BLOOM_POINTS],
    parts: [LoosePart; MAX_LOOSE_PARTS],
    part_count: usize,
    blows: [Option<Blow>; BLOWS],
    /// A hand lies on it.
    damped: bool,
    hand: f32,
    /// The rattle is heard without its lows.
    rattle_low: f32,
    rattle_corner: f32,
    last: f32,
    rest: f32,
    rest_fall: f32,
    /// Brings a full blow to about full scale, whatever the settings.
    gain: f32,
    gain_target: f32,
    gain_share: f32,
    quiet_samples: u32,
    asleep: bool,
}

impl DrumBody {
    pub fn new(sample_rate: f32) -> Self {
        let steps = libm::ceilf(LOWEST_STEP_RATE / sample_rate).max(1.0) as usize;
        let step_seconds = 1.0 / (sample_rate * steps as f32);
        let fall = |seconds: f32, time: f32| libm::expf(-time / seconds);
        Self {
            hang: [0.0; MODES],
            mass: 1.0,
            made: None,
            sample_rate,
            steps,
            step_seconds,
            settings: None,
            count: 0,
            modes: Modes::ZERO,
            bloom: 0.0,
            points: [[0.0; MODES]; BLOOM_POINTS],
            parts: [LoosePart::NONE; MAX_LOOSE_PARTS],
            part_count: 0,
            blows: [None; BLOWS],
            damped: false,
            hand: speed_fall(HAND_SECONDS, step_seconds),
            rattle_low: 0.0,
            // 3.9 kHz.
            rattle_corner: 1.0 - fall(1.0 / (TAU * 3_900.0), step_seconds),
            last: 0.0,
            rest: 0.0,
            rest_fall: fall(REST_SECONDS, 1.0 / sample_rate),
            gain: 1.0,
            gain_target: 1.0,
            gain_share: 1.0 - fall(REST_SECONDS, 1.0 / sample_rate),
            quiet_samples: 0,
            asleep: true,
        }
    }

    /// Strikes it with `speed`, 1 being a full blow, and takes the hand off it. What
    /// rings goes on, unless the object is another one.
    #[control_rate]
    pub fn strike(&mut self, settings: &BodySettings, speed: f32) {
        if self.settings != Some(*settings) {
            self.set(settings);
        }
        self.damped = false;
        self.asleep = false;
        self.quiet_samples = 0;
        let seconds = self.contact_seconds(settings);
        let blow = Blow {
            // Adds up to `speed`.
            force: speed * PI / (2.0 * seconds),
            seconds: 0.0,
            contact_seconds: seconds,
        };
        let age = |blow: &Option<Blow>| blow.map_or(f32::INFINITY, |blow| blow.seconds);
        let oldest = self
            .blows
            .iter_mut()
            .max_by(|one, other| age(one).total_cmp(&age(other)));
        if let Some(slot) = oldest {
            *slot = Some(blow);
        }
    }

    fn contact_seconds(&self, settings: &BodySettings) -> f32 {
        settings.contact_seconds.max(2.0 * self.step_seconds)
    }

    /// Goes on ringing with other settings, without a blow. Nothing happens at rest.
    #[control_rate]
    pub fn retune(&mut self, settings: &BodySettings) {
        if !self.asleep && self.settings != Some(*settings) {
            self.set(settings);
        }
    }

    /// Lays a hand on it until the next blow.
    pub fn damp(&mut self) {
        self.damped = true;
    }

    pub fn is_over(&self) -> bool {
        self.asleep && self.rest == 0.0 && self.made.is_none()
    }

    /// Takes a shape without a blow, so that a [`Coupler`] can move it.
    #[control_rate]
    pub fn prepare(&mut self, settings: &BodySettings) {
        if self.settings != Some(*settings) {
            self.set(settings);
        }
    }

    #[audio_rate]
    pub fn next_sample(&mut self) -> f32 {
        if let Some(made) = self.made.take() {
            return made;
        }
        let output = self.fade_rest();
        if self.asleep {
            return output;
        }
        let mut sum = 0.0;
        for _ in 0..self.steps {
            sum += self.step(None);
        }
        self.finish(output, sum, false)
    }

    /// How many steps a sample has, and how long each is.
    pub(super) fn steps(&self) -> (usize, f32) {
        (self.steps, self.step_seconds)
    }

    /// Starts a sample with a coupler, and wakes if `moving` says that it moves. Returns
    /// what is left of a sound that was cut short.
    #[inline]
    pub(super) fn begin(&mut self, moving: bool) -> f32 {
        if moving && self.settings.is_some() {
            self.asleep = false;
        }
        self.fade_rest()
    }

    #[inline]
    pub(super) fn step_coupled(&mut self, coupler: &mut Coupler) -> f32 {
        if self.asleep {
            0.0
        } else {
            self.step(Some(coupler))
        }
    }

    /// Ends a sample with a coupler.
    #[inline]
    pub(super) fn end(&mut self, rest: f32, sum: f32, moving: bool) {
        self.made = Some(if self.asleep {
            rest
        } else {
            self.finish(rest, sum, moving)
        });
    }

    #[inline]
    fn fade_rest(&mut self) -> f32 {
        let rest = self.rest;
        self.rest *= self.rest_fall;
        if self.rest.abs() < FLOOR {
            self.rest = 0.0;
        }
        rest
    }

    /// Makes the sample of the `sum` of its steps. It stays awake while it is `moved`.
    #[inline]
    fn finish(&mut self, output: f32, sum: f32, moved: bool) -> f32 {
        let heard = sum / self.steps as f32;
        if heard.is_nan() || heard.abs() > RUNAWAY {
            self.stop();
            return output;
        }
        self.gain += self.gain_share * (self.gain_target - self.gain);
        self.last = heard * self.gain;
        if moved || heard.abs() > FLOOR || self.blows.iter().any(Option::is_some) {
            self.quiet_samples = 0;
        } else {
            self.quiet_samples += 1;
            if self.quiet_samples as f32 > QUIET_SECONDS * self.sample_rate {
                self.stop();
            }
        }
        output + heard * self.gain
    }

    /// Silences it at once.
    pub fn stop(&mut self) {
        self.modes.stop();
        self.parts.iter_mut().for_each(LoosePart::settle);
        self.blows = [None; BLOWS];
        self.rattle_low = 0.0;
        self.last = 0.0;
        self.made = None;
        self.asleep = true;
    }

    /// Moves on by one step and returns what is heard of it.
    #[inline]
    fn step(&mut self, coupler: Option<&mut Coupler>) -> f32 {
        let dt = self.step_seconds;
        let count = self.count;
        let modes = &mut self.modes;
        let (way, speed) = (&modes.way[..count], &modes.speed[..count]);
        let stiffness = &modes.stiffness[..count];
        let force = &mut modes.force[..count];

        let mut stretch = 1.0;
        if let Some(settings) = &self.settings
            && settings.tension > 0.0
        {
            stretch += settings.tension * weighted_square(stiffness, way);
        }
        for ((force, stiffness), way) in force.iter_mut().zip(stiffness).zip(way) {
            *force = -stiffness * way * stretch;
        }
        if self.bloom > 0.0 {
            for point in &self.points {
                let point = &point[..count];
                let moved = dot(point, way);
                add_scaled(force, point, -self.bloom * moved * moved * moved);
            }
        }
        if let Some(coupler) = coupler {
            let hang = &self.hang[..count];
            let pull = coupler.pull(dot(hang, way));
            add_scaled(force, hang, -pull / self.mass);
        }
        let hand = if self.damped { self.hand } else { 1.0 };
        let mut rattle = 0.0;
        let mut ringing = 0.0;
        let ring = self
            .settings
            .as_ref()
            .map_or(0.0, |settings| settings.loose.ring);
        for part in &mut self.parts[..self.part_count] {
            let shape = &part.shape[..count];
            let (body_way, body_speed) = (dot(shape, way), dot(shape, speed));
            part.speed *= hand;
            let push = part.push(body_way, body_speed, dt);
            if ring > 0.0 {
                ringing += part.ring(push, hand, dt);
            }
            if push > 0.0 {
                rattle += push;
                add_scaled(force, &part.shape[..count], -push * part.mass);
            }
        }
        for slot in &mut self.blows {
            if let Some(blow) = slot {
                let push = blow.force * F32(PI * blow.seconds / blow.contact_seconds).sin().0;
                add_scaled(force, &modes.strike[..count], push);
                blow.seconds += dt;
                if blow.seconds >= blow.contact_seconds {
                    *slot = None;
                }
            }
        }

        let speeds = modes.speed[..count].iter_mut().zip(&modes.fall[..count]);
        for (((speed, fall), force), way) in speeds.zip(force).zip(&mut modes.way[..count]) {
            *speed = (*speed + dt * *force) * *fall * hand;
            *way += dt * *speed;
        }
        let mut heard = dot(&modes.output[..count], &modes.speed[..count]);
        if let Some(settings) = &self.settings
            && self.part_count > 0
        {
            rattle *= settings.loose.mass;
            self.rattle_low += self.rattle_corner * (rattle - self.rattle_low);
            let clicks = (rattle - self.rattle_low) * RATTLE_GAIN * (1.0 - CLICK_LOSS * ring);
            let links = ringing * settings.loose.mass * RING_GAIN * ring;
            heard += F32((clicks + links) * settings.loose.level).tanh().as_f32();
        }
        heard
    }

    /// Takes the shape that `settings` ask for.
    // Rare: only a blow with other settings than the one before gets here.
    #[control_rate]
    fn set(&mut self, settings: &BodySettings) {
        let before = self.settings.replace(*settings);
        if !before.is_some_and(|before| before.object.is_like(settings.object)) {
            self.rest += self.last;
            self.stop();
        }
        // Always the same chance, so that a knob moves a body and does not swap it.
        let mut random = DspRng::new(BODY_SEED, 7);
        let mut pitches = [0.0; MODES];
        let used = self.set_modes(settings, &mut pitches, &mut random);
        self.count = used.next_multiple_of(LANES);
        for index in 0..MODES {
            let louder = random.f32() < 0.5;
            if index >= used {
                self.modes.clear(index);
                continue;
            }
            let hz = pitches[index];
            // The steps lower the pitch of a high mode. This raises it again.
            let turn = libm::sinf(0.5 * TAU * hz * self.step_seconds);
            let speed = 2.0 / self.step_seconds * turn;
            self.modes.stiffness[index] = speed * speed;
            let above = (hz - pitches[0]) / settings.damping_hz.max(1.0);
            let ring = settings.ring_seconds.max(0.001) / (1.0 + above);
            self.modes.fall[index] = speed_fall(ring, self.step_seconds);
            let sign = match index {
                0 => 1.0,
                _ if louder => -0.8,
                _ => 0.8,
            };
            self.modes.output[index] = sign * libm::powf(hz / pitches[0], settings.tilt);
        }
        self.set_gain(settings, &pitches[..used]);
        self.hang = random_shape(used, &mut DspRng::new(BODY_SEED, 13));
        self.mass = match settings.object {
            BodyObject::Skin { .. } => 1.0,
            BodyObject::Bar { .. } => 0.5,
            BodyObject::Plate { .. } => 0.8,
        };
        let first = self.modes.stiffness[0];
        self.bloom = settings.bloom * first * BLOOM_SPEED * BLOOM_SPEED;
        for point in &mut self.points {
            *point = random_shape(used, &mut random);
        }
        if before.is_none_or(|before| before.loose != settings.loose) || self.asleep {
            self.set_parts(settings, used, &mut random);
        }
    }

    /// Finds how loud a full blow is from how fast it leaves each mode.
    fn set_gain(&mut self, settings: &BodySettings, pitches: &[f32]) {
        let seconds = self.contact_seconds(settings);
        let mut power = 0.0;
        for (index, hz) in pitches.iter().enumerate() {
            let level = self.modes.strike[index] * self.modes.output[index];
            let heard = level * blow_spectrum(hz * seconds);
            power += heard * heard;
        }
        let rattle = if settings.loose.count > 0 {
            RATTLE_PEAK * settings.loose.level
        } else {
            0.0
        };
        let peak = CREST * libm::sqrtf(power);
        self.gain_target = 1.0 / peak.max(rattle).max(QUIETEST_PEAK);
        if self.asleep {
            self.gain = self.gain_target;
        }
    }

    /// Sets the pitches of the modes and how much a blow moves each. Returns how many
    /// there are.
    fn set_modes(
        &mut self,
        settings: &BodySettings,
        pitches: &mut [f32; MODES],
        random: &mut DspRng,
    ) -> usize {
        let highest = HIGHEST_MODE_HZ.min(0.4 * self.sample_rate);
        let lowest = settings.frequency_hz.min(highest);
        let strike = &mut self.modes.strike;
        match settings.object {
            BodyObject::Skin { position } => {
                let position = position.clamp(0.0, 1.0);
                for (index, (order, zero)) in SKIN.into_iter().enumerate() {
                    pitches[index] = lowest * zero / SKIN[0].1;
                    let gain = if order == 0 { 2.2 } else { 3.08 };
                    strike[index] = gain * bessel(order, zero * position);
                }
                below(&pitches[..SKIN_MODES], highest)
            }
            BodyObject::Bar { position, glass } => {
                for index in 0..BAR_MODES {
                    let ratio = BAR[index] + glass * (GLASS[index] - BAR[index]);
                    pitches[index] = lowest * ratio;
                    let angle = PI * (index as f32 + 1.0) * position;
                    strike[index] = 1.2 * libm::sinf(angle) + 0.05;
                }
                below(&pitches[..BAR_MODES], highest)
            }
            BodyObject::Plate { spacing_hz } => {
                for index in 0..MODES {
                    let place = index as f32 + 0.6 * random.f32() * (index.min(1) as f32);
                    // They get further apart, so that they reach the highs.
                    let above = spacing_hz * place * (1.0 + index as f32 / 75.0);
                    pitches[index] = lowest + above;
                    strike[index] = 1.1 * (2.0 * random.f32() - 1.0);
                }
                below(pitches, highest)
            }
        }
    }

    fn set_parts(&mut self, settings: &BodySettings, used: usize, random: &mut DspRng) {
        let loose = settings.loose;
        self.part_count = loose.count.min(MAX_LOOSE_PARTS);
        let mut links = DspRng::new(BODY_SEED, 11);
        for part in &mut self.parts[..self.part_count] {
            let swing = TAU * loose.return_hz * (0.6 + 0.8 * random.f32());
            let contact = TAU * (2_500.0 + 3_500.0 * random.f32());
            let link = TAU * (2_200.0 + 5_000.0 * links.f32());
            *part = LoosePart {
                shape: random_shape(used, random),
                mass: loose.mass,
                way: 0.0,
                speed: 0.0,
                rest: -loose.gap * (0.4 + random.f32()),
                return_stiffness: swing * swing,
                contact_stiffness: contact * contact,
                ring_way: 0.0,
                ring_speed: 0.0,
                ring_stiffness: link * link,
                ring_fall: speed_fall(RING_SECONDS, self.step_seconds),
            };
            part.settle();
        }
    }

    /// Of the modes, with the springs of the tension and the bloom.
    #[cfg(test)]
    fn energy(&self) -> f32 {
        let count = self.count;
        let modes = &self.modes;
        let speed = dot(&modes.speed[..count], &modes.speed[..count]);
        let bent = weighted_square(&modes.stiffness[..count], &modes.way[..count]);
        let tension = self.settings.map_or(0.0, |settings| settings.tension);
        let points = self.points.iter().map(|point| {
            let way = dot(&point[..count], &modes.way[..count]);
            way * way * way * way
        });
        0.5 * (speed + bent)
            + 0.25 * tension * bent * bent
            + 0.25 * self.bloom * points.sum::<f32>()
    }
}

/// Peak of a blow over the root of the power that its modes have together.
const CREST: f32 = 1.8;
/// A blow so soft for its body that it is quieter than this stays quiet.
const QUIETEST_PEAK: f32 = 0.2;
/// Peak of the rattle of loose parts over their level.
const RATTLE_PEAK: f32 = 0.6;
/// Brings the push of the loose parts to the level of the modes.
const RATTLE_GAIN: f32 = 0.012;
/// The same for parts that ring, and how much of the click they lose.
const RING_GAIN: f32 = 5.0;
const CLICK_LOSS: f32 = 0.9;
/// The ring of a part, to 60 dB down.
const RING_SECONDS: f32 = 0.12;
/// Sets how far a plate has to move for its points to harden, in radians a second.
const BLOOM_SPEED: f32 = TAU * 170.0;
const BODY_SEED: u64 = 77;

/// What there is of each mode. Beyond the modes in use all is 0.
struct Modes {
    way: [f32; MODES],
    speed: [f32; MODES],
    force: [f32; MODES],
    stiffness: [f32; MODES],
    /// What a step leaves of the speed.
    fall: [f32; MODES],
    strike: [f32; MODES],
    output: [f32; MODES],
}

impl Modes {
    const ZERO: Self = Self {
        way: [0.0; MODES],
        speed: [0.0; MODES],
        force: [0.0; MODES],
        stiffness: [0.0; MODES],
        fall: [0.0; MODES],
        strike: [0.0; MODES],
        output: [0.0; MODES],
    };

    fn stop(&mut self) {
        self.way = [0.0; MODES];
        self.speed = [0.0; MODES];
    }

    fn clear(&mut self, index: usize) {
        self.way[index] = 0.0;
        self.speed[index] = 0.0;
        self.stiffness[index] = 0.0;
        self.fall[index] = 0.0;
        self.strike[index] = 0.0;
        self.output[index] = 0.0;
    }
}

#[derive(Clone, Copy)]
struct Blow {
    force: f32,
    seconds: f32,
    contact_seconds: f32,
}

/// A small mass that the body throws off.
#[derive(Clone, Copy)]
struct LoosePart {
    /// How much each mode moves the place where it lies.
    shape: [f32; MODES],
    mass: f32,
    way: f32,
    speed: f32,
    rest: f32,
    return_stiffness: f32,
    contact_stiffness: f32,
    ring_way: f32,
    ring_speed: f32,
    ring_stiffness: f32,
    ring_fall: f32,
}

impl LoosePart {
    const NONE: Self = Self {
        shape: [0.0; MODES],
        mass: 0.0,
        way: 0.0,
        speed: 0.0,
        rest: 0.0,
        return_stiffness: 0.0,
        contact_stiffness: 0.0,
        ring_way: 0.0,
        ring_speed: 0.0,
        ring_stiffness: 0.0,
        ring_fall: 0.0,
    };

    /// Lies still against a body at rest.
    fn settle(&mut self) {
        // Where the two springs hold each other.
        let share =
            self.return_stiffness / (self.return_stiffness + self.contact_stiffness).max(1.0);
        self.way = self.rest * share;
        self.speed = 0.0;
        self.ring_way = 0.0;
        self.ring_speed = 0.0;
    }

    /// Moves its own ring on by a step under a push, and returns the speed of it.
    #[inline]
    fn ring(&mut self, push: f32, hand: f32, dt: f32) -> f32 {
        let force = push - self.ring_stiffness * self.ring_way;
        self.ring_speed = (self.ring_speed + dt * force) * self.ring_fall * hand;
        self.ring_way += dt * self.ring_speed;
        self.ring_speed
    }

    /// Moves on by a step, and returns the push of the body on it, over its mass.
    #[inline]
    fn push(&mut self, body_way: f32, body_speed: f32, dt: f32) -> f32 {
        let pressed = body_way - self.way;
        let push = if pressed > 0.0 {
            let loss = 1.0 + 0.15 * (body_speed - self.speed);
            (self.contact_stiffness * pressed * loss).max(0.0)
        } else {
            0.0
        };
        let back = self.return_stiffness * (self.way - self.rest) + 25.0 * self.speed;
        self.speed += dt * (push - back);
        self.way += dt * self.speed;
        push
    }
}

fn random_shape(used: usize, random: &mut DspRng) -> [f32; MODES] {
    core::array::from_fn(|index| {
        // Drawn for every mode, so that their number changes nothing after it.
        let share = 2.0 * random.f32() - 1.0;
        match index {
            0 => 0.8,
            _ if index < used => 1.2 * share,
            _ => 0.0,
        }
    })
}

/// What a step leaves of the speed of a mode that falls by 60 dB in `seconds`. Half of
/// the energy is in the springs, so the speed has to lose twice as much.
fn speed_fall(seconds: f32, step_seconds: f32) -> f32 {
    libm::expf(-2.0 * LN_60_DB * step_seconds / seconds)
}

/// How much a blow in the form of half a sine moves a mode that turns `turns` times
/// while it lasts, over one that is infinitely short.
fn blow_spectrum(turns: f32) -> f32 {
    let below = 1.0 - 4.0 * turns * turns;
    if below.abs() < 1e-3 {
        return PI / 4.0;
    }
    libm::cosf(PI * turns) / below
}

/// How many of these rising pitches are below `highest`, at least one.
fn below(pitches: &[f32], highest: f32) -> usize {
    let used = pitches.iter().take_while(|&&hz| hz <= highest).count();
    used.max(1)
}

/// The Bessel function of the first kind, from its integral.
fn bessel(order: u32, value: f32) -> f32 {
    // Enough for order 7 up to 12, where the terms of a higher order are nothing.
    const POINTS: u32 = 32;
    let terms = (0..POINTS).map(|point| {
        let angle = PI * (point as f32 + 0.5) / POINTS as f32;
        libm::cosf(order as f32 * angle - value * libm::sinf(angle))
    });
    terms.sum::<f32>() / POINTS as f32
}

// The compiler works on several modes at a time only if the sums are apart.

#[inline]
fn dot(one: &[f32], other: &[f32]) -> f32 {
    let mut sums = [0.0; LANES];
    for (one, other) in one
        .as_chunks::<LANES>()
        .0
        .iter()
        .zip(other.as_chunks::<LANES>().0)
    {
        for lane in 0..LANES {
            sums[lane] += one[lane] * other[lane];
        }
    }
    sums.iter().sum()
}

/// The sum of `weights` times the squares of `values`.
#[inline]
fn weighted_square(weights: &[f32], values: &[f32]) -> f32 {
    let mut sums = [0.0; LANES];
    for (weight, value) in weights
        .as_chunks::<LANES>()
        .0
        .iter()
        .zip(values.as_chunks::<LANES>().0)
    {
        for lane in 0..LANES {
            sums[lane] += weight[lane] * value[lane] * value[lane];
        }
    }
    sums.iter().sum()
}

#[inline]
fn add_scaled(sums: &mut [f32], values: &[f32], gain: f32) {
    for (sum, value) in sums.iter_mut().zip(values) {
        *sum += gain * value;
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use crate::dsp::drum::parts::testing::{RATES, partial, rms};

    use super::*;

    const SKIN: BodySettings = BodySettings {
        object: BodyObject::Skin { position: 0.3 },
        frequency_hz: 100.0,
        ring_seconds: 0.8,
        damping_hz: 400.0,
        tilt: 0.0,
        contact_seconds: 0.002,
        tension: 0.0,
        bloom: 0.0,
        loose: LooseParts {
            count: 0,
            mass: 0.0,
            return_hz: 0.0,
            gap: 0.0,
            level: 0.0,
            ring: 0.0,
        },
    };
    const PLATE: BodySettings = BodySettings {
        object: BodyObject::Plate { spacing_hz: 90.0 },
        ring_seconds: 3.0,
        damping_hz: 8_000.0,
        tilt: 0.3,
        contact_seconds: 0.000_3,
        bloom: 3.0,
        ..SKIN
    };
    const WIRES: LooseParts = LooseParts {
        count: 12,
        mass: 0.012,
        return_hz: 45.0,
        gap: 0.000_03,
        level: 1.0,
        ring: 0.0,
    };

    #[test]
    fn it_rings_at_its_pitch_and_as_long_at_every_rate() {
        for rate in RATES {
            let played = strike(SKIN, rate, 1.0, 1.0);
            let at = |hz, from| partial(&played, hz, rate, from, 0.2);
            assert!(
                at(100.0, 0.2) > 5.0 * at(85.0, 0.2).max(at(115.0, 0.2)),
                "{rate}"
            );
            // 60 dB in 0.8 s are 30 dB in 0.4 s.
            let fall = 20.0 * (at(100.0, 0.2) / at(100.0, 0.6)).log10();
            assert!((fall - 30.0).abs() < 1.0, "{rate}: {fall} dB");
        }
    }

    #[test]
    fn a_high_bar_is_in_tune_too() {
        for rate in RATES {
            let settings = BodySettings {
                object: BodyObject::Bar {
                    position: 0.2,
                    glass: 0.0,
                },
                frequency_hz: 2_000.0,
                contact_seconds: 0.000_1,
                damping_hz: 20_000.0,
                ..SKIN
            };
            let played = strike(settings, rate, 1.0, 1.0);
            let hz = 2_000.0 * BAR[2];
            let at = |hz| partial(&played, hz, rate, 0.02, 0.2);
            assert!(at(hz) > 3.0 * at(hz - 15.0).max(at(hz + 15.0)), "{rate}");
        }
    }

    #[test]
    fn a_hard_blow_on_a_tense_skin_starts_sharp() {
        let settings = BodySettings {
            object: BodyObject::Skin { position: 0.0 },
            tension: 2.0,
            damping_hz: 60.0,
            ..SKIN
        };
        let rate = 48_000.0;
        let crossings = |speed| {
            let played = strike(settings, rate, speed, 0.1);
            let pairs = played.windows(2);
            pairs.filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count()
        };
        assert!(crossings(1.3) > crossings(0.1) + 1);
    }

    #[test]
    fn a_hard_blow_opens_a_plate() {
        let rate = 48_000.0;
        // Share of the highs a little after the blow.
        let highs = |speed: f32| {
            let settings = BodySettings {
                contact_seconds: 0.002,
                ..PLATE
            };
            let played = strike(settings, rate, speed, 0.3);
            let part = &played[2_400..14_400];
            let steps: Vec<f32> = part.windows(2).map(|pair| pair[1] - pair[0]).collect();
            rms(&steps) / rms(part)
        };
        assert!(
            highs(1.3) > 1.2 * highs(0.05),
            "{} {}",
            highs(1.3),
            highs(0.05)
        );
    }

    #[test]
    fn nothing_adds_energy() {
        for (name, settings) in [
            (
                "tension",
                BodySettings {
                    tension: 4.0,
                    ..SKIN
                },
            ),
            (
                "bloom",
                BodySettings {
                    bloom: 6.0,
                    ..PLATE
                },
            ),
        ] {
            let mut body = DrumBody::new(48_000.0);
            for _ in 0..30 {
                body.strike(&settings, 1.3);
                (0..400).for_each(|_| _ = body.next_sample());
            }
            let mut before = body.energy();
            assert!(before.is_finite() && before > 0.0, "{name}");
            for block in 0..100 {
                (0..240).for_each(|_| _ = body.next_sample());
                let energy = body.energy();
                // The steps move it a little up and down.
                assert!(energy < 1.02 * before, "{name}, {block}: {before} {energy}");
                before = energy;
            }
        }
    }

    #[test]
    fn wires_rattle_and_come_to_rest() {
        let settings = BodySettings {
            loose: WIRES,
            ..SKIN
        };
        for rate in RATES {
            let mut body = DrumBody::new(rate);
            body.strike(&settings, 1.0);
            let played: Vec<f32> = (0..(0.1 * rate) as usize)
                .map(|_| body.next_sample())
                .collect();
            let steps = |played: &[f32]| {
                let steps: Vec<f32> = played.windows(2).map(|pair| pair[1] - pair[0]).collect();
                rms(&steps)
            };
            assert!(
                steps(&played) > 3.0 * steps(&strike(SKIN, rate, 1.0, 0.1)),
                "{rate}"
            );
            (0..(4.0 * rate) as usize).for_each(|_| _ = body.next_sample());
            assert!(body.is_over(), "{rate}");
        }
    }

    #[test]
    fn a_hand_stops_it_until_the_next_blow() {
        let mut body = DrumBody::new(48_000.0);
        let play = |body: &mut DrumBody| {
            let played: Vec<f32> = (0..4_800).map(|_| body.next_sample()).collect();
            rms(&played)
        };
        body.strike(&PLATE, 1.0);
        let open = play(&mut body);
        body.damp();
        play(&mut body);
        assert!(play(&mut body) < 0.01 * open);
        body.strike(&PLATE, 1.0);
        assert!(play(&mut body) > 0.5 * open);
    }

    #[test]
    fn links_ring_where_wires_click() {
        // How far the peaks of the highs stand out of them.
        let crest = |ring| {
            let loose = LooseParts {
                count: 10,
                mass: 0.05,
                return_hz: 10.0,
                gap: 0.000_01,
                level: 1.5,
                ring,
            };
            let mut body = DrumBody::new(48_000.0);
            body.strike(&BodySettings { loose, ..SKIN }, 1.0);
            let played: Vec<f32> = (0..9_600).map(|_| body.next_sample()).collect();
            let highs = played.windows(3).map(|at| at[0] - 2.0 * at[1] + at[2]);
            let (peak, power) = highs.fold((0.0_f32, 0.0), |(peak, power), high| {
                (peak.max(high.abs()), power + high * high)
            });
            peak / libm::sqrtf(power / 9_600.0)
        };
        assert!(
            crest(1.0) < 0.7 * crest(0.0),
            "{} {}",
            crest(1.0),
            crest(0.0)
        );
    }

    #[test]
    fn it_takes_another_pitch_without_a_blow() {
        let rate = 48_000.0;
        let mut body = DrumBody::new(rate);
        let higher = BodySettings {
            frequency_hz: 150.0,
            ..SKIN
        };
        body.retune(&higher);
        assert!(body.is_over());
        body.strike(&SKIN, 1.0);
        (0..4_800).for_each(|_| _ = body.next_sample());
        body.retune(&higher);
        let played: Vec<f32> = (0..14_400).map(|_| body.next_sample()).collect();
        let at = |hz| partial(&played, hz, rate, 0.0, 0.25);
        assert!(at(150.0) > 5.0 * at(100.0), "{} {}", at(150.0), at(100.0));
    }

    #[test]
    fn another_object_takes_over_without_a_step() {
        let mut body = DrumBody::new(48_000.0);
        body.strike(&SKIN, 1.0);
        let mut last = 0.0;
        let mut largest: f32 = 0.0;
        for _ in 0..1_000 {
            let sample = body.next_sample();
            largest = largest.max((sample - last).abs());
            last = sample;
        }
        body.strike(&PLATE, 0.0);
        assert!((body.next_sample() - last).abs() < 2.0 * largest);
    }

    #[test]
    fn the_bessel_function_is_right() {
        for (order, value, expected) in [
            (0, 0.0, 1.0),
            (0, 1.0, 0.765_198),
            (1, 2.0, 0.576_725),
            (7, 11.0, 0.018_376),
            (2, 11.619_8, 0.0),
        ] {
            let found = bessel(order, value);
            assert!(
                (found - expected).abs() < 1e-4,
                "J{order}({value}) = {found}"
            );
        }
    }

    fn strike(settings: BodySettings, rate: f32, speed: f32, seconds: f32) -> Vec<f32> {
        let mut body = DrumBody::new(rate);
        body.strike(&settings, speed);
        (0..(seconds * rate) as usize)
            .map(|_| body.next_sample())
            .collect()
    }
}
