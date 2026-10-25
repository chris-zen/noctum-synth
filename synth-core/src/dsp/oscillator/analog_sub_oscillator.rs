use crate::{
    dsp::oscillator::blep::{BandlimitingMethod, PulseBlepState, blep_pulse_prepared},
    math::WideF32,
    wrap01,
};

/// One-octave-down square sub oscillator.
pub struct AnalogSubOscillator {
    phase: WideF32,
    phase_inc: WideF32,
    pulse: PulseBlepState,
}

impl Default for AnalogSubOscillator {
    fn default() -> Self {
        Self {
            phase: WideF32::ZERO,
            phase_inc: WideF32::ZERO,
            pulse: PulseBlepState::new(WideF32::splat(0.5)),
        }
    }
}

impl AnalogSubOscillator {
    pub fn reset(&mut self) {
        self.phase = WideF32::ZERO;
    }

    pub fn reset_lane(&mut self, lane: usize) {
        self.phase = self.phase.replace_lane(lane, 0.0);
    }

    pub fn render_audio(&mut self, osc1_phase_increment: WideF32) -> WideF32 {
        let increment = osc1_phase_increment * WideF32::splat(0.5);
        if increment != self.phase_inc {
            self.phase_inc = increment;
            self.pulse.set_phase_inc(increment);
        }
        let phi = self.phase;
        self.phase += self.phase_inc;
        self.phase = wrap01(self.phase);
        -blep_pulse_prepared(phi, self.phase_inc, &self.pulse, BandlimitingMethod::Blep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_pitch_increment_matches_the_previous_frequency_conversion() {
        for rate in [24_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for frequency in [0.0, 16.0, 55.0, 440.0, 1_263.157_8, rate * 0.499] {
                let mut sub = AnalogSubOscillator::default();
                let mut phase = WideF32::ZERO;
                let old_increment = WideF32::splat(frequency) * WideF32::splat(0.5 / rate);
                let shared_increment = WideF32::splat(frequency) * WideF32::splat(1.0 / rate);
                assert_eq!(old_increment, shared_increment * WideF32::splat(0.5));
                for _ in 0..512 {
                    let expected = -crate::dsp::oscillator::blep::blep_pulse(
                        phase,
                        old_increment,
                        WideF32::splat(0.5),
                        BandlimitingMethod::Blep,
                    );
                    assert_eq!(sub.render_audio(shared_increment), expected);
                    phase = wrap01(phase + old_increment);
                }
            }
        }
    }

    #[test]
    fn half_frequency_square_starts_positive() {
        let sample_rate = 44100.0;
        let mut sub = AnalogSubOscillator::default();
        let increment = WideF32::splat(440.0) * WideF32::splat(1.0 / sample_rate);

        let mut positive_count = 0;
        for _ in 0..50 {
            if sub.render_audio(increment).to_array()[0] > 0.0 {
                positive_count += 1;
            }
        }
        assert_eq!(
            positive_count, 50,
            "first 50 samples should all be positive"
        );
    }
}
