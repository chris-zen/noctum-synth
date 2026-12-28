//! What the tests of the instrument share.

// Each test file uses its own part of these.
#![allow(dead_code)]

use std::ops::{Deref, DerefMut};

use noctum_core::{
    ControlMessage,
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
};
use noctum_selkie::{
    ExciterEngine, GlobalParam, Patch, ResonatorEngine, SynthEngine, delay_memory_len,
};

pub fn combinations() -> impl Iterator<Item = (ExciterEngine, ResonatorEngine)> {
    ExciterEngine::ALL.into_iter().flat_map(|exciter| {
        ResonatorEngine::ALL
            .into_iter()
            .map(move |resonator| (exciter, resonator))
    })
}

pub fn patch(exciter: ExciterEngine, resonator: ResonatorEngine) -> Patch {
    let mut patch = Patch::default();
    patch.exciter.engine = exciter;
    patch.resonator.engine = resonator;
    patch
}

pub fn engine(sample_rate: f32, patch: &Patch) -> TestEngine {
    let memory = vec![0.0; delay_memory_len(sample_rate)];
    let mut engine = SynthEngine::new(sample_rate, memory).unwrap();
    engine.apply_patch(patch);
    TestEngine {
        engine,
        sample_rate,
    }
}

/// An engine that knows its sample rate, to render seconds.
pub struct TestEngine {
    engine: SynthEngine<Vec<f32>>,
    sample_rate: f32,
}

impl Deref for TestEngine {
    type Target = SynthEngine<Vec<f32>>;

    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}

impl DerefMut for TestEngine {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.engine
    }
}

/// An engine at 48 kHz that follows MIDI clock, and time in microseconds for its ticks.
pub struct Clocked {
    pub engine: TestEngine,
    micros: u64,
}

impl Clocked {
    pub fn new(patch: &Patch) -> Self {
        let mut engine = engine(48_000.0, patch);
        engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
        Self { engine, micros: 0 }
    }

    /// Ticks at `bpm` for `seconds`, rendering between them.
    pub fn run(&mut self, bpm: f32, seconds: f32) -> Vec<f32> {
        let interval = 60.0 / (24.0 * bpm);
        let ticks = (seconds / interval).round() as usize;
        let mut samples = Vec::new();
        for _ in 0..ticks {
            self.micros += (interval * 1e6) as u64;
            self.engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: self.micros,
                },
            ));
            samples.extend(render(&mut self.engine, interval));
        }
        samples
    }
}

pub fn render(engine: &mut TestEngine, seconds: f32) -> Vec<f32> {
    let mut samples = vec![0.0; (seconds * engine.sample_rate) as usize];
    engine.process_interleaved(&mut samples, 1);
    samples
}

/// Largest magnitude; infinite if a sample is not a number.
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, sample| {
        if sample.is_finite() {
            f32::max(peak, sample.abs())
        } else {
            f32::INFINITY
        }
    })
}

/// Mean power in dB.
pub fn level(samples: &[f32]) -> f32 {
    let power: f32 = samples.iter().map(|sample| sample * sample).sum();
    10.0 * (power / samples.len() as f32).max(1e-12).log10()
}

/// Largest step from one sample to the next.
pub fn steepest(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

/// Largest second difference: small for a smooth wave, large at a step.
pub fn roughness(samples: &[f32]) -> f32 {
    samples
        .windows(3)
        .map(|s| (s[0] - 2.0 * s[1] + s[2]).abs())
        .fold(0.0, f32::max)
}

/// Fails if a stretch of 2 ms is much rougher than those a little before and after
/// it, as a click is and a sweep is not.
pub fn assert_no_spike(samples: &[f32], sample_rate: f32, name: impl Fn() -> String) {
    let largest = peak(samples);
    let stretch = (0.002 * sample_rate) as usize;
    let parts: Vec<f32> = samples.chunks_exact(stretch).map(roughness).collect();
    for around in parts.windows(7) {
        let steady = [0, 1, 5, 6].map(|index| around[index]);
        let steady = steady.into_iter().fold(0.0, f32::max);
        assert!(
            around[3] < 2.0 * steady + 0.02 * largest,
            "{}: {} next to {steady}",
            name(),
            around[3]
        );
    }
}

/// Cents from `expected` to the strongest frequency within a semitone.
pub fn cents_off(samples: &[f32], expected: f32, sample_rate: f32) -> f32 {
    let power = |cents: f32| {
        let hertz = f64::from(expected) * (f64::from(cents) / 1200.0).exp2();
        let step = std::f64::consts::TAU * hertz / f64::from(sample_rate);
        let window = std::f64::consts::TAU / samples.len() as f64;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            let index = index as f64;
            let level = f64::from(*sample) * (0.5 - 0.5 * (window * index).cos());
            let (sin, cos) = (step * index).sin_cos();
            real += level * cos;
            imaginary += level * sin;
        }
        real * real + imaginary * imaginary
    };
    let strongest = |centre: f32, step: f32| {
        (-10..=10)
            .map(|offset| centre + step * offset as f32)
            .map(|cents| (cents, power(cents)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(centre, |(cents, _)| cents)
    };
    strongest(strongest(0.0, 10.0), 1.0)
}

/// Numbers from 0 to 1, the same in every run.
pub struct Random(pub u32);

impl Random {
    pub fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
}

/// Frequency of a wave that rises through zero once per period.
pub fn average_hz(samples: &[f32], sample_rate: f32) -> f32 {
    let periods = samples
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count();
    periods as f32 * sample_rate / samples.len() as f32
}
