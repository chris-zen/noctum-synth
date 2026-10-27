use crate::math::{F32, WideF32, vector::Vectorised};

pub const MIN_TIME_SECONDS: f32 = 0.0005;
pub const MAX_TIME_SECONDS: f32 = 40.0;
pub const DEFAULT_ATTACK_SECONDS: f32 = 0.25;
pub const DEFAULT_DECAY_SECONDS: f32 = 1.0;
pub const DEFAULT_SUSTAIN_LEVEL: f32 = 0.707;
pub const DEFAULT_RELEASE_SECONDS: f32 = 3.0;
const IDLE_THRESHOLD: f32 = 1.0e-4;
/// Target-ratio constant for the analog-style attack curve: `exp(-1.5)`.
/// It lets the exponential curve cross `1.0` in finite configured time.
const ANALOG_ATTACK_TCO: f32 = 0.223_130_17;
/// Target-ratio constant for analog-style decay/release curves: `exp(-4.95)`.
/// It makes the curve discharge past the target, then snap at the threshold.
const ANALOG_DECAY_TCO: f32 = 0.007_083_409;

/// Delayed ADSR envelopes for a batch of voices, with optional attack-decay looping.
///
/// One envelope per element of a vector of `N` registers. Element `i` is lane
/// `i % LANES` of register `i / LANES`, as in [`Vectorised`]; the `*_lane`
/// methods take that element index.
pub struct DadsrEnvelope<const N: usize> {
    states: [[State; WideF32::LANES]; N],
    params: Parameters,
}

impl<const N: usize> DadsrEnvelope<N> {
    const ELEMENTS: usize = Vectorised::<WideF32, N>::LEN;

    /// Creates an envelope whose attack, decay, and release segments advance linearly.
    pub fn linear(sample_rate: f32) -> Self {
        Self::new(sample_rate, EnvelopeCurve::linear)
    }

    /// Creates an envelope whose attack, decay, and release segments use analog-style curves.
    pub fn analog(sample_rate: f32) -> Self {
        Self::new(sample_rate, EnvelopeCurve::analog)
    }

    fn new(sample_rate: f32, curve: fn(f32, f32, f32, f32, f32) -> EnvelopeCurve) -> Self {
        Self {
            states: [[State {
                stage: EnvStage::Idle,
                gate: false,
                value: 0.0,
                delay_samples_remaining: 0,
                shutdown_start: 0.0,
                shutdown_samples_remaining: 0,
                shutdown_total_samples: 0,
                attack_seconds: DEFAULT_ATTACK_SECONDS,
                decay_seconds: DEFAULT_DECAY_SECONDS,
                release_seconds: DEFAULT_RELEASE_SECONDS,
                curve: curve(
                    DEFAULT_ATTACK_SECONDS,
                    DEFAULT_DECAY_SECONDS,
                    DEFAULT_SUSTAIN_LEVEL,
                    DEFAULT_RELEASE_SECONDS,
                    sample_rate,
                ),
            }; WideF32::LANES]; N],
            params: Parameters {
                delay_seconds: 0.0,
                sustain_level: DEFAULT_SUSTAIN_LEVEL,
                loop_enabled: false,
                sample_rate,
            },
        }
    }

