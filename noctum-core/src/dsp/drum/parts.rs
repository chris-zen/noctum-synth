//! What the drums are made of.

use crate::{
    dsp::rng::DspRng,
    math::{F32, PI, TAU},
};

/// An envelope under this, 100 dB down, is over.
pub(super) const SILENCE: f32 = 1e-5;
/// Highest corner of a filter, as a share of the sample rate.
const MAX_CORNER: f32 = 0.45;
/// Partials of a wave stay below this, or below 0.4 of the sample rate.
const HIGHEST_PARTIAL_HZ: f32 = 18_000.0;

/// A level that falls to 1/e in a given time.
#[derive(Clone, Copy)]
pub(super) struct Decay {
    level: f32,
    fall: f32,
}

impl Decay {
    pub fn new(level: f32, seconds: f32, sample_rate: f32) -> Self {
        let samples = (seconds * sample_rate).max(1.0);
        Self {
            level,
            fall: F32(-1.0 / samples).exp().as_f32(),
        }
    }

    /// The level now, before it falls on.
    #[inline]
    pub fn next(&mut self) -> f32 {
        let level = self.level;
        self.level *= self.fall;
        level
    }

    /// Goes back up to `level`, if it is below.
    pub fn raise_to(&mut self, level: f32) {
        self.level = self.level.max(level);
    }

    pub fn is_over(&self) -> bool {
        self.level < SILENCE
    }
}

/// A rise from 0 to 1 in a straight line, against clicks.
#[derive(Clone, Copy)]
pub(super) struct Rise {
    level: f32,
    step: f32,
}

impl Rise {
    pub fn new(seconds: f32, sample_rate: f32) -> Self {
        Self {
            level: 0.0,
            step: 1.0 / (seconds * sample_rate).max(1.0),
        }
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        let level = self.level;
        self.level = (level + self.step).min(1.0);
        level
    }

    pub fn is_up(&self) -> bool {
        self.level >= 1.0
    }
}

/// A phase in radians.
#[derive(Clone, Copy)]
pub(super) struct Phase {
    phase: f32,
    step_per_hz: f32,
}

impl Phase {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            phase: 0.0,
            step_per_hz: TAU / sample_rate,
        }
    }

    /// Moves on by a sample at `hz` and returns the phase there.
    #[inline]
    pub fn next(&mut self, hz: f32) -> f32 {
        self.phase += hz * self.step_per_hz;
        if self.phase >= TAU {
            self.phase -= TAU * F32(self.phase / TAU).floor().as_f32();
        }
        self.phase
    }
}

/// A sine with the odd partials of a square wave, as loud as `amount` times theirs.
#[derive(Clone, Copy)]
pub(super) struct OddPartials {
    highest_hz: f32,
}

impl OddPartials {
    /// The last partial that a wave can have.
    const LAST: u32 = 39;

    pub fn new(sample_rate: f32) -> Self {
        Self {
            highest_hz: HIGHEST_PARTIAL_HZ.min(0.4 * sample_rate),
        }
    }

    #[inline]
    pub fn at(self, phase: f32, hz: f32, amount: f32) -> f32 {
        let (sin, cos) = F32(phase).sin_cos();
        let (sin, cos) = (sin.as_f32(), cos.as_f32());
        if amount <= 0.0 {
            return sin;
        }
        // sin((n + 2)x) = 2 cos(2x) sin(nx) - sin((n - 2)x)
        let twice = 2.0 * (2.0 * cos * cos - 1.0);
        let (mut before, mut partial) = (-sin, sin);
        let mut sum = 0.0;
        let mut number = 3;
        while number <= Self::LAST && number as f32 * hz < self.highest_hz {
            (before, partial) = (partial, twice * partial - before);
            sum += partial / number as f32;
            number += 2;
        }
        sin + amount * sum
    }
}

/// White noise from -1 to 1.
#[inline]
pub(super) fn noise(random: &mut DspRng) -> f32 {
    2.0 * random.f32() - 1.0
}

/// A linear state-variable filter of two poles, after Zavalishin.
#[derive(Clone, Copy)]
pub(super) struct TwoPole {
    corner: f32,
    damping: f32,
    gain: f32,
    states: [f32; 2],
}

/// The outputs of a [`TwoPole`]. The band has unit gain at the corner.
#[derive(Clone, Copy)]
pub(super) struct Bands {
    pub low: f32,
    pub band: f32,
    pub high: f32,
}

impl TwoPole {
    /// `damping` is 1/Q.
    pub fn new(corner_hz: f32, damping: f32, sample_rate: f32) -> Self {
        let mut filter = Self {
            corner: 0.0,
            damping,
            gain: 0.0,
            states: [0.0; 2],
        };
        filter.set(corner_hz, damping, sample_rate);
        filter
    }

    /// Moves the corner and keeps what rings.
    pub fn set(&mut self, corner_hz: f32, damping: f32, sample_rate: f32) {
        let share = (corner_hz / sample_rate).clamp(1e-5, MAX_CORNER);
        self.corner = libm::tanf(PI * share);
        self.damping = damping;
        self.gain = 1.0 / (1.0 + self.corner * (self.corner + damping));
    }

    #[inline]
    pub fn next(&mut self, input: f32) -> Bands {
        let [band_state, low_state] = self.states;
        let high = (input - band_state * (self.corner + self.damping) - low_state) * self.gain;
        let band = self.corner * high + band_state;
        let low = self.corner * band + low_state;
        self.states = [self.corner * high + band, self.corner * band + low];
        Bands {
            low,
            band: band * self.damping,
            high,
        }
    }
}

#[cfg(test)]
pub(super) mod testing {
    extern crate std;

    use std::vec::Vec;

    pub const RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];

    /// Plays `next` until `is_over`, which has to come within `seconds`.
    pub fn play<T>(
        drum: &mut T,
        next: fn(&mut T) -> f32,
        is_over: fn(&T) -> bool,
        sample_rate: f32,
        seconds: f32,
    ) -> Vec<f32> {
        let mut played = Vec::new();
        while !is_over(drum) {
            let sample = next(drum);
            assert!(sample.is_finite() && sample.abs() < 20.0, "{sample}");
            played.push(sample);
            assert!(played.len() as f32 <= seconds * sample_rate, "it goes on");
        }
        played
    }

    /// Amplitude of the partial at `hz`, over the time from `from` for `seconds`.
    pub fn partial(samples: &[f32], hz: f32, sample_rate: f32, from: f32, seconds: f32) -> f32 {
        let start = (from * sample_rate) as usize;
        let count = (seconds * sample_rate) as usize;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (index, sample) in samples[start..start + count].iter().enumerate() {
            let turn = index as f64 / count as f64;
            let window = 0.5 - 0.5 * (turn * std::f64::consts::TAU).cos();
            let angle =
                std::f64::consts::TAU * f64::from(hz) * index as f64 / f64::from(sample_rate);
            re += f64::from(*sample) * window * angle.cos();
            im += f64::from(*sample) * window * angle.sin();
        }
        (4.0 * (re * re + im * im).sqrt() / count as f64) as f32
    }

    pub fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }
}
