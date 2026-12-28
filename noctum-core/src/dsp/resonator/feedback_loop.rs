//! What the resonators with a wave that runs round a delay line share: the string,
//! the comb and the tube.

use noctum_placement::control_rate;

use crate::{
    dsp::{exciter::Excitation, linear_ramp::LinearRamp, resonator::ring_factor},
    math::{F32, TAU},
};

/// Samples the interpolation reads beyond the delay, and one to spare.
pub(super) const READ_MARGIN: usize = 4;
pub(super) const MIN_DELAY_SAMPLES: f32 = 2.0;
/// One allpass sets the fraction of the delay of a shorter period, since
/// interpolation would soon damp such high notes.
pub(super) const SHORT_PERIOD_SAMPLES: f32 = 12.0;
/// Highest note, as a share of the sample rate: three samples per period.
pub(super) const MAX_FREQUENCY: f32 = 0.33;
/// A larger change of the delay, as a ratio, fades from one length to the other
/// instead of gliding, which would sweep the wave through all in between.
pub(super) const MAX_GLIDE: f32 = 0.03;
pub(super) const LENGTH_FADE_SECONDS: f32 = 0.004;
const INPUT_GAIN: f32 = 0.7;
/// The interpolation delays waves of a shorter period, in samples, by an amount
/// worth correcting.
const CORRECTED_PERIOD: f32 = 64.0;
/// The most that a constant offset in the loop may outlast the note: the
/// lowpass does not damp it, unlike every partial.
const MAX_OFFSET_RING: f32 = 2.0;
/// Keeps the loop stable however long the ring.
const MAX_FEEDBACK: f32 = 0.999_95;
/// A burst much shorter than a period is not made up for beyond this.
const MAX_BURST_GAIN: f32 = 2.5;
/// Loss per period below which a held input is not turned down further.
const MIN_LOSS: f32 = 0.001;

/// The one-pole lowpass in the loop, and what it does to the note.
pub(super) struct LoopLowpass {
    pub coefficient: f32,
    pub gain: f32,
    /// In samples.
    pub delay: f32,
}

impl LoopLowpass {
    /// `sin` and `angle` are those of the [`rotation`](super::rotation) at the
    /// frequency of the note.
    #[control_rate]
    pub(super) fn new(cutoff_hz: f32, sample_rate: f32, sin: f32, angle: f32) -> Self {
        let half_sin = F32(0.5 * angle).accurate_sin_cos().0.as_f32();
        let coefficient = -libm::expm1f(-TAU * cutoff_hz / sample_rate);
        // Its response at the fundamental, with `turn` for `1 - cos`: without a
        // difference of nearly equal numbers when the corner is low.
        let pole = 1.0 - coefficient;
        let turn = 2.0 * half_sin * half_sin;
        Self {
            coefficient,
            gain: coefficient
                / F32(coefficient * coefficient + 2.0 * pole * turn)
                    .sqrt()
                    .as_f32(),
            delay: libm::atan2f(pole * sin, coefficient + pole * turn) / angle,
        }
    }
}

/// The feedback with which a loop of `round_seconds` rings as asked. It makes up
/// for the loss of the lowpass at the fundamental.
#[inline]
pub(super) fn loop_feedback(round_seconds: f32, ring_seconds: f32, lowpass_gain: f32) -> f32 {
    let per_round = ring_factor(round_seconds, ring_seconds);
    (per_round / lowpass_gain)
        .min(ring_factor(round_seconds, MAX_OFFSET_RING * ring_seconds))
        .min(MAX_FEEDBACK)
}

/// The delay to ask of
/// [`DelayLine::read_hermite`](crate::dsp::effects::DelayLine::read_hermite) for
/// one of `delay` samples in a loop tuned to `period`.
#[inline]
pub(super) fn interpolated_delay(delay: f32, period: f32, angle: f32) -> f32 {
    if period < CORRECTED_PERIOD {
        hermite_setting(delay, angle)
    } else {
        delay
    }
}

/// A delay of whole samples, and the coefficient of the allpass that adds what is
/// missing to `around`.
#[control_rate]
pub(super) fn delay_with_allpass(around: f32, angle: f32) -> (f32, f32) {
    let delay = (around - 0.5) as u32 as f32;
    let fraction = around - delay;
    let sine = |turn: f32| F32(0.5 * turn * angle).accurate_sin_cos().0.as_f32();
    (delay, sine(1.0 - fraction) / sine(1.0 + fraction))
}

/// The allpass of [`delay_with_allpass`]. It goes right after the read from the
/// delay line, so that a fade from or to a read without one takes it along: by
/// the time it is heard it has settled.
pub(super) struct FractionAllpass {
    state: f32,
    coefficient: LinearRamp,
}

impl FractionAllpass {
    pub(super) fn new() -> Self {
        Self {
            state: 0.0,
            coefficient: LinearRamp::new(0.0),
        }
    }

    /// Starts as if a slow wave, now at `wave`, had passed through it all along.
    #[inline]
    pub(super) fn start(&mut self, coefficient: f32, wave: f32) {
        self.state = (1.0 - coefficient) * wave;
        self.coefficient.set_target(coefficient, 0);
    }

