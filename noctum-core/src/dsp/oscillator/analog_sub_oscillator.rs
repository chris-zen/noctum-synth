use noctum_placement::audio_rate;

use crate::{
    dsp::oscillator::blep::{BandlimitingMethod, PulseBlepState, blep_pulse_prepared},
    math::{WideF32, vector::Vectorised},
};

/// One-octave-down square sub oscillator per element of a vector of `N` registers.
pub struct AnalogSubOscillator<const N: usize> {
    phase: Vectorised<WideF32, N>,
    phase_inc: Vectorised<WideF32, N>,
    pulse: PulseBlepState<N>,
}

impl<const N: usize> Default for AnalogSubOscillator<N> {
    fn default() -> Self {
        Self {
            phase: Vectorised::ZERO,
            phase_inc: Vectorised::ZERO,
            pulse: PulseBlepState::new(Vectorised::splat(0.5)),
        }
    }
}

impl<const N: usize> AnalogSubOscillator<N> {
    pub fn reset(&mut self) {
        self.phase = Vectorised::ZERO;
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.phase = self.phase.replace_lane(lane, 0.0);
    }

    #[audio_rate]
    pub fn render_audio(
        &mut self,
        osc1_phase_increment: Vectorised<WideF32, N>,
    ) -> Vectorised<WideF32, N> {
        let increment = osc1_phase_increment * 0.5;
        if increment != self.phase_inc {
            self.phase_inc = increment;
            self.pulse.set_phase_inc(increment);
        }
        let phi = self.phase;
        self.phase += self.phase_inc;
        self.phase = self.phase.wrap01();
        -blep_pulse_prepared(phi, self.phase_inc, &self.pulse, BandlimitingMethod::Blep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::testing::at_every_size;

    type V<const N: usize> = Vectorised<WideF32, N>;

    #[test]
    fn shared_pitch_increment_matches_the_previous_frequency_conversion() {
        at_every_size!(check_shared_pitch_increment);
    }

    fn check_shared_pitch_increment<const N: usize>() {
        for rate in [24_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for frequency in [0.0, 16.0, 55.0, 440.0, 1_263.157_8, rate * 0.499] {
                let mut sub = AnalogSubOscillator::<N>::default();
                let mut phase = V::<N>::ZERO;
                let old_increment = V::<N>::splat(frequency) * (0.5 / rate);
                let shared_increment = V::<N>::splat(frequency) * (1.0 / rate);
                assert_eq!(old_increment, shared_increment * 0.5);
                for _ in 0..512 {
                    let expected = -crate::dsp::oscillator::blep::blep_pulse(
                        phase,
                        old_increment,
                        V::<N>::splat(0.5),
                        BandlimitingMethod::Blep,
                    );
                    assert_eq!(sub.render_audio(shared_increment), expected);
                    phase = (phase + old_increment).wrap01();
                }
            }
        }
    }

    #[test]
    fn half_frequency_square_starts_positive() {
        at_every_size!(check_half_frequency_square_starts_positive);
    }

    fn check_half_frequency_square_starts_positive<const N: usize>() {
        let sample_rate = 44100.0;
        let mut sub = AnalogSubOscillator::<N>::default();
        let increment = V::<N>::splat(440.0) * (1.0 / sample_rate);

        let mut positive_count = 0;
        for _ in 0..50 {
            let output = sub.render_audio(increment);
            if (0..V::<N>::LEN).all(|element| output.lane(element) > 0.0) {
                positive_count += 1;
            }
        }
        assert_eq!(
            positive_count, 50,
            "first 50 samples should all be positive"
        );
    }

    #[test]
    fn elements_run_independently_and_reset_lane_touches_one() {
        at_every_size!(check_elements_run_independently);
    }

    fn check_elements_run_independently<const N: usize>() {
        let increments = V::<N>::from_fn(|i| (110.0 * (1 + i) as f32) / 48_000.0);
        let mut together = AnalogSubOscillator::<N>::default();
        let mut alone: [AnalogSubOscillator<1>; 3 * 16] =
            core::array::from_fn(|_| AnalogSubOscillator::default());
        for step in 0..600 {
            if step == 300 {
                together.reset_lane(V::<N>::LEN - 1);
                alone[V::<N>::LEN - 1].reset_lane(0);
            }
            let output = together.render_audio(increments);
            for (element, oscillator) in alone.iter_mut().take(V::<N>::LEN).enumerate() {
                let single = oscillator
                    .render_audio(V::<1>::from_fn(|_| increments.lane(element)))
                    .lane(0);
                assert_eq!(output.lane(element).to_bits(), single.to_bits());
            }
        }
    }
}
