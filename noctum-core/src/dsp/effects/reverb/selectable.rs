//! Any one of the reverbs, chosen at run time.

use noctum_placement::audio_rate;

use crate::profiling::RenderContext;

#[cfg(any(
    feature = "reverb-fdn4",
    feature = "reverb-fdn8",
    feature = "reverb-fdn16"
))]
use super::FdnReverb;
#[cfg(feature = "reverb-hall")]
use super::HallReverb;
#[cfg(feature = "reverb-plate")]
use super::PlateReverb;
#[cfg(feature = "reverb-spring")]
use super::SpringReverb;
#[cfg(feature = "reverb-convolution")]
use super::{ConvolutionReverb, NoiseImpulse};
use super::{ReverbSettings, SchroederReverb, SchroederSettings};

/// Mean delay of the Schroeder combs, to turn a decay time into a feedback.
const SCHROEDER_COMB_SECONDS: f32 = 0.0379;
/// Length of the built-in convolution response, if the memory allows it.
#[cfg(feature = "reverb-convolution")]
const NOISE_SECONDS: f32 = 2.0;

/// Which reverb a [`SelectableReverb`] runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ReverbAlgorithm {
    #[default]
    Schroeder,
    Fdn4,
    Fdn8,
    Fdn16,
    Plate,
    Hall,
    Spring,
    Convolution,
}

impl ReverbAlgorithm {
    pub const ALL: [Self; 8] = [
        Self::Schroeder,
        Self::Fdn4,
        Self::Fdn8,
        Self::Fdn16,
        Self::Plate,
        Self::Hall,
        Self::Spring,
        Self::Convolution,
    ];

    /// This algorithm, or the Schroeder if this build's features leave it
    /// out.
    pub fn or_available(self) -> Self {
        let available = match self {
            Self::Schroeder => true,
            Self::Fdn4 => cfg!(feature = "reverb-fdn4"),
            Self::Fdn8 => cfg!(feature = "reverb-fdn8"),
            Self::Fdn16 => cfg!(feature = "reverb-fdn16"),
            Self::Plate => cfg!(feature = "reverb-plate"),
            Self::Hall => cfg!(feature = "reverb-hall"),
            Self::Spring => cfg!(feature = "reverb-spring"),
            Self::Convolution => cfg!(feature = "reverb-convolution"),
        };
        if available { self } else { Self::Schroeder }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Schroeder => "Schroeder",
            Self::Fdn4 => "FDN 4",
            Self::Fdn8 => "FDN 8",
            Self::Fdn16 => "FDN 16",
            Self::Plate => "Plate",
            Self::Hall => "Hall",
            Self::Spring => "Spring",
            Self::Convolution => "Convolution",
        }
    }
}

/// The state of one reverb. The `reverb-*` features choose which it can hold. Building it afresh with [`Self::new`] is also its
/// reset.
///
/// The variants are public so an instrument can drive a block with its own
/// settings, as [`SchroederReverb`] needs for its exact feedback.
#[allow(clippy::large_enum_variant, reason = "no heap to box it in")]
pub enum SelectableReverb {
    Schroeder(SchroederReverb),
    #[cfg(feature = "reverb-fdn4")]
    Fdn4(FdnReverb<4>),
    #[cfg(feature = "reverb-fdn8")]
    Fdn8(FdnReverb<8>),
    #[cfg(feature = "reverb-fdn16")]
    Fdn16(FdnReverb<16>),
    #[cfg(feature = "reverb-plate")]
    Plate(PlateReverb),
    #[cfg(feature = "reverb-hall")]
    Hall(HallReverb),
    #[cfg(feature = "reverb-spring")]
    Spring(SpringReverb),
    #[cfg(feature = "reverb-convolution")]
    Convolution(ConvolutionReverb),
}

impl Default for SelectableReverb {
    fn default() -> Self {
        Self::new(ReverbAlgorithm::default())
    }
}

