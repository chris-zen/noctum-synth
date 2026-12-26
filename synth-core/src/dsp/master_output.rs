//! The end of an instrument's signal path, after its layers are summed.

use crate::dsp::{
    lookahead_limiter::LookaheadLimiter,
    parameter_smoother::{DEFAULT_PARAMETER_SMOOTHING_SECONDS, ParameterSmoother},
};

/// Limits the sum of the layers, sets its volume and guards the host from
/// samples it cannot play.
pub struct MasterOutput {
    limiter: LookaheadLimiter,
    volume: ParameterSmoother,
}

impl MasterOutput {
    /// Starts at full volume.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            limiter: LookaheadLimiter::new(sample_rate),
            volume: ParameterSmoother::new(1.0, sample_rate, DEFAULT_PARAMETER_SMOOTHING_SECONDS),
        }
    }

    /// Moves smoothly to another volume.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume.set_target(volume);
    }

    /// The volume last set.
    pub fn volume(&self) -> f32 {
        self.volume.target()
    }

    /// Forgets the audio in the limiter, and keeps the volume.
    pub fn reset(&mut self) {
        self.limiter.reset();
    }

    /// Whether the limiter lowers the level, or did for a recent peak.
    pub fn is_limiting(&self) -> bool {
        self.limiter.is_engaged()
    }

    /// The next output frame. `gain` comes on top of the volume, for a fade.
    #[inline(always)]
    pub fn next(&mut self, left: f32, right: f32, gain: f32) -> (f32, f32) {
        let (left, right) = self.limiter.next(left, right);
        let gain = self.volume.render_audio() * gain;
        (output_sample(left * gain), output_sample(right * gain))
    }
}

/// Final guard before the host: full scale at most, and silence in place of a
/// NaN, which `clamp` would pass through to the converter.
#[inline(always)]
fn output_sample(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-1.0, 1.0)
    }
}

/// Writes a stereo frame to a host's frame of any number of channels: the mean
/// to one channel, and the pair again and again to more than two.
#[inline(always)]
pub fn write_frame(frame: &mut [f32], (left, right): (f32, f32)) {
    if let [mono] = frame {
        *mono = (0.5 * (left + right)).clamp(-1.0, 1.0);
        return;
    }
    for (channel, sample) in frame.iter_mut().enumerate() {
        *sample = if channel % 2 == 0 { left } else { right };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;

    fn settled(output: &mut MasterOutput, input: f32, gain: f32) -> (f32, f32) {
        (0..4_800)
            .map(|_| output.next(input, -input, gain))
            .last()
            .unwrap()
    }

    #[test]
    fn volume_and_gain_scale_the_output() {
        let mut output = MasterOutput::new(SAMPLE_RATE);
        assert_eq!(settled(&mut output, 0.5, 1.0), (0.5, -0.5));
        output.set_volume(0.5);
        assert_eq!(output.volume(), 0.5);
        let (left, right) = settled(&mut output, 0.5, 0.5);
        assert!((left - 0.125).abs() < 1e-4 && (right + 0.125).abs() < 1e-4);
    }

    #[test]
    fn a_reset_keeps_the_volume() {
        let mut output = MasterOutput::new(SAMPLE_RATE);
        output.set_volume(0.25);
        settled(&mut output, 4.0, 1.0);
        assert!(output.is_limiting());
        output.reset();
        assert!(!output.is_limiting());
        assert_eq!(output.volume(), 0.25);
    }

    #[test]
    fn the_host_gets_only_samples_it_can_play() {
        assert_eq!(output_sample(f32::NAN), 0.0);
        assert_eq!(output_sample(f32::INFINITY), 1.0);
        assert_eq!(output_sample(f32::NEG_INFINITY), -1.0);
        assert_eq!(output_sample(0.25), 0.25);
    }

    #[test]
    fn a_frame_fits_any_number_of_channels() {
        let mut frame = [9.0; 5];
        write_frame(&mut frame[..1], (0.5, 0.25));
        assert_eq!(frame[0], 0.375);
        write_frame(&mut frame, (0.5, 0.25));
        assert_eq!(frame, [0.5, 0.25, 0.5, 0.25, 0.5]);
        write_frame(&mut [], (0.5, 0.25));
    }
}
