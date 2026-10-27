//! Low-frequency oscillators for periodic modulation.

use crate::{
    dsp::{parameter_smoother::WideParameterSmoother, rng::DspRng},
    math::{WideF32, vector::Vectorised},
};

/// Minimum LFO rate in Hz.
pub const MIN_LFO_RATE_HZ: f32 = 0.022;
/// Maximum LFO rate in Hz.
pub const MAX_LFO_RATE_HZ: f32 = 500.0;
/// Lowest internal rate required by 30 BPM, half-note clock, 32-step sync.
pub(crate) const MIN_SYNCED_LFO_RATE_HZ: f32 = 1.0 / 128.0;
const LFO_SMOOTHING_SECONDS: f32 = 0.005;

/// LFO waveform shape.
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LfoWaveform {
    Triangle,
    Saw,
    ReverseSaw,
    Square,
    SampleAndHold,
}

impl LfoWaveform {
    pub fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Saw,
            2 => Self::ReverseSaw,
            3 => Self::Square,
            4 => Self::SampleAndHold,
            _ => Self::Triangle,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Triangle => 0,
            Self::Saw => 1,
            Self::ReverseSaw => 2,
            Self::Square => 3,
            Self::SampleAndHold => 4,
        }
    }
}

/// LFOs with per-element rate, depth, phase, and key sync, one per element of a
/// vector of `N` registers.
///
/// The sample-and-hold stream of an element is seeded by the element's global
/// voice index, so a voice gets the same random values whichever block, register
/// or lane it sits in.
pub struct Lfo<const N: usize> {
    phase: Vectorised<WideF32, N>,
    phase_uniform: bool,
    phase_inc: Vectorised<WideF32, N>,
    phase_inc_uniform: bool,
    waveform: LfoWaveform,
    key_sync: bool,
    depth: Vectorised<WideF32, N>,
    sample_and_hold: Vectorised<WideF32, N>,
    rng: [[DspRng; WideF32::LANES]; N],
    sample_rate: f32,
    output: WideParameterSmoother<N>,
}

impl<const N: usize> Default for Lfo<N> {
    fn default() -> Self {
        Self::new(crate::DEFAULT_SAMPLE_RATE)
    }
}