impl SelectableReverb {
    /// Builds `algorithm`, or the Schroeder if this build leaves it out.
    pub fn new(algorithm: ReverbAlgorithm) -> Self {
        match algorithm {
            ReverbAlgorithm::Schroeder => Self::Schroeder(SchroederReverb::default()),
            #[cfg(feature = "reverb-fdn4")]
            ReverbAlgorithm::Fdn4 => Self::Fdn4(FdnReverb::default()),
            #[cfg(feature = "reverb-fdn8")]
            ReverbAlgorithm::Fdn8 => Self::Fdn8(FdnReverb::default()),
            #[cfg(feature = "reverb-fdn16")]
            ReverbAlgorithm::Fdn16 => Self::Fdn16(FdnReverb::default()),
            #[cfg(feature = "reverb-plate")]
            ReverbAlgorithm::Plate => Self::Plate(PlateReverb::default()),
            #[cfg(feature = "reverb-hall")]
            ReverbAlgorithm::Hall => Self::Hall(HallReverb::default()),
            #[cfg(feature = "reverb-spring")]
            ReverbAlgorithm::Spring => Self::Spring(SpringReverb::default()),
            #[cfg(feature = "reverb-convolution")]
            ReverbAlgorithm::Convolution => Self::Convolution(ConvolutionReverb::default()),
            // Left out of this build.
            #[allow(unreachable_patterns)]
            _ => Self::Schroeder(SchroederReverb::default()),
        }
    }

    pub fn algorithm(&self) -> ReverbAlgorithm {
        match self {
            Self::Schroeder(_) => ReverbAlgorithm::Schroeder,
            #[cfg(feature = "reverb-fdn4")]
            Self::Fdn4(_) => ReverbAlgorithm::Fdn4,
            #[cfg(feature = "reverb-fdn8")]
            Self::Fdn8(_) => ReverbAlgorithm::Fdn8,
            #[cfg(feature = "reverb-fdn16")]
            Self::Fdn16(_) => ReverbAlgorithm::Fdn16,
            #[cfg(feature = "reverb-plate")]
            Self::Plate(_) => ReverbAlgorithm::Plate,
            #[cfg(feature = "reverb-hall")]
            Self::Hall(_) => ReverbAlgorithm::Hall,
            #[cfg(feature = "reverb-spring")]
            Self::Spring(_) => ReverbAlgorithm::Spring,
            #[cfg(feature = "reverb-convolution")]
            Self::Convolution(_) => ReverbAlgorithm::Convolution,
        }
    }