    /// Changes the rate at which [`DadsrEnvelope::next`] is called, preserving every time in seconds.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sample_rate = sample_rate.max(1.0);
        let ratio = sample_rate / self.params.sample_rate;
        self.params.sample_rate = sample_rate;
        for state in self.states.iter_mut().flatten() {
            state.delay_samples_remaining = rescale_samples(state.delay_samples_remaining, ratio);
            state.shutdown_samples_remaining =
                rescale_samples(state.shutdown_samples_remaining, ratio);
            state.shutdown_total_samples = rescale_samples(state.shutdown_total_samples, ratio);
            state.curve.set_attack(state.attack_seconds, sample_rate);
            state
                .curve
                .set_decay(state.decay_seconds, self.params.sustain_level, sample_rate);
            state.curve.set_release(state.release_seconds, sample_rate);
        }
    }

    /// Sets the delay time before the attack segment starts, in seconds.
    pub fn set_delay_seconds(&mut self, seconds: f32) {
        self.params.delay_seconds = seconds.clamp(0.0, MAX_TIME_SECONDS);
    }

    /// Sets the attack time of every lane, in seconds.
    pub fn set_attack_seconds(&mut self, seconds: f32) {
        for lane in 0..Self::ELEMENTS {
            self.set_attack_seconds_lane(lane, seconds);
        }
    }

    pub fn set_attack_seconds_lane(&mut self, lane: usize, seconds: f32) {
        let seconds = seconds.clamp(MIN_TIME_SECONDS, MAX_TIME_SECONDS);
        let sample_rate = self.params.sample_rate;
        let state = self.state_mut(lane);
        state.attack_seconds = seconds;
        state.curve.set_attack(seconds, sample_rate);
    }

    #[cfg(test)]
    pub(crate) fn attack_seconds(&self, lane: usize) -> f32 {
        self.state(lane).attack_seconds
    }

    /// Sets the decay time of every lane, in seconds.
    pub fn set_decay_seconds(&mut self, seconds: f32) {
        for lane in 0..Self::ELEMENTS {
            self.set_decay_seconds_lane(lane, seconds);
        }
    }

    pub fn set_decay_seconds_lane(&mut self, lane: usize, seconds: f32) {
        let seconds = seconds.clamp(MIN_TIME_SECONDS, MAX_TIME_SECONDS);
        let (sustain_level, sample_rate) = (self.params.sustain_level, self.params.sample_rate);
        let state = self.state_mut(lane);
        state.decay_seconds = seconds;
        state.curve.set_decay(seconds, sustain_level, sample_rate);
    }

    /// Sets the sustain level and updates every lane's curve state that depends on it.
    pub fn set_sustain_level(&mut self, sustain: f32) {
        self.params.sustain_level = sustain.clamp(0.0, 1.0);
        let (sustain_level, sample_rate) = (self.params.sustain_level, self.params.sample_rate);
        for state in self.states.iter_mut().flatten() {
            state
                .curve
                .set_decay(state.decay_seconds, sustain_level, sample_rate);
        }
    }

    /// Sets the release time of every lane, in seconds.
    pub fn set_release_seconds(&mut self, seconds: f32) {
        for lane in 0..Self::ELEMENTS {
            self.set_release_seconds_lane(lane, seconds);
        }
    }

    pub fn set_release_seconds_lane(&mut self, lane: usize, seconds: f32) {
        let seconds = seconds.clamp(MIN_TIME_SECONDS, MAX_TIME_SECONDS);
        let sample_rate = self.params.sample_rate;
        let state = self.state_mut(lane);
        state.release_seconds = seconds;
        state.curve.set_release(seconds, sample_rate);
    }

    /// Enables or disables attack-decay looping while a lane remains gated.
    pub fn set_loop_enabled(&mut self, enabled: bool) {
        self.params.loop_enabled = enabled;
    }

    /// Starts or retriggers the envelope for a single SIMD lane.
    pub fn trigger_lane(&mut self, lane: usize) {
        let params = &self.params;
        let (register, lane) = Self::locate(lane);
        let state = &mut self.states[register][lane];
        state.gate = true;
        state.start_delay_or_attack(params);
    }

    /// Advances every lane by one sample and returns the current envelope values.
    pub fn render_audio(&mut self) -> Vectorised<WideF32, N> {
        let params = &self.params;
        Vectorised::from_registers(core::array::from_fn(|register| {
            let states = &mut self.states[register];
            WideF32::new(core::array::from_fn(|lane| states[lane].next(params)))
        }))
    }

    /// Releases a single SIMD lane, moving it into the release segment when audible.
    pub fn release_lane(&mut self, lane: usize) {
        self.state_mut(lane).release();
    }

    /// Releases every lane.
    pub fn release_all(&mut self) {
        for state in self.states.iter_mut().flatten() {
            state.release();
        }
    }

    /// Returns true when a lane has reached the idle stage and is effectively silent.
    pub fn is_idle_lane(&self, lane: usize) -> bool {
        let state = self.state(lane);
        state.stage == EnvStage::Idle && state.value <= IDLE_THRESHOLD
    }

    /// Smoothly silences a lane over a fixed interval for click-free voice reuse.
    pub(crate) fn shutdown_lane(&mut self, lane: usize, seconds: f32) {
        let params = &self.params;
        let (register, lane) = Self::locate(lane);
        self.states[register][lane].shutdown(seconds, params);
    }

    /// Returns a lane to its inactive zero state without disturbing adjacent lanes.
    pub(crate) fn reset_lane(&mut self, lane: usize) {
        self.state_mut(lane).reset();
    }

    /// Register and lane of an element.
    ///
    /// Not `%`: clippy rejects a modulo by a constant that is 1 at `wide-1`.
    fn locate(element: usize) -> (usize, usize) {
        let register = element / WideF32::LANES;
        (register, element - register * WideF32::LANES)
    }

    fn state(&self, element: usize) -> &State {
        let (register, lane) = Self::locate(element);
        &self.states[register][lane]
    }

    fn state_mut(&mut self, element: usize) -> &mut State {
        let (register, lane) = Self::locate(element);
        &mut self.states[register][lane]
    }
}