impl<const N: usize> Lfo<N> {
    /// An LFO for the first voices, with random role 0.
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0, 0)
    }

    /// Seeds element `i` for voice `first_voice + i`; `role` tells the voice's
    /// random streams apart.
    pub(crate) fn new_seeded(sample_rate: f32, first_voice: usize, role: usize) -> Self {
        let mut lfo = Self {
            phase: Vectorised::ZERO,
            phase_uniform: true,
            phase_inc: Vectorised::ZERO,
            phase_inc_uniform: true,
            waveform: LfoWaveform::Triangle,
            key_sync: true,
            depth: Vectorised::ZERO,
            sample_and_hold: Vectorised::ZERO,
            rng: core::array::from_fn(|register| {
                core::array::from_fn(|lane| {
                    DspRng::for_voice(first_voice + register * WideF32::LANES + lane, role)
                })
            }),
            sample_rate,
            output: WideParameterSmoother::with_euler_coefficient(
                0.0,
                sample_rate,
                LFO_SMOOTHING_SECONDS,
            ),
        };
        lfo.set_rate_hz(MIN_LFO_RATE_HZ);
        lfo.refresh_sample_and_hold();
        lfo
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sample_rate = sample_rate.max(1.0);
        self.phase_inc *= Vectorised::splat(self.sample_rate / sample_rate);
        self.sample_rate = sample_rate;
        self.output.set_sample_rate(sample_rate);
    }

    pub fn set_rate_hz(&mut self, rate_hz: f32) {
        self.set_rate_hz_lanes(Vectorised::splat(rate_hz));
    }

    pub fn set_rate_hz_lanes(&mut self, rate_hz: Vectorised<WideF32, N>) {
        let rate_hz = rate_hz.clamp(
            Vectorised::splat(MIN_SYNCED_LFO_RATE_HZ),
            Vectorised::splat(MAX_LFO_RATE_HZ),
        );
        self.phase_inc = rate_hz * Vectorised::splat(1.0 / self.sample_rate.max(1.0));
        self.phase_inc_uniform = self.phase_inc.uniform_value().is_some();
    }

    pub fn set_depth(&mut self, depth: f32) {
        self.set_depth_lanes(Vectorised::splat(depth));
    }

    pub fn set_depth_lanes(&mut self, depth: Vectorised<WideF32, N>) {
        self.depth = depth.clamp(Vectorised::ZERO, Vectorised::splat(1.0));
    }

    pub fn set_waveform(&mut self, waveform: LfoWaveform) {
        self.waveform = waveform;
    }

    pub fn set_key_sync(&mut self, key_sync: bool) {
        self.key_sync = key_sync;
    }

    pub fn key_sync(&self) -> bool {
        self.key_sync
    }

    pub fn reset_all(&mut self) {
        self.phase = Vectorised::ZERO;
        self.phase_uniform = true;
        self.output.snap_all(0.0);
        if self.waveform == LfoWaveform::SampleAndHold {
            self.refresh_sample_and_hold();
        }
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.phase = self.phase.replace_lane(lane, 0.0);
        self.output.snap_lane(lane, 0.0);
        self.phase_uniform = self.phase.uniform_value().is_some();

        if self.waveform == LfoWaveform::SampleAndHold {
            let register = lane / WideF32::LANES;
            let in_register = lane - register * WideF32::LANES;
            let value = bipolar_random(&mut self.rng[register][in_register]);
            self.sample_and_hold = self.sample_and_hold.replace_lane(lane, value);
        }
    }

    pub fn render_audio(&mut self) -> Vectorised<WideF32, N> {
        let raw = self.raw_output() * self.depth;
        let output = self.output.next_toward(raw);
        self.advance();
        output
    }

    /// Advances phase without evaluating the waveform. This preserves latent
    /// phase and sample-and-hold RNG state for LFOs whose output is not used.
    pub(crate) fn advance_silent(&mut self) {
        self.advance();
    }

    pub fn raw_output(&self) -> Vectorised<WideF32, N> {
        if self.phase_uniform && self.waveform != LfoWaveform::SampleAndHold {
            return Vectorised::splat(self.uniform_raw_output());
        }
        match self.waveform {
            LfoWaveform::Triangle => triangle(self.phase),
            LfoWaveform::Saw => self.phase,
            LfoWaveform::ReverseSaw => Vectorised::splat(1.0) - self.phase,
            LfoWaveform::Square => square(self.phase),
            LfoWaveform::SampleAndHold => self.sample_and_hold,
        }
    }

    fn uniform_raw_output(&self) -> f32 {
        let phase = self.phase.lane(0);
        match self.waveform {
            LfoWaveform::Triangle => {
                let scaled = phase * 4.0;
                if phase < 0.25 {
                    scaled
                } else if phase < 0.75 {
                    2.0 - scaled
                } else {
                    scaled - 4.0
                }
            }
            LfoWaveform::Saw => phase,
            LfoWaveform::ReverseSaw => 1.0 - phase,
            LfoWaveform::Square => {
                if phase < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            LfoWaveform::SampleAndHold => 0.0,
        }
    }

    fn advances_uniformly(&self) -> bool {
        self.phase_uniform && self.phase_inc_uniform
    }

    fn advance(&mut self) {
        if self.advances_uniformly() {
            let next = self.phase.lane(0) + self.phase_inc.lane(0);
            self.phase = Vectorised::splat(if next < 1.0 { next } else { next - 1.0 });
            if self.waveform == LfoWaveform::SampleAndHold && next >= 1.0 {
                self.refresh_sample_and_hold();
            }
            return;
        }

        if !self.phase_inc_uniform {
            self.phase_uniform = false;
        }

        let next = self.phase + self.phase_inc;
        // LFO phase and its clamped increment are non-negative and their sum
        // is below two, so wrapping needs only one exact subtraction. Avoid
        // the considerably more expensive floor operation on Daisy.
        let one = Vectorised::splat(1.0);
        self.phase = Vectorised::select(next.lt(one), next, next - one);

        if self.waveform == LfoWaveform::SampleAndHold {
            let rng = &mut self.rng;
            let held = &self.sample_and_hold;
            self.sample_and_hold = Vectorised::from_registers(core::array::from_fn(|register| {
                let next = next.registers()[register].to_array();
                let mut held = held.registers()[register].to_array();
                for lane in 0..WideF32::LANES {
                    if next[lane] >= 1.0 {
                        held[lane] = bipolar_random(&mut rng[register][lane]);
                    }
                }
                WideF32::new(held)
            }));
        }
    }

    fn refresh_sample_and_hold(&mut self) {
        let rng = &mut self.rng;
        self.sample_and_hold = Vectorised::from_registers(core::array::from_fn(|register| {
            WideF32::new(core::array::from_fn(|lane| {
                bipolar_random(&mut rng[register][lane])
            }))
        }));
    }
}

