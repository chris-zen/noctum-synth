use crate::math::{F32, WideF32, vector::Vectorised};

const CUTOFF_HZ: f32 = 3.5;

/// One DC-blocking filter per element of a vector of `N` registers.
pub struct DcBlocker<const N: usize> {
    previous_input: Vectorised<WideF32, N>,
    previous_output: Vectorised<WideF32, N>,
    coefficient: f32,
}

impl<const N: usize> DcBlocker<N> {
    pub fn new(sample_rate: f32) -> Self {
        let coefficient = F32(-core::f32::consts::TAU * CUTOFF_HZ / sample_rate.max(1.0))
            .exp()
            .as_f32();
        Self {
            previous_input: Vectorised::ZERO,
            previous_output: Vectorised::ZERO,
            coefficient,
        }
    }

    pub fn process(&mut self, input: Vectorised<WideF32, N>) -> Vectorised<WideF32, N> {
        let output = input - self.previous_input + self.previous_output * self.coefficient;
        self.previous_input = input;
        self.previous_output = output;
        output
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.previous_input = self.previous_input.replace_lane(lane, 0.0);
        self.previous_output = self.previous_output.replace_lane(lane, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern crate std;
    use std::vec::Vec;

    const SAMPLE_RATE: f32 = 44_100.0;

    /// Runs a check with one, two and three registers, so that elements
    /// cross register boundaries whatever the width of the build.
    macro_rules! at_every_size {
        ($check:ident) => {
            $check::<1>();
            $check::<2>();
            $check::<3>();
        };
    }

    #[test]
    fn removes_dc_offset_within_about_a_quarter_second() {
        at_every_size!(check_removes_dc_offset);
    }

    #[test]
    fn preserves_low_bass_energy() {
        at_every_size!(check_preserves_low_bass_energy);
    }

    #[test]
    fn reset_lane_clears_only_that_lane() {
        at_every_size!(check_reset_lane);
    }

    #[test]
    fn elements_are_independent_of_each_other() {
        at_every_size!(check_elements_are_independent);
    }

    #[test]
    fn dc_decay_is_stable_across_sample_rates() {
        fn output_after(sample_rate: f32, seconds: f32) -> f32 {
            let mut blocker = DcBlocker::<1>::new(sample_rate);
            let samples = (sample_rate * seconds) as usize;
            let mut output = 0.0;
            for _ in 0..samples {
                output = blocker.process(Vectorised::splat(1.0)).lane(0);
            }
            output
        }

        let at_24k = output_after(24_000.0, 0.1);
        let at_44k = output_after(44_100.0, 0.1);
        let at_48k = output_after(48_000.0, 0.1);
        assert!(
            (at_24k - at_44k).abs() < 0.001,
            "24k={at_24k} 44.1k={at_44k}"
        );
        assert!(
            (at_48k - at_44k).abs() < 0.001,
            "48k={at_48k} 44.1k={at_44k}"
        );
    }

    fn check_removes_dc_offset<const N: usize>() {
        let mut blocker = DcBlocker::<N>::new(SAMPLE_RATE);
        let settle = (SAMPLE_RATE * 0.25) as usize;
        let measure = (SAMPLE_RATE * 0.02) as usize;
        let mut measured = Vec::with_capacity(measure);

        for i in 0..(settle + measure) {
            let output = blocker.process(Vectorised::splat(0.5));
            if i >= settle {
                measured.push(output.lane(Vectorised::<WideF32, N>::LEN - 1));
            }
        }

        assert!(
            mean(&measured).abs() < 0.01,
            "N={N}: DC should settle near zero, mean={}",
            mean(&measured)
        );
    }

    fn check_preserves_low_bass_energy<const N: usize>() {
        let mut blocker = DcBlocker::<N>::new(SAMPLE_RATE);
        let frequency = 40.0;
        let step = core::f32::consts::TAU * frequency / SAMPLE_RATE;
        let settle = (SAMPLE_RATE * 0.1) as usize;
        let measure = (SAMPLE_RATE * 0.1) as usize;
        let mut phase = 0.0f32;
        let mut blocked = Vec::with_capacity(measure);
        let mut dry = Vec::with_capacity(measure);

        for i in 0..(settle + measure) {
            let sample = phase.sin();
            phase += step;
            let output = blocker.process(Vectorised::splat(sample)).lane(0);
            if i >= settle {
                blocked.push(output);
                dry.push(sample);
            }
        }

        let blocked_rms = rms(&blocked);
        let dry_rms = rms(&dry);
        assert!(
            (blocked_rms / dry_rms - 1.0).abs() < 0.05,
            "N={N}: 40 Hz should stay within 5%, blocked_rms={blocked_rms} dry_rms={dry_rms}"
        );
    }

    fn check_reset_lane<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        for reset in 0..len {
            let mut blocker = DcBlocker::<N>::new(SAMPLE_RATE);
            for _ in 0..100 {
                let _ = blocker.process(Vectorised::splat(1.0));
            }
            let before = (blocker.previous_input, blocker.previous_output);
            blocker.reset_lane(reset);
            for element in 0..len {
                let expected = |before: f32| if element == reset { 0.0 } else { before };
                assert_eq!(
                    blocker.previous_input.lane(element),
                    expected(before.0.lane(element)),
                    "N={N} reset {reset} input {element}"
                );
                assert_eq!(
                    blocker.previous_output.lane(element),
                    expected(before.1.lane(element)),
                    "N={N} reset {reset} output {element}"
                );
            }
        }
    }

    /// Every element behaves exactly like a blocker that processes it alone.
    fn check_elements_are_independent<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut together = DcBlocker::<N>::new(SAMPLE_RATE);
        let mut alone: Vec<DcBlocker<1>> = (0..len).map(|_| DcBlocker::new(SAMPLE_RATE)).collect();

        for step in 0..2_000 {
            let input = |element: usize| {
                let scale = element as f32 + 1.0;
                0.2 * scale + (step as f32 * 0.01 * scale).sin()
            };
            let output = together.process(Vectorised::from_fn(input));
            for (element, blocker) in alone.iter_mut().enumerate() {
                let expected = blocker.process(Vectorised::splat(input(element))).lane(0);
                assert_eq!(
                    output.lane(element).to_bits(),
                    expected.to_bits(),
                    "N={N} element {element} step {step}"
                );
            }
        }
    }

    fn mean(samples: &[f32]) -> f32 {
        samples.iter().sum::<f32>() / samples.len() as f32
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }
}
