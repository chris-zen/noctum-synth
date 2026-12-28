use noctum_placement::audio_rate;

use crate::math::{F32, WideF32, vector::Vectorised};

pub const DEFAULT_PARAMETER_SMOOTHING_SECONDS: f32 = 0.005;

const SETTLE_EPSILON: f32 = 1e-5;

pub fn smoothing_coefficient(sample_rate: f32, time_seconds: f32) -> f32 {
    let tau_samples =
        (sample_rate.max(1.0) * time_seconds.max(1.0 / sample_rate.max(1.0))).max(1.0);
    1.0 - F32(-1.0 / tau_samples).exp().as_f32()
}

pub fn smoothing_coefficient_euler_approx(sample_rate: f32, time_seconds: f32) -> f32 {
    (1.0 / (sample_rate.max(1.0) * time_seconds.max(1.0 / sample_rate.max(1.0)))).clamp(0.0, 1.0)
}

/// One-pole smoother for a single control value.
///
/// The value it holds is always finite: non-finite targets are dropped at the
/// setters rather than checked on every rendered sample.
#[derive(Clone, Copy, Debug)]
pub struct ParameterSmoother {
    current: f32,
    target: f32,
    coefficient: f32,
    time_seconds: f32,
}

impl ParameterSmoother {
    pub fn new(initial: f32, sample_rate: f32, time_seconds: f32) -> Self {
        let mut smoother = Self {
            current: initial,
            target: initial,
            coefficient: 0.0,
            time_seconds,
        };
        smoother.set_sample_rate(sample_rate);
        smoother
    }

    pub fn with_coefficient(initial: f32, coefficient: f32) -> Self {
        Self {
            current: initial,
            target: initial,
            coefficient: coefficient.clamp(0.0, 1.0),
            time_seconds: DEFAULT_PARAMETER_SMOOTHING_SECONDS,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.coefficient = smoothing_coefficient(sample_rate, self.time_seconds);
    }

    pub fn set_coefficient(&mut self, coefficient: f32) {
        self.coefficient = coefficient.clamp(0.0, 1.0);
    }

    /// Sets the value to move toward. A NaN or infinite target is ignored: one
    /// would make `current` non-finite for good, since every later step is
    /// computed from it.
    pub fn set_target(&mut self, target: f32) {
        if target.is_finite() {
            self.target = target;
        }
    }

    /// Jumps to `value`. A NaN or infinite value is ignored, as in
    /// [`Self::set_target`].
    pub fn snap(&mut self, value: f32) {
        if value.is_finite() {
            self.current = value;
            self.target = value;
        }
    }

    pub fn value(&self) -> f32 {
        self.current
    }

    pub fn target(&self) -> f32 {
        self.target
    }

    #[audio_rate]
    pub fn render_audio(&mut self) -> f32 {
        self.advance_toward(self.target);
        self.current
    }

    #[audio_rate]
    pub fn next_toward(&mut self, target: f32) -> f32 {
        self.set_target(target);
        self.render_audio()
    }

    fn advance_toward(&mut self, target: f32) {
        let delta = target - self.current;
        if delta.abs() < SETTLE_EPSILON {
            self.current = target;
            return;
        }
        self.current += delta * self.coefficient;
    }
}

/// One smoother per element of a vector of `N` registers.
///
/// The control-rate setters ignore non-finite targets element by element, as
/// [`ParameterSmoother`] does. [`Self::next_toward`] runs on the render path and
/// takes its target as given.
#[derive(Clone, Copy, Debug)]
pub struct WideParameterSmoother<const N: usize> {
    current: Vectorised<WideF32, N>,
    target: Vectorised<WideF32, N>,
    coefficient: f32,
    time_seconds: f32,
    use_euler_coeff: bool,
}

impl<const N: usize> WideParameterSmoother<N> {
    pub fn new(initial: f32, sample_rate: f32, time_seconds: f32) -> Self {
        let mut smoother = Self {
            current: Vectorised::splat(initial),
            target: Vectorised::splat(initial),
            coefficient: 0.0,
            time_seconds,
            use_euler_coeff: false,
        };
        smoother.set_sample_rate(sample_rate);
        smoother
    }