fn triangle<const N: usize>(phase: Vectorised<WideF32, N>) -> Vectorised<WideF32, N> {
    let four = Vectorised::splat(4.0);
    let scaled = phase * four;
    let rising = scaled;
    let falling = Vectorised::splat(2.0) - scaled;
    let wrapping = scaled - four;
    Vectorised::select(
        phase.lt(Vectorised::splat(0.25)),
        rising,
        Vectorised::select(phase.lt(Vectorised::splat(0.75)), falling, wrapping),
    )
}

fn square<const N: usize>(phase: Vectorised<WideF32, N>) -> Vectorised<WideF32, N> {
    Vectorised::select(
        phase.lt(Vectorised::splat(0.5)),
        Vectorised::splat(1.0),
        Vectorised::ZERO,
    )
}

fn bipolar_random(rng: &mut DspRng) -> f32 {
    rng.f32() * 2.0 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::testing::{STREAM_SAMPLES, assert_white_uniform_streams, at_every_size};

    extern crate std;
    use std::vec::Vec;

    fn first_lane(value: Vectorised<WideF32, 1>) -> f32 {
        value.lane(0)
    }

    fn bits<const N: usize>(values: Vectorised<WideF32, N>) -> Vec<u32> {
        (0..Vectorised::<WideF32, N>::LEN)
            .map(|element| values.lane(element).to_bits())
            .collect()
    }

    const WAVEFORMS: [LfoWaveform; 5] = [
        LfoWaveform::Triangle,
        LfoWaveform::Saw,
        LfoWaveform::ReverseSaw,
        LfoWaveform::Square,
        LfoWaveform::SampleAndHold,
    ];

    #[test]
    fn uniform_phase_fast_path_matches_the_general_path_bit_exactly() {
        for waveform in WAVEFORMS {
            let mut fast = Lfo::<1>::new(48_000.0);
            let mut reference = Lfo::<1>::new(48_000.0);
            for lfo in [&mut fast, &mut reference] {
                lfo.set_rate_hz(499.0);
                lfo.set_depth(0.73);
                lfo.set_waveform(waveform);
            }
            reference.phase_uniform = false;

            for _ in 0..4096 {
                assert_eq!(
                    bits(fast.render_audio()),
                    bits(reference.render_audio()),
                    "uniform fast path changed {waveform:?} output"
                );
            }
        }
    }

    #[test]
    fn triangle_is_bipolar() {
        let mut lfo = Lfo::<1>::new(4.0);
        lfo.set_rate_hz(1.0);
        lfo.set_depth(1.0);
        lfo.set_waveform(LfoWaveform::Triangle);

        let values = [
            first_lane(lfo.render_audio()),
            first_lane(lfo.render_audio()),
            first_lane(lfo.render_audio()),
            first_lane(lfo.render_audio()),
        ];

        assert_eq!(values, [0.0, 1.0, 0.0, -1.0]);
    }

    #[test]
    fn saw_square_and_reverse_saw_are_positive_only() {
        for waveform in [
            LfoWaveform::Saw,
            LfoWaveform::ReverseSaw,
            LfoWaveform::Square,
        ] {
            let mut lfo = Lfo::<1>::new(16.0);
            lfo.set_rate_hz(1.0);
            lfo.set_depth(1.0);
            lfo.set_waveform(waveform);

            for _ in 0..32 {
                let value = first_lane(lfo.render_audio());
                assert!(
                    (0.0..=1.0).contains(&value),
                    "{waveform:?} produced {value}"
                );
            }
        }
    }

    #[test]
    fn sample_and_hold_updates_once_per_cycle() {
        let mut lfo = Lfo::<1>::new(4.0);
        lfo.set_rate_hz(1.0);
        lfo.set_depth(1.0);
        lfo.set_waveform(LfoWaveform::SampleAndHold);

        let held = first_lane(lfo.render_audio());
        for _ in 0..3 {
            assert_eq!(first_lane(lfo.render_audio()), held);
        }
        assert_ne!(first_lane(lfo.render_audio()), held);
    }

    #[test]
    fn max_audio_rate_remains_finite() {
        let mut lfo = Lfo::<1>::new(44_100.0);
        lfo.set_rate_hz(500.0);
        lfo.set_depth(1.0);

        for _ in 0..44_100 {
            let value = first_lane(lfo.render_audio());
            assert!(value.is_finite());
            assert!((-1.0..=1.0).contains(&value));
        }
    }

    #[test]
    fn discontinuous_waveforms_have_no_large_per_sample_jumps() {
        let sample_rate = 48_000.0;
        let rates = [1.0, 10.0, 50.0, 200.0, 500.0];

        for waveform in [
            LfoWaveform::Saw,
            LfoWaveform::ReverseSaw,
            LfoWaveform::Square,
        ] {
            for &rate in &rates {
                let mut lfo = Lfo::<1>::new(sample_rate);
                lfo.set_rate_hz(rate);
                lfo.set_depth(1.0);
                lfo.set_waveform(waveform);

                let mut prev = first_lane(lfo.render_audio());
                let mut max_diff: f32 = 0.0;
                let cycles = (sample_rate / rate * 3.0) as usize;

                for _ in 1..cycles {
                    let value = first_lane(lfo.render_audio());
                    let diff = (value - prev).abs();
                    max_diff = max_diff.max(diff);
                    prev = value;
                }

                // Normal slope for a saw at this rate is rate/sample_rate.
                // A smoothed discontinuity should not exceed a small absolute step.
                let normal_slope = rate / sample_rate;
                let abs_limit = (0.01f32).max(normal_slope * 5.0);

                assert!(
                    max_diff <= abs_limit,
                    "{waveform:?} at {rate} Hz: max per-sample jump {:.6} exceeds limit {:.6} (normal slope {:.6})",
                    max_diff,
                    abs_limit,
                    normal_slope,
                );
            }
        }
    }

    #[test]
    fn elements_advance_at_their_own_rate() {
        at_every_size!(check_own_rate);
    }

    #[test]
    fn elements_scale_by_their_own_depth() {
        at_every_size!(check_own_depth);
    }

    #[test]
    fn sample_rate_change_preserves_each_elements_rate_in_hz() {
        at_every_size!(check_sample_rate_change);
    }

    #[test]
    fn a_voice_sounds_the_same_whatever_its_grouping() {
        at_every_size!(check_grouping_independence);
    }

    #[test]
    fn sample_and_hold_streams_are_uniform_and_decorrelated() {
        at_every_size!(check_sample_and_hold_statistics);
    }

    #[test]
    fn roles_and_voices_give_different_sample_and_hold_streams() {
        let held =
            |first_voice, role| Lfo::<1>::new_seeded(1_000.0, first_voice, role).sample_and_hold;
        assert_eq!(
            bits(held(0, 0)),
            bits(Lfo::<1>::new(1_000.0).sample_and_hold)
        );
        assert_ne!(bits(held(0, 0)), bits(held(0, 1)));
        assert_ne!(bits(held(0, 0)), bits(held(1, 0)));
    }

    fn rate_of(element: usize) -> f32 {
        0.25 * (1.0 + element as f32)
    }

    fn check_own_rate<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut lfo = Lfo::<N>::new(1_000.0);
        lfo.set_waveform(LfoWaveform::Saw);
        lfo.set_depth(1.0);
        lfo.set_rate_hz_lanes(Vectorised::from_fn(rate_of));
        for _ in 0..100 {
            lfo.render_audio();
        }

        for element in 0..len {
            let phase = lfo.phase.lane(element);
            let expected = 100.0 * rate_of(element) / 1_000.0;
            assert!(
                (phase - expected).abs() < 1.0e-4,
                "N={N} element {element} phase {phase}, expected {expected}"
            );
        }
    }

    fn check_own_depth<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut lfo = Lfo::<N>::new(1_000.0);
        lfo.set_waveform(LfoWaveform::Square);
        lfo.set_rate_hz(1.0);
        lfo.set_depth_lanes(Vectorised::from_fn(
            |element| {
                if element == 0 { 0.0 } else { 1.0 }
            },
        ));
        let mut output = Vectorised::<WideF32, N>::ZERO;
        for _ in 0..50 {
            output = lfo.render_audio();
        }

        assert_eq!(output.lane(0), 0.0);
        for element in 1..len {
            assert!(
                output.lane(element) > 0.5,
                "N={N} element {element} output {}",
                output.lane(element)
            );
        }
    }

    fn check_sample_rate_change<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut lfo = Lfo::<N>::new(1_000.0);
        lfo.set_waveform(LfoWaveform::Saw);
        lfo.set_rate_hz_lanes(Vectorised::from_fn(rate_of));
        lfo.set_sample_rate(2_000.0);
        for _ in 0..200 {
            lfo.render_audio();
        }

        for element in 0..len {
            let phase = lfo.phase.lane(element);
            let expected = 200.0 * rate_of(element) / 2_000.0;
            assert!(
                (phase - expected).abs() < 1.0e-4,
                "N={N} element {element} phase {phase}, expected {expected}"
            );
        }
    }

    /// Each element of an `N`-register LFO follows exactly the single-voice LFO
    /// of the same voice, whatever the waveform, key-sync reset or silent
    /// advance.
    fn check_grouping_independence<const N: usize>() {
        const FIRST_VOICE: usize = 3;
        const ROLE: usize = 9;
        const SAMPLE_RATE: f32 = 1_000.0;
        const STEPS: usize = 3_000;
        let len = Vectorised::<WideF32, N>::LEN;
        let rate = |element: usize| 20.0 + 7.0 * element as f32;
        let depth = |element: usize| 0.3 + 0.02 * element as f32;
        let resets_at = |element: usize, step: usize| step == 400 + 37 * element;
        let silent = |step: usize| (1_000..1_100).contains(&step);

        for waveform in WAVEFORMS {
            let mut together = Lfo::<N>::new_seeded(SAMPLE_RATE, FIRST_VOICE, ROLE);
            together.set_waveform(waveform);
            together.set_rate_hz_lanes(Vectorised::from_fn(rate));
            together.set_depth_lanes(Vectorised::from_fn(depth));
            let mut trace = Vec::new();
            for step in 0..STEPS {
                for element in (0..len).filter(|&element| resets_at(element, step)) {
                    together.reset_lane(element);
                }
                if silent(step) {
                    together.advance_silent();
                    continue;
                }
                trace.push((bits(together.raw_output()), bits(together.render_audio())));
            }

            for element in 0..len {
                let mut alone = Lfo::<1>::new_seeded(SAMPLE_RATE, FIRST_VOICE + element, ROLE);
                alone.set_waveform(waveform);
                alone.set_rate_hz(rate(element));
                alone.set_depth(depth(element));
                let mut recorded = 0;
                for step in 0..STEPS {
                    if resets_at(element, step) {
                        alone.reset_lane(0);
                    }
                    if silent(step) {
                        alone.advance_silent();
                        continue;
                    }
                    let (raw, out) = (alone.raw_output().lane(0), alone.render_audio().lane(0));
                    assert_eq!(
                        (trace[recorded].0[element], trace[recorded].1[element]),
                        (raw.to_bits(), out.to_bits()),
                        "N={N} {waveform:?} element {element} step {step}"
                    );
                    recorded += 1;
                }
            }
        }
    }

    /// Held values of every element: uniform on `[-1, 1]`, white, and not
    /// correlated with the neighbouring element.
    fn check_sample_and_hold_statistics<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        // Half a cycle per sample: a new value every second sample, held in between.
        let mut lfo = Lfo::<N>::new_seeded(1_000.0, 3, 8);
        lfo.set_waveform(LfoWaveform::SampleAndHold);
        lfo.set_rate_hz(500.0);
        let mut streams: Vec<Vec<f64>> = (0..len)
            .map(|_| Vec::with_capacity(STREAM_SAMPLES))
            .collect();
        for step in 0..2 * STREAM_SAMPLES {
            let held = lfo.raw_output();
            if step % 2 == 0 {
                for (element, stream) in streams.iter_mut().enumerate() {
                    stream.push(f64::from(held.lane(element)));
                }
            } else {
                for (element, stream) in streams.iter().enumerate() {
                    assert_eq!(held.lane(element) as f64, stream[stream.len() - 1]);
                }
            }
            lfo.advance_silent();
        }
        let streams: Vec<&[f64]> = streams.iter().map(Vec::as_slice).collect();
        assert_white_uniform_streams(&std::format!("N={N}"), &streams);
    }
}