struct Parameters {
    delay_seconds: f32,
    sustain_level: f32,
    loop_enabled: bool,
    sample_rate: f32,
}

#[derive(Clone, Copy)]
struct State {
    stage: EnvStage,
    gate: bool,
    value: f32,
    delay_samples_remaining: u32,
    shutdown_start: f32,
    shutdown_samples_remaining: u32,
    shutdown_total_samples: u32,
    attack_seconds: f32,
    decay_seconds: f32,
    release_seconds: f32,
    curve: EnvelopeCurve,
}

impl State {
    fn next(&mut self, params: &Parameters) -> f32 {
        let curve = self.curve;
        match self.stage {
            EnvStage::Idle => {
                self.value = 0.0;
            }
            EnvStage::Delay => {
                self.value = 0.0;
                if self.delay_samples_remaining > 0 {
                    self.delay_samples_remaining -= 1;
                }
                if self.delay_samples_remaining == 0 {
                    self.stage = EnvStage::Attack;
                }
            }
            EnvStage::Attack => {
                self.value = curve.attack(self.value);
                if self.value >= 1.0 {
                    self.value = 1.0;
                    self.stage = EnvStage::Decay;
                }
            }
            EnvStage::Decay => {
                self.value = curve.decay(self.value);
                if self.value <= params.sustain_level {
                    self.value = params.sustain_level;
                    if params.loop_enabled && self.gate {
                        self.value = 0.0;
                        self.start_delay_or_attack(params);
                    } else {
                        self.stage = EnvStage::Sustain;
                    }
                }
            }
            EnvStage::Sustain => {
                self.value = params.sustain_level;
            }
            EnvStage::Release => {
                self.value = curve.release(self.value);
                if self.value <= IDLE_THRESHOLD {
                    self.value = 0.0;
                    self.stage = EnvStage::Idle;
                }
            }
            EnvStage::Shutdown => {
                let remaining = self.shutdown_samples_remaining.saturating_sub(1);
                self.shutdown_samples_remaining = remaining;
                if remaining == 0 {
                    self.value = 0.0;
                    self.shutdown_start = 0.0;
                    self.shutdown_total_samples = 0;
                    self.stage = EnvStage::Idle;
                } else {
                    let total = self.shutdown_total_samples as f32;
                    let progress = 1.0 - remaining as f32 / total;
                    // Smoothstep from one to zero. Its zero slope at both ends
                    // avoids turning the de-click ramp into a slope discontinuity.
                    let gain = 1.0 - progress * progress * (3.0 - 2.0 * progress);
                    self.value = self.shutdown_start * gain;
                }
            }
        }
        self.value
    }

    fn release(&mut self) {
        self.gate = false;
        if self.stage == EnvStage::Shutdown {
            return;
        }
        if self.stage != EnvStage::Idle {
            self.delay_samples_remaining = 0;
            let current = self.value.max(0.0);
            if current <= IDLE_THRESHOLD {
                self.value = 0.0;
                self.stage = EnvStage::Idle;
            } else {
                self.stage = EnvStage::Release;
            }
        }
    }

