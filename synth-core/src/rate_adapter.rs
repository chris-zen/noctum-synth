//! Engine-local internal-rate adaptation.
//!
//! Chooses full-rate passthrough or a reduced DSP rate plus reconstruction.
//! Reduced rates are a quality tradeoff, one feature each: `downsampling`
//! renders at 1/2 of the external rate ([`crate::dsp::upsampler`]),
//! `downsampling-3-2` at 2/3 and `downsampling-4-3` at 3/4
//! ([`crate::dsp::rational_upsampler`]). Feature selection is the Makefile's
//! responsibility.

#[cfg(any(
    all(feature = "downsampling", feature = "downsampling-3-2"),
    all(feature = "downsampling", feature = "downsampling-4-3"),
    all(feature = "downsampling-3-2", feature = "downsampling-4-3"),
))]
compile_error!("enable at most one of downsampling, downsampling-3-2 and downsampling-4-3");

#[cfg(not(any(
    feature = "downsampling",
    feature = "downsampling-3-2",
    feature = "downsampling-4-3"
)))]
pub use full_rate::RateAdapter;
#[cfg(feature = "downsampling")]
pub use half_rate::RateAdapter;
#[cfg(feature = "downsampling-4-3")]
pub use rational::FourToThreeAdapter as RateAdapter;
#[cfg(feature = "downsampling-3-2")]
pub use rational::ThreeToTwoAdapter as RateAdapter;

#[cfg(not(any(
    feature = "downsampling",
    feature = "downsampling-3-2",
    feature = "downsampling-4-3"
)))]
mod full_rate {
    /// Passes frames through at the external rate (no `downsampling` feature).
    #[derive(Clone, Default)]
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
    #[derive(Clone, Default)]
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

#[cfg(any(test, feature = "downsampling-3-2", feature = "downsampling-4-3"))]
mod rational {
    use crate::dsp::rational_upsampler::RationalUpsampler;

    /// Renders at `M/L` of the external rate and reconstructs the output.
    #[derive(Clone, Default)]
    pub struct RationalRateAdapter<const L: usize, const M: usize> {
        upsampler: RationalUpsampler<L, M>,
    }

    /// 2/3 of the external rate (`downsampling-3-2`): 32 kHz for 48 kHz out.
    #[allow(dead_code)]
    pub type ThreeToTwoAdapter = RationalRateAdapter<3, 2>;
    /// 3/4 of the external rate (`downsampling-4-3`): 36 kHz for 48 kHz out.
    #[allow(dead_code)]
    pub type FourToThreeAdapter = RationalRateAdapter<4, 3>;

    impl<const L: usize, const M: usize> RationalRateAdapter<L, M> {
        /// The rate the DSP runs at for a given external rate.
        pub fn internal_sample_rate(external_sample_rate: f32) -> f32 {
            RationalUpsampler::<L, M>::input_rate(external_sample_rate).max(1.0)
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

    #[test]
    fn three_to_two_internal_sample_rate_is_two_thirds_of_the_external_rate() {
        assert_eq!(
            super::rational::ThreeToTwoAdapter::internal_sample_rate(48_000.0),
            32_000.0
        );
    }
}