    pub fn with_euler_coefficient(initial: f32, sample_rate: f32, time_seconds: f32) -> Self {
        Self {
            current: Vectorised::splat(initial),
            target: Vectorised::splat(initial),
            coefficient: smoothing_coefficient_euler_approx(sample_rate, time_seconds),
            time_seconds,
            use_euler_coeff: true,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.coefficient = if self.use_euler_coeff {
            smoothing_coefficient_euler_approx(sample_rate, self.time_seconds)
        } else {
            smoothing_coefficient(sample_rate, self.time_seconds)
        };
    }

    pub fn set_target_all(&mut self, target: f32) {
        if target.is_finite() {
            self.target = Vectorised::splat(target);
        }
    }

    pub fn set_target_lanes(&mut self, target: Vectorised<WideF32, N>) {
        self.target = Vectorised::select(target.is_finite(), target, self.target);
    }

    pub fn set_target_lane(&mut self, lane: usize, target: f32) {
        if target.is_finite() {
            self.target = self.target.replace_lane(lane, target);
        }
    }

    pub fn snap_lane(&mut self, lane: usize, value: f32) {
        if value.is_finite() {
            self.current = self.current.replace_lane(lane, value);
            self.target = self.target.replace_lane(lane, value);
        }
    }

    pub fn snap_all(&mut self, value: f32) {
        if value.is_finite() {
            let value = Vectorised::splat(value);
            self.current = value;
            self.target = value;
        }
    }

    pub fn value(&self) -> Vectorised<WideF32, N> {
        self.current
    }

    pub fn target(&self) -> Vectorised<WideF32, N> {
        self.target
    }

    #[audio_rate]
    pub fn render_audio(&mut self) -> Vectorised<WideF32, N> {
        self.advance_toward(self.target);
        self.current
    }

    #[audio_rate]
    pub fn next_toward(&mut self, target: Vectorised<WideF32, N>) -> Vectorised<WideF32, N> {
        self.target = target;
        self.render_audio()
    }

    fn advance_toward(&mut self, target: Vectorised<WideF32, N>) {
        let delta = target - self.current;
        let settled = delta.abs().lt(Vectorised::splat(SETTLE_EPSILON));
        self.current = Vectorised::select(settled, target, self.current + delta * self.coefficient);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::testing::at_every_size;

    #[test]
    fn snap_is_immediate() {
        let mut smoother = ParameterSmoother::new(0.0, 44_100.0, 0.005);
        smoother.snap(0.75);
        assert_eq!(smoother.render_audio(), 0.75);
    }

    #[test]
    fn ramp_approaches_target_and_settles_exactly() {
        let mut smoother = ParameterSmoother::new(0.0, 44_100.0, 0.005);
        smoother.set_target(1.0);
        for _ in 0..10_000 {
            smoother.render_audio();
        }
        assert_eq!(smoother.value(), 1.0);
    }

    #[test]
    fn epsilon_settle_reaches_exact_zero() {
        let mut smoother = ParameterSmoother::new(1.0, 44_100.0, 0.005);
        smoother.set_target(0.0);
        for _ in 0..10_000 {
            smoother.render_audio();
        }
        assert_eq!(smoother.value(), 0.0);
    }

    #[test]
    fn non_finite_targets_leave_the_smoother_usable() {
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut smoother = ParameterSmoother::new(0.25, 44_100.0, 0.005);
            smoother.set_target(bad);
            smoother.snap(bad);
            assert_eq!(smoother.next_toward(bad), 0.25, "{bad}");
            smoother.set_target(1.0);
            for _ in 0..10_000 {
                smoother.render_audio();
            }
            assert_eq!(smoother.value(), 1.0, "{bad}");
        }
    }

    #[test]
    fn wide_non_finite_targets_are_ignored_per_element() {
        at_every_size!(check_non_finite_targets);
    }

    #[test]
    fn coefficient_clamps_at_extreme_sample_rate() {
        let coeff = smoothing_coefficient(1.0, 0.005);
        assert!((0.0..=1.0).contains(&coeff));
    }

    #[test]
    fn wide_lane_independence() {
        at_every_size!(check_lane_independence);
    }

    #[test]
    fn wide_snap_lane_leaves_other_lanes() {
        at_every_size!(check_snap_lane);
    }

    #[test]
    fn wide_target_setters_cover_all_lanes_or_each_lane() {
        at_every_size!(check_target_setters);
    }

    #[test]
    fn every_element_matches_a_scalar_smoother() {
        at_every_size!(check_matches_scalar);
    }

    #[test]
    fn euler_coefficient_elements_match_a_scalar_smoother() {
        at_every_size!(check_euler_matches_scalar);
    }

    fn check_lane_independence<const N: usize>() {
        let last = Vectorised::<WideF32, N>::LEN - 1;
        if last == 0 {
            return;
        }
        let mut smoother = WideParameterSmoother::<N>::new(0.0, 44_100.0, 0.005);
        smoother.snap_lane(0, 1.0);
        smoother.set_target_lane(last, 0.5);
        let output = smoother.render_audio();
        assert!((output.lane(0) - 1.0).abs() < 1e-6, "N={N}");
        assert!(output.lane(last) > 0.0, "N={N}");
        assert!(output.lane(last) < 0.5, "N={N}");
        for lane in 1..last {
            assert_eq!(output.lane(lane), 0.0, "N={N} lane {lane}");
        }
    }

    fn check_non_finite_targets<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut smoother = WideParameterSmoother::<N>::new(0.25, 44_100.0, 0.005);
            smoother.set_target_all(bad);
            smoother.snap_all(bad);
            smoother.set_target_lane(0, bad);
            smoother.snap_lane(len - 1, bad);
            assert_eq!(smoother.render_audio(), Vectorised::splat(0.25), "N={N}");

            // Only the bad element keeps its old target.
            let mixed =
                Vectorised::<WideF32, N>::from_fn(|lane| if lane == 0 { bad } else { 0.75 });
            smoother.set_target_lanes(mixed);
            for lane in 0..len {
                let expected = if lane == 0 { 0.25 } else { 0.75 };
                assert_eq!(smoother.target().lane(lane), expected, "N={N} lane {lane}");
            }
        }
    }