    fn shutdown(&mut self, seconds: f32, params: &Parameters) {
        self.gate = false;
        self.delay_samples_remaining = 0;
        let current = self.value.max(0.0);
        if current <= IDLE_THRESHOLD {
            self.reset();
            return;
        }

        let samples = F32(seconds.max(MIN_TIME_SECONDS) * params.sample_rate)
            .round()
            .as_f32()
            .max(1.0) as u32;
        self.shutdown_start = current;
        self.shutdown_samples_remaining = samples;
        self.shutdown_total_samples = samples;
        self.stage = EnvStage::Shutdown;
    }

    fn reset(&mut self) {
        self.gate = false;
        self.delay_samples_remaining = 0;
        self.shutdown_start = 0.0;
        self.shutdown_samples_remaining = 0;
        self.shutdown_total_samples = 0;
        self.value = 0.0;
        self.stage = EnvStage::Idle;
    }

    fn start_delay_or_attack(&mut self, params: &Parameters) {
        if params.delay_seconds <= 0.0 {
            self.delay_samples_remaining = 0;
            self.stage = EnvStage::Attack;
        } else {
            self.delay_samples_remaining = F32(params.delay_seconds * params.sample_rate)
                .round()
                .as_f32()
                .max(1.0) as u32;
            self.stage = EnvStage::Delay;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvStage {
    Idle,
    Delay,
    Attack,
    Decay,
    Sustain,
    Release,
    Shutdown,
}

#[derive(Clone, Copy)]
enum EnvelopeCurve {
    Linear(LinearEnvelopeCurve),
    Analog(AnalogEnvelopeCurve),
}

impl EnvelopeCurve {
    /// Creates the linear curve variant.
    fn linear(
        attack_seconds: f32,
        decay_seconds: f32,
        _sustain_level: f32,
        release_seconds: f32,
        sample_rate: f32,
    ) -> Self {
        Self::Linear(LinearEnvelopeCurve::new(
            attack_seconds,
            decay_seconds,
            release_seconds,
            sample_rate,
        ))
    }

    /// Creates the analog curve variant.
    fn analog(
        attack_seconds: f32,
        decay_seconds: f32,
        sustain_level: f32,
        release_seconds: f32,
        sample_rate: f32,
    ) -> Self {
        Self::Analog(AnalogEnvelopeCurve::new(
            attack_seconds,
            decay_seconds,
            sustain_level,
            release_seconds,
            sample_rate,
        ))
    }

    /// Updates attack coefficients for the active curve variant.
    fn set_attack(&mut self, seconds: f32, sample_rate: f32) {
        match self {
            Self::Linear(curve) => curve.set_attack(seconds, sample_rate),
            Self::Analog(curve) => curve.set_attack(seconds, sample_rate),
        }
    }

    /// Updates decay coefficients for the active curve variant.
    fn set_decay(&mut self, seconds: f32, sustain_level: f32, sample_rate: f32) {
        match self {
            Self::Linear(curve) => curve.set_decay(seconds, sample_rate),
            Self::Analog(curve) => curve.set_decay(seconds, sustain_level, sample_rate),
        }
    }

    /// Updates release coefficients for the active curve variant.
    fn set_release(&mut self, seconds: f32, sample_rate: f32) {
        match self {
            Self::Linear(curve) => curve.set_release(seconds, sample_rate),
            Self::Analog(curve) => curve.set_release(seconds, sample_rate),
        }
    }

    /// Advances an attack sample for the active curve variant.
    fn attack(self, value: f32) -> f32 {
        match self {
            Self::Linear(curve) => curve.attack(value),
            Self::Analog(curve) => curve.attack(value),
        }
    }

    /// Advances a decay sample for the active curve variant.
    fn decay(self, value: f32) -> f32 {
        match self {
            Self::Linear(curve) => curve.decay(value),
            Self::Analog(curve) => curve.decay(value),
        }
    }

    /// Advances a release sample for the active curve variant.
    fn release(self, value: f32) -> f32 {
        match self {
            Self::Linear(curve) => curve.release(value),
            Self::Analog(curve) => curve.release(value),
        }
    }
}

#[derive(Clone, Copy)]
struct LinearEnvelopeCurve {
    attack_step: f32,
    decay_step: f32,
    release_step: f32,
}

impl LinearEnvelopeCurve {
    /// Creates per-sample increments for each linear segment.
    fn new(
        attack_seconds: f32,
        decay_seconds: f32,
        release_seconds: f32,
        sample_rate: f32,
    ) -> Self {
        Self {
            attack_step: linear_step(attack_seconds, sample_rate),
            decay_step: linear_step(decay_seconds, sample_rate),
            release_step: linear_step(release_seconds, sample_rate),
        }
    }

    /// Recalculates the linear attack increment.
    fn set_attack(&mut self, seconds: f32, sample_rate: f32) {
        self.attack_step = linear_step(seconds, sample_rate);
    }

    /// Recalculates the linear decay increment.
    fn set_decay(&mut self, seconds: f32, sample_rate: f32) {
        self.decay_step = linear_step(seconds, sample_rate);
    }

    /// Recalculates the linear release increment.
    fn set_release(&mut self, seconds: f32, sample_rate: f32) {
        self.release_step = linear_step(seconds, sample_rate);
    }

    /// Applies one linear attack step.
    fn attack(self, value: f32) -> f32 {
        value + self.attack_step
    }

    /// Applies one linear decay step.
    fn decay(self, value: f32) -> f32 {
        value - self.decay_step
    }

    /// Applies one linear release step.
    fn release(self, value: f32) -> f32 {
        value - self.release_step
    }
}

#[derive(Clone, Copy)]
struct AnalogEnvelopeCurve {
    attack_coeff: f32,
    attack_offset: f32,
    decay_coeff: f32,
    decay_offset: f32,
    release_coeff: f32,
    release_offset: f32,
}

impl AnalogEnvelopeCurve {
    /// Creates coefficient/offset pairs for each analog-style segment.
    fn new(
        attack_seconds: f32,
        decay_seconds: f32,
        sustain_level: f32,
        release_seconds: f32,
        sample_rate: f32,
    ) -> Self {
        let attack_coeff = analog_coeff(ANALOG_ATTACK_TCO, attack_seconds, sample_rate);
        let attack_offset = (1.0 + ANALOG_ATTACK_TCO) * (1.0 - attack_coeff);
        let decay_coeff = analog_coeff(ANALOG_DECAY_TCO, decay_seconds, sample_rate);
        let decay_offset = (sustain_level - ANALOG_DECAY_TCO) * (1.0 - decay_coeff);
        let release_coeff = analog_coeff(ANALOG_DECAY_TCO, release_seconds, sample_rate);
        let release_offset = -ANALOG_DECAY_TCO * (1.0 - release_coeff);
        Self {
            attack_coeff,
            attack_offset,
            decay_coeff,
            decay_offset,
            release_coeff,
            release_offset,
        }
    }

    /// Recalculates the analog attack coefficient and offset.
    fn set_attack(&mut self, seconds: f32, sample_rate: f32) {
        self.attack_coeff = analog_coeff(ANALOG_ATTACK_TCO, seconds, sample_rate);
        self.attack_offset = (1.0 + ANALOG_ATTACK_TCO) * (1.0 - self.attack_coeff);
    }

    /// Recalculates the analog decay coefficient and offset.
    fn set_decay(&mut self, seconds: f32, sustain_level: f32, sample_rate: f32) {
        self.decay_coeff = analog_coeff(ANALOG_DECAY_TCO, seconds, sample_rate);
        self.decay_offset = (sustain_level - ANALOG_DECAY_TCO) * (1.0 - self.decay_coeff);
    }

    /// Recalculates the analog release coefficient and offset.
    fn set_release(&mut self, seconds: f32, sample_rate: f32) {
        self.release_coeff = analog_coeff(ANALOG_DECAY_TCO, seconds, sample_rate);
        self.release_offset = -ANALOG_DECAY_TCO * (1.0 - self.release_coeff);
    }

    /// Applies one analog-style attack step.
    fn attack(self, value: f32) -> f32 {
        self.attack_offset + value * self.attack_coeff
    }

    /// Applies one analog-style decay step.
    fn decay(self, value: f32) -> f32 {
        self.decay_offset + value * self.decay_coeff
    }

    /// Applies one analog-style release step.
    fn release(self, value: f32) -> f32 {
        self.release_offset + value * self.release_coeff
    }
}

fn rescale_samples(samples: u32, ratio: f32) -> u32 {
    if samples == 0 {
        return 0;
    }
    F32(samples as f32 * ratio).round().as_f32().max(1.0) as u32
}

fn linear_step(seconds: f32, sample_rate: f32) -> f32 {
    1.0 / (seconds * sample_rate)
}

fn analog_coeff(tco: f32, seconds: f32, sample_rate: f32) -> f32 {
    let samples = seconds * sample_rate;
    (-F32((1.0 + tco) / tco).ln() / samples).exp().as_f32()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::testing::at_every_size;

    extern crate std;
    use std::vec::Vec;

    #[test]
    fn adsr_linear_decay_uses_max_to_zero_time_constant() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.001);
        env.set_decay_seconds(1.0);
        env.set_sustain_level(0.25);
        env.trigger_lane(0);

        assert_eq!(env.render_audio().lane(0), 1.0);
        for _ in 0..749 {
            assert!(env.render_audio().lane(0) > 0.25);
        }

        let sustain = env.render_audio().lane(0);
        assert!((sustain - 0.25).abs() < 1.0e-5);
    }

    #[test]
    fn adsr_linear_release_uses_max_to_zero_time_constant() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.001);
        env.set_decay_seconds(0.001);
        env.set_sustain_level(0.25);
        env.set_release_seconds(1.0);
        env.trigger_lane(0);