    #[inline]
    pub(super) fn set_target(&mut self, coefficient: f32, samples: u32) {
        self.coefficient.set_target(coefficient, samples);
    }

    pub(super) fn clear(&mut self) {
        self.state = 0.0;
    }

    #[inline(always)]
    pub(super) fn next(&mut self, wave: f32) -> f32 {
        let coefficient = self.coefficient.next();
        let output = coefficient * wave + self.state;
        self.state = wave - coefficient * output;
        output
    }

    /// The mix of a new and an old read, `old_share` of the latter, of which
    /// those that are said to have the allpass pass through it.
    #[inline(always)]
    pub(super) fn fade(
        &mut self,
        (mut new, new_has_allpass): (f32, bool),
        (mut old, old_has_allpass): (f32, bool),
        old_share: f32,
    ) -> f32 {
        if new_has_allpass && !old_has_allpass {
            new = self.next(new);
        } else if old_has_allpass && !new_has_allpass {
            old = self.next(old);
        }
        let mixed = new + old_share * (old - new);
        if new_has_allpass && old_has_allpass {
            self.next(mixed)
        } else {
            mixed
        }
    }
}

/// How much of each part of the excitation enters the loop.
#[derive(Clone, Copy, Default)]
pub(super) struct InputGains<T> {
    tonal_burst: T,
    tonal_held: T,
    noise_burst: T,
    pub(super) noise_held: T,
}

impl InputGains<f32> {
    /// What a wave of a level settles at, or peaks at for a burst, is about the
    /// same for all four: noise adds up by power and a held input until it makes
    /// up for the loss. `loss` is per round, and `burst_rounds` how many rounds
    /// a burst lasts.
    #[inline]
    pub(super) fn new(loss: f32, burst_rounds: f32) -> Self {
        Self::for_loss(loss.max(MIN_LOSS), burst_rounds)
    }

    /// As [`Self::new`] for rounds that take only `share` of a period, so that a
    /// period loses no less.
    #[inline]
    pub(super) fn new_for_share(loss: f32, burst_rounds: f32, share: f32) -> Self {
        Self::for_loss(loss.max(share * MIN_LOSS), burst_rounds)
    }

    #[inline(always)]
    fn for_loss(loss: f32, burst_rounds: f32) -> Self {
        let burst_loss = loss + 1.0 / burst_rounds;
        Self {
            tonal_burst: burst_loss.min(MAX_BURST_GAIN),
            tonal_held: loss,
            noise_burst: F32((2.0 * burst_loss).min(MAX_BURST_GAIN)).sqrt().as_f32(),
            noise_held: F32(loss).sqrt().as_f32(),
        }
    }

    #[inline]
    pub(super) fn of(&self, excitation: Excitation) -> f32 {
        let Excitation { tonal, noise } = excitation;
        INPUT_GAIN
            * (self.tonal_burst * tonal.burst
                + self.tonal_held * tonal.held
                + self.noise_burst * noise.burst
                + self.noise_held * noise.held)
    }
}

impl InputGains<LinearRamp> {
    pub(super) fn set_target(&mut self, gains: &InputGains<f32>, samples: u32) {
        self.tonal_burst.set_target(gains.tonal_burst, samples);
        self.tonal_held.set_target(gains.tonal_held, samples);
        self.noise_burst.set_target(gains.noise_burst, samples);
        self.noise_held.set_target(gains.noise_held, samples);
    }

    #[inline]
    pub(super) fn next(&mut self) -> InputGains<f32> {
        InputGains {
            tonal_burst: self.tonal_burst.next(),
            tonal_held: self.tonal_held.next(),
            noise_burst: self.noise_burst.next(),
            noise_held: self.noise_held.next(),
        }
    }
}

/// The delay to ask of the interpolation so that a wave that turns by
/// `angle` per sample is held back by `delay` samples.
#[control_rate]
fn hermite_setting(delay: f32, angle: f32) -> f32 {
    let (sin, cos) = F32(angle).accurate_sin_cos();
    let (sin, cos) = (sin.as_f32(), cos.as_f32());
    let (sin2, cos2) = (2.0 * sin * cos, 2.0 * cos * cos - 1.0);
    let actual = |setting: f32| {
        let whole = setting as u32 as f32;
        let t = setting - whole;
        let (t2, t3) = (t * t, t * t * t);
        // Weights of the four samples, the first one ahead of `whole`.
        let w0 = -0.5 * t + t2 - 0.5 * t3;
        let w1 = 1.0 - 2.5 * t2 + 1.5 * t3;
        let w2 = 0.5 * t + 2.0 * t2 - 1.5 * t3;
        let w3 = 0.5 * (t3 - t2);
        let real = (w0 + w2) * cos + w1 + w3 * cos2;
        let lag = (w2 - w0) * sin + w3 * sin2;
        whole + libm::atan2f(lag, real) / angle
    };
    // It grows with the setting, steeply in places, so halve the range.
    let (mut low, mut high) = (delay - 0.5, delay + 0.5);
    for _ in 0..12 {
        let middle = 0.5 * (low + high);
        if actual(middle) < delay {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}