    fn check_snap_lane<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        for snapped in 0..len {
            let mut smoother = WideParameterSmoother::<N>::new(0.25, 44_100.0, 0.005);
            smoother.snap_lane(snapped, 0.9);
            for lane in 0..len {
                let expected = if lane == snapped { 0.9 } else { 0.25 };
                assert_eq!(smoother.value().lane(lane), expected, "N={N} {snapped}");
                assert_eq!(smoother.target().lane(lane), expected, "N={N} {snapped}");
            }
        }
    }

    fn check_target_setters<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut smoother = WideParameterSmoother::<N>::new(0.0, 44_100.0, 0.005);
        smoother.set_target_all(0.5);
        assert_eq!(smoother.target(), Vectorised::splat(0.5), "N={N}");

        let targets = Vectorised::<WideF32, N>::from_fn(|lane| lane as f32 * 0.25);
        smoother.set_target_lanes(targets);
        assert_eq!(smoother.target(), targets, "N={N}");
        for lane in 0..len {
            assert_eq!(smoother.target().lane(lane), lane as f32 * 0.25, "N={N}");
        }
    }

    /// Each element moves exactly like a scalar smoother with its own start and
    /// target, including the exact settle at the end.
    fn check_matches_scalar<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let initial = |lane: usize| lane as f32 * 0.02 - 0.2;
        let target = |lane: usize| 0.9 - lane as f32 * 0.05;

        let mut wide = WideParameterSmoother::<N>::new(0.0, 44_100.0, 0.005);
        let mut scalars: [ParameterSmoother; 24] =
            core::array::from_fn(|_| ParameterSmoother::new(0.0, 44_100.0, 0.005));
        for (lane, scalar) in scalars.iter_mut().take(len).enumerate() {
            wide.snap_lane(lane, initial(lane));
            scalar.snap(initial(lane));
            wide.set_target_lane(lane, target(lane));
            scalar.set_target(target(lane));
        }

        for step in 0..6_000 {
            let output = wide.render_audio();
            for (lane, scalar) in scalars.iter_mut().take(len).enumerate() {
                assert_eq!(
                    output.lane(lane).to_bits(),
                    scalar.render_audio().to_bits(),
                    "N={N} lane {lane} step {step}"
                );
            }
        }
        for lane in 0..len {
            assert_eq!(wide.value().lane(lane), target(lane), "N={N} lane {lane}");
        }
    }

    fn check_euler_matches_scalar<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut wide = WideParameterSmoother::<N>::with_euler_coefficient(0.0, 1_000.0, 0.005);
        let mut scalar = ParameterSmoother::with_coefficient(
            0.0,
            smoothing_coefficient_euler_approx(1_000.0, 0.005),
        );
        scalar.set_target(1.0);
        wide.set_target_all(1.0);
        for step in 0..200 {
            let output = wide.render_audio();
            let expected = scalar.render_audio();
            for lane in 0..len {
                assert_eq!(
                    output.lane(lane).to_bits(),
                    expected.to_bits(),
                    "N={N} lane {lane} step {step}"
                );
            }
        }
    }
}