        env.render_audio();
        assert!((env.render_audio().lane(0) - 0.25).abs() < 1.0e-6);
        env.release_lane(0);

        for _ in 0..249 {
            assert!(env.render_audio().lane(0) > 0.0);
        }
        assert_eq!(env.render_audio().lane(0), 0.0);
        assert!(env.is_idle_lane(0));
    }

    #[test]
    fn analog_curve_rises_and_decays_faster_than_linear_early() {
        let mut linear = DadsrEnvelope::<1>::linear(1000.0);
        linear.set_attack_seconds(1.0);
        linear.trigger_lane(0);

        let mut analog = DadsrEnvelope::<1>::analog(1000.0);
        analog.set_attack_seconds(1.0);
        analog.trigger_lane(0);

        for _ in 0..100 {
            linear.render_audio();
            analog.render_audio();
        }

        let linear_attack = linear.render_audio().lane(0);
        let analog_attack = analog.render_audio().lane(0);
        assert!(
            analog_attack > linear_attack,
            "analog attack should rise faster early, linear {linear_attack}, analog {analog_attack}"
        );

        let mut linear = DadsrEnvelope::<1>::linear(1000.0);
        linear.set_attack_seconds(0.001);
        linear.set_decay_seconds(1.0);
        linear.set_sustain_level(0.0);
        linear.trigger_lane(0);
        linear.render_audio();

        let mut analog = DadsrEnvelope::<1>::analog(1000.0);
        analog.set_attack_seconds(0.001);
        analog.set_decay_seconds(1.0);
        analog.set_sustain_level(0.0);
        analog.trigger_lane(0);
        analog.render_audio();

        for _ in 0..100 {
            linear.render_audio();
            analog.render_audio();
        }

        let linear_decay = linear.render_audio().lane(0);
        let analog_decay = analog.render_audio().lane(0);
        assert!(
            analog_decay < linear_decay,
            "analog decay should fall faster early, linear {linear_decay}, analog {analog_decay}"
        );
    }

    #[test]
    fn adsr_retrigger_continues_from_current_level() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(1.0);
        env.trigger_lane(0);

        let mut before_retrigger = 0.0;
        for _ in 0..250 {
            before_retrigger = env.render_audio().lane(0);
        }

        env.trigger_lane(0);
        let after_retrigger = env.render_audio().lane(0);

        assert!(before_retrigger > 0.2);
        assert!(
            after_retrigger > before_retrigger,
            "retrigger should continue upward from {before_retrigger}, got {after_retrigger}"
        );
    }

    #[test]
    fn shutdown_reaches_zero_in_the_requested_time() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.001);
        env.trigger_lane(0);
        assert_eq!(env.render_audio().lane(0), 1.0);

        env.shutdown_lane(0, 0.002);
        assert!((env.render_audio().lane(0) - 0.5).abs() < 1.0e-6);
        assert_eq!(env.render_audio().lane(0), 0.0);
        assert!(env.is_idle_lane(0));
    }

    #[test]
    fn shutdown_has_gentle_slopes_at_both_ends() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.001);
        env.trigger_lane(0);
        assert_eq!(env.render_audio().lane(0), 1.0);

        env.shutdown_lane(0, 0.1);
        let first = env.render_audio().lane(0);
        let mut midpoint = first;
        for _ in 1..50 {
            midpoint = env.render_audio().lane(0);
        }
        let mut penultimate = midpoint;
        for _ in 50..99 {
            penultimate = env.render_audio().lane(0);
        }
        let final_value = env.render_audio().lane(0);

        assert!(
            1.0 - first < 0.001,
            "shutdown started too abruptly: {first}"
        );
        assert!((midpoint - 0.5).abs() < 1.0e-6);
        assert!(
            penultimate < 0.001,
            "shutdown ended too abruptly: {penultimate}"
        );
        assert_eq!(final_value, 0.0);
        assert!(env.is_idle_lane(0));
    }

    #[cfg(not(feature = "wide-1"))]
    #[test]
    fn reset_lane_does_not_change_adjacent_lanes() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.004);
        env.trigger_lane(0);
        env.trigger_lane(1);
        env.render_audio();

        env.reset_lane(0);
        let values = env.render_audio();
        assert_eq!(values.lane(0), 0.0);
        assert_eq!(values.lane(1), 0.5);
        assert!(env.is_idle_lane(0));
        assert!(!env.is_idle_lane(1));
    }

    #[test]
    fn dadsr_delay_holds_output_before_attack() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_delay_seconds(0.01);
        env.set_attack_seconds(0.001);
        env.trigger_lane(0);

        for _ in 0..9 {
            assert_eq!(env.render_audio().lane(0), 0.0);
        }
        assert_eq!(env.render_audio().lane(0), 0.0);
        assert!(env.render_audio().lane(0) > 0.0);
    }

    #[test]
    fn dadsr_reaches_sustain_and_releases_to_idle() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.001);
        env.set_decay_seconds(0.001);
        env.set_sustain_level(0.4);
        env.set_release_seconds(0.001);
        env.trigger_lane(0);

        env.render_audio();
        let sustain = env.render_audio().lane(0);
        assert!((sustain - 0.4).abs() < 1.0e-6);

        env.release_lane(0);
        assert_eq!(env.render_audio().lane(0), 0.0);
        assert!(env.is_idle_lane(0));
    }

    #[test]
    fn dadsr_repeat_cycles_until_note_off() {
        let mut env = DadsrEnvelope::<1>::linear(1000.0);
        env.set_attack_seconds(0.001);
        env.set_decay_seconds(0.001);
        env.set_sustain_level(0.5);
        env.set_release_seconds(0.001);
        env.set_loop_enabled(true);
        env.trigger_lane(0);

        let first = env.render_audio().lane(0);
        let loop_reset = env.render_audio().lane(0);
        let second = env.render_audio().lane(0);

        assert!(first > 0.9);
        assert_eq!(loop_reset, 0.0);
        assert!(second > 0.9);

        env.release_lane(0);
        assert_eq!(env.render_audio().lane(0), 0.0);
        assert!(env.is_idle_lane(0));
    }

    const SAMPLE_RATE: f32 = 1000.0;
    const STEPS: usize = 360;
    const RATE_CHANGE_AT: usize = 120;
    const ENDING_AT: usize = 200;

    #[derive(Clone, Copy)]
    enum Ending {
        Nothing,
        Shutdown,
        Reset,
    }

    #[derive(Clone, Copy)]
    struct Schedule {
        attack: f32,
        decay: f32,
        release: f32,
        trigger_at: usize,
        release_at: usize,
        ending: Ending,
    }

    /// A different life for every element, so a mix-up between elements shows.
    fn schedule(element: usize) -> Schedule {
        Schedule {
            attack: 0.002 + 0.001 * (element % 5) as f32,
            decay: 0.003 + 0.002 * (element % 3) as f32,
            release: 0.004 + 0.001 * (element % 4) as f32,
            trigger_at: 4 * element,
            release_at: 70 + 5 * element,
            ending: match element % 3 {
                0 => Ending::Nothing,
                1 => Ending::Shutdown,
                _ => Ending::Reset,
            },
        }
    }

    fn configure_shared<const N: usize>(env: &mut DadsrEnvelope<N>, looping: bool) {
        env.set_delay_seconds(0.002);
        env.set_sustain_level(0.4);
        env.set_loop_enabled(looping);
    }

    fn configure_element<const N: usize>(env: &mut DadsrEnvelope<N>, lane: usize, s: Schedule) {
        env.set_attack_seconds_lane(lane, s.attack);
        env.set_decay_seconds_lane(lane, s.decay);
        env.set_release_seconds_lane(lane, s.release);
    }

    fn apply_events<const N: usize>(
        env: &mut DadsrEnvelope<N>,
        lane: usize,
        s: Schedule,
        step: usize,
    ) {
        if step == s.trigger_at {
            env.trigger_lane(lane);
        }
        if step == s.release_at {
            env.release_lane(lane);
        }
        if step == ENDING_AT {
            match s.ending {
                Ending::Nothing => {}
                Ending::Shutdown => env.shutdown_lane(lane, 0.01),
                Ending::Reset => env.reset_lane(lane),
            }
        }
    }

    #[test]
    fn elements_are_independent_of_each_other() {
        at_every_size!(check_elements_are_independent);
    }

    #[test]
    fn a_new_envelope_is_idle_everywhere_and_release_all_ends_every_element() {
        at_every_size!(check_release_all);
    }

    /// Each element of an `N`-register envelope follows exactly the single
    /// envelope given the same settings and events.
    fn check_elements_are_independent<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        for looping in [false, true] {
            let mut together = DadsrEnvelope::<N>::analog(SAMPLE_RATE);
            configure_shared(&mut together, looping);
            for element in 0..len {
                configure_element(&mut together, element, schedule(element));
            }
            let mut trace = Vec::new();
            for step in 0..STEPS {
                if step == RATE_CHANGE_AT {
                    together.set_sample_rate(2.0 * SAMPLE_RATE);
                }
                for element in 0..len {
                    apply_events(&mut together, element, schedule(element), step);
                }
                let output = together.render_audio();
                trace.push(
                    (0..len)
                        .map(|element| {
                            (
                                output.lane(element).to_bits(),
                                together.is_idle_lane(element),
                            )
                        })
                        .collect::<Vec<_>>(),
                );
            }

            for element in 0..len {
                let s = schedule(element);
                let mut alone = DadsrEnvelope::<1>::analog(SAMPLE_RATE);
                configure_shared(&mut alone, looping);
                configure_element(&mut alone, 0, s);
                let mut peak = 0.0f32;
                for step in 0..STEPS {
                    if step == RATE_CHANGE_AT {
                        alone.set_sample_rate(2.0 * SAMPLE_RATE);
                    }
                    apply_events(&mut alone, 0, s, step);
                    let value = alone.render_audio().lane(0);
                    peak = peak.max(value);
                    assert_eq!(
                        trace[step][element],
                        (value.to_bits(), alone.is_idle_lane(0)),
                        "N={N} looping {looping} element {element} step {step}"
                    );
                }
                assert!(
                    peak > 0.9,
                    "N={N} element {element} never rose, peak {peak}"
                );
            }
        }
    }

    fn check_release_all<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut env = DadsrEnvelope::<N>::linear(SAMPLE_RATE);
        env.set_attack_seconds(0.002);
        env.set_decay_seconds(0.002);
        env.set_release_seconds(0.004);
        assert!((0..len).all(|element| env.is_idle_lane(element)));

        for element in 0..len {
            env.trigger_lane(element);
        }
        for _ in 0..20 {
            env.render_audio();
        }
        assert!((0..len).all(|element| !env.is_idle_lane(element)));

        env.release_all();
        for _ in 0..8 {
            env.render_audio();
        }
        let output = env.render_audio();
        for element in 0..len {
            assert_eq!(output.lane(element), 0.0, "N={N} element {element}");
            assert!(env.is_idle_lane(element), "N={N} element {element}");
        }
    }
}
