//! Engine-local internal-rate adaptation.
//!
//! Chooses full-rate passthrough or half-rate DSP plus [`crate::dsp::upsampler`]
//! reconstruction. The `downsampling` feature is a quality tradeoff — when
//! enabled, DSP renders at half the internal sample rate and upsampler
//! reconstructs the output. Feature selection is the Makefile's responsibility.

#[cfg(not(feature = "downsampling"))]
pub use full_rate::RateAdapter;
#[cfg(feature = "downsampling")]
pub use half_rate::RateAdapter;

#[cfg(not(feature = "downsampling"))]
mod full_rate {
    /// Passes frames through at the external rate (no `downsampling` feature).
    #[derive(Default)]
    pub struct RateAdapter {
        frame: (f32, f32),
    }

    impl RateAdapter {
        /// The rate the DSP runs at for a given external rate.
        pub const fn internal_sample_rate(external_sample_rate: f32) -> f32 {
            external_sample_rate
        }

        /// Whether the DSP must render a frame before the next output.
        pub const fn needs_render(&self) -> bool {
            true
        }

        /// Hands over a rendered frame.
        pub fn submit(&mut self, frame: (f32, f32)) {
            self.frame = frame;
        }

        /// The frame to output now.
        pub const fn output(&self) -> (f32, f32) {
            self.frame
        }

        /// Moves on to the next output frame.
        pub const fn advance(&mut self) {}
    }
}

#[cfg(any(test, feature = "downsampling"))]
mod half_rate {
    use crate::dsp::upsampler::Upsampler;

    /// Renders at half the external rate and reconstructs the output (`downsampling` feature).
    #[derive(Default)]
    pub struct RateAdapter {
        upsampler: Upsampler,
    }

    impl RateAdapter {
        /// The rate the DSP runs at for a given external rate.
        pub fn internal_sample_rate(external_sample_rate: f32) -> f32 {
            (external_sample_rate * 0.5).max(1.0)
        }

        /// Whether the DSP must render a frame before the next output.
        pub const fn needs_render(&self) -> bool {
            self.upsampler.needs_input()
        }

        /// Hands over a rendered frame.
        pub fn submit(&mut self, frame: (f32, f32)) {
            self.upsampler.submit(frame);
        }

        /// The frame to output now.
        pub fn output(&self) -> (f32, f32) {
            self.upsampler.output()
        }

        /// Moves on to the next output frame.
        pub fn advance(&mut self) {
            self.upsampler.advance();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::half_rate::RateAdapter;

    #[test]
    fn half_rate_internal_sample_rate_is_half_the_external_rate() {
        assert_eq!(RateAdapter::internal_sample_rate(48_000.0), 24_000.0);
    }

    #[test]
    fn half_rate_requests_one_render_for_each_output_pair() {
        let mut adapter = RateAdapter::default();

        assert!(adapter.needs_render());
        adapter.submit((1.0, -1.0));
        let _ = adapter.output();
        adapter.advance();

        assert!(!adapter.needs_render());
        let _ = adapter.output();
        adapter.advance();

        assert!(adapter.needs_render());
    }
}