    /// Processes one frame and returns the wet signal, or `None` when
    /// `buffer` is too short for the algorithm. Convolution uses a
    /// [`NoiseImpulse`].
    #[inline]
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: ReverbSettings,
        sample_rate: f32,
        ctx: &mut RenderContext<'_>,
    ) -> Option<(f32, f32)> {
        match self {
            Self::Schroeder(reverb) => {
                let feedback = super::decay_gain(
                    SCHROEDER_COMB_SECONDS * sample_rate,
                    settings.decay_seconds,
                    sample_rate,
                );
                let settings = SchroederSettings {
                    feedback: feedback.min(0.98),
                    damping_hz: settings.damping_hz,
                };
                reverb.next(left, right, buffer, settings, sample_rate, ctx)
            }
            #[cfg(feature = "reverb-fdn4")]
            Self::Fdn4(reverb) => reverb.next(left, right, buffer, settings, sample_rate),
            #[cfg(feature = "reverb-fdn8")]
            Self::Fdn8(reverb) => reverb.next(left, right, buffer, settings, sample_rate),
            #[cfg(feature = "reverb-fdn16")]
            Self::Fdn16(reverb) => reverb.next(left, right, buffer, settings, sample_rate),
            #[cfg(feature = "reverb-plate")]
            Self::Plate(reverb) => reverb.next(left, right, buffer, settings, sample_rate),
            #[cfg(feature = "reverb-hall")]
            Self::Hall(reverb) => reverb.next(left, right, buffer, settings, sample_rate),
            #[cfg(feature = "reverb-spring")]
            Self::Spring(reverb) => reverb.next(left, right, buffer, settings, sample_rate),
            #[cfg(feature = "reverb-convolution")]
            Self::Convolution(reverb) => {
                let response = NoiseImpulse::new(NOISE_SECONDS, sample_rate);
                reverb.next(left, right, buffer, settings, sample_rate, &response)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        create_render_context,
        dsp::effects::{ReverbAlgorithm, ReverbSettings, SelectableReverb},
    };

    extern crate std;

    use std::vec::Vec;

    const RATE: f32 = 24_000.0;
    /// One layer of the Daisy's effect memory.
    const MEMORY: usize = 48_000;

    #[test]
    fn samples_left_by_another_effect_are_never_heard() {
        for algorithm in built_in() {
            let output = render(algorithm, 1.5, MEMORY, 24_000, |_| 0.0);
            let loudest = peak(&output);
            assert!(loudest < 1.0e-4, "{}: {loudest}", algorithm.name());
        }
    }

    #[test]
    fn the_tail_rings_in_stereo_and_dies_away() {
        for algorithm in built_in() {
            let output = render(algorithm, 1.0, MEMORY, 72_000, |n| burst(n, 2_400));
            let name = algorithm.name();
            let early = energy(&output[3_600..6_000]);
            let late = energy(&output[48_000..72_000]);
            assert!(early > 1.0e-3, "{name} is silent: {early}");
            assert!(late < early * 1.0e-3, "{name}: {early} then {late}");
            let difference: f32 = output[3_600..6_000]
                .iter()
                .map(|&(l, r)| (l - r).abs())
                .sum();
            assert!(difference > 0.1, "{name} is mono: {difference}");
        }
    }

    #[test]
    fn full_scale_input_does_not_clip_inside_the_longest_tail() {
        for algorithm in built_in() {
            // The Schroeder's own level is unchanged from before.
            if algorithm == ReverbAlgorithm::Schroeder {
                continue;
            }
            // Delay memory clips at ±2, which would break proportionality.
            let loud = render(algorithm, 4.2, MEMORY, 48_000, |n| burst(n, 48_000));
            let quiet = render(algorithm, 4.2, MEMORY, 48_000, |n| burst(n, 48_000) * 0.125);
            for (index, (a, b)) in loud.iter().zip(&quiet).enumerate() {
                assert!(
                    (a.0 - b.0 * 8.0).abs() < 1.0e-3,
                    "{} clips at frame {index}",
                    algorithm.name()
                );
            }
        }
    }

    #[test]
    fn a_nan_input_does_not_stay_in_the_tank() {
        for algorithm in built_in() {
            let output = render(algorithm, 1.0, MEMORY, 24_000, |n| {
                if n == 100 { f32::NAN } else { 0.0 }
            });
            assert!(
                output[1_000..]
                    .iter()
                    .all(|&(l, r)| l.is_finite() && r.is_finite()),
                "{}",
                algorithm.name()
            );
        }
    }

    #[test]
    fn any_memory_size_is_accepted_or_refused() {
        for algorithm in built_in() {
            for memory in [0, 1, 4, 55, 100, 333, 1_000, 2_947, 9_600] {
                let output = render(algorithm, 4.2, memory, 4_000, |n| burst(n, 400));
                assert!(
                    output
                        .iter()
                        .all(|&(l, r)| l.abs() < 20.0 && r.abs() < 20.0),
                    "{} with {memory}",
                    algorithm.name()
                );
            }
        }
    }

    fn built_in() -> impl Iterator<Item = ReverbAlgorithm> {
        ReverbAlgorithm::ALL
            .into_iter()
            .filter(|&algorithm| algorithm.or_available() == algorithm)
    }

    fn render(
        algorithm: ReverbAlgorithm,
        decay_seconds: f32,
        memory: usize,
        frames: usize,
        input: impl Fn(usize) -> f32,
    ) -> Vec<(f32, f32)> {
        let mut reverb = SelectableReverb::new(algorithm);
        let mut memory = std::vec![1.5; memory];
        let settings = ReverbSettings {
            decay_seconds,
            damping_hz: 4_000.0,
        };
        let mut ctx = create_render_context!();
        (0..frames)
            .map(|n| {
                let x = input(n);
                reverb
                    .next(x, x, &mut memory, settings, RATE, &mut ctx)
                    .unwrap_or_default()
            })
            .collect()
    }

    /// Full-scale noise for the first `length` frames.
    fn burst(n: usize, length: usize) -> f32 {
        if n >= length {
            return 0.0;
        }
        let mixed = (n as u32).wrapping_mul(2_654_435_761);
        if mixed & 0x8000 == 0 { 1.0 } else { -1.0 }
    }

    fn peak(frames: &[(f32, f32)]) -> f32 {
        frames
            .iter()
            .fold(0.0, |peak, &(l, r)| peak.max(l.abs()).max(r.abs()))
    }

    fn energy(frames: &[(f32, f32)]) -> f32 {
        frames.iter().map(|&(l, r)| l * l + r * r).sum()
    }
}
