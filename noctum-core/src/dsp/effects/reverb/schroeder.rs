//! Stereo Schroeder-Moorer reverb: parallel damped combs into serial all-passes.

use core::marker::PhantomData;
use noctum_placement::audio_rate;

use crate::{
    dsp::effects::{
        CachedOnePole, DelayLineState, MIN_BUFFER_SAMPLES, MIN_DELAY_SAMPLES,
        delay_line::clamp_stored_sample,
    },
    math::F32,
    profiling::{RenderContext, RenderStage},
};

const REVERB_SEGMENTS: usize = 14;
const REVERB_COMB_LEFT_SECONDS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
const REVERB_COMB_RIGHT_SECONDS: [f32; 4] = [0.0309, 0.0389, 0.0427, 0.0451];
const REVERB_ALLPASS_LEFT_SECONDS: [f32; 3] = [0.0050, 0.0017, 0.0063];
const REVERB_ALLPASS_RIGHT_SECONDS: [f32; 3] = [0.0054, 0.0021, 0.0069];

#[cfg(target_arch = "arm")]
type EngineKernel = PreparedReverbKernel;
#[cfg(not(target_arch = "arm"))]
type EngineKernel = ExactReverbKernel;

/// Stereo reverb: four parallel damped combs into three all-passes per
/// channel, fed with the mean of left and right. The left and right delay
/// tunings differ to produce a diffuse stereo tail.
///
/// The memory is split into fourteen equal segments, one per delay line; a
/// delay longer than its segment is shortened to fit. On ARM the taps use
/// interpolation weights prepared once per layout, which stay within 2e-6 of
/// the exact interpolation used elsewhere.
#[derive(Default)]
pub struct SchroederReverb {
    inner: ReverbWithKernel<EngineKernel>,
}

impl SchroederReverb {
    /// Processes one frame. Returns `None`, so the caller bypasses the
    /// effect, when `buffer` is too short for fourteen delay lines.
    #[inline]
    #[audio_rate]
    pub fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: SchroederSettings,
        sample_rate: f32,
        ctx: &mut RenderContext<'_>,
    ) -> Option<(f32, f32)> {
        self.inner
            .next(left, right, buffer, settings, sample_rate, ctx)
    }

    /// Forgets every line's history and the damping state.
    pub fn clear(&mut self) {
        self.inner.clear();
    }
}

/// Settings of a [`SchroederReverb`] for one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct SchroederSettings {
    /// Gain of each comb's feedback; sets the decay time.
    pub feedback: f32,
    /// Corner of the one-pole low-pass inside each comb loop, in hertz; lower
    /// values darken the tail faster.
    pub damping_hz: f32,
}

/// Feedback and feedforward gain of the series all-pass stages.
const REVERB_ALLPASS_GAIN: f32 = 0.5;
/// Gain after the all-pass stages. The stages were once Freeverb's
/// `delayed - input`, which is not all-pass: on noise each added 7/3 in
/// power. The true all-passes add none, so this is the old 0.7 times
/// (7/3)^1.5, keeping the reverb's level.
const REVERB_OUTPUT_GAIN: f32 = 2.5;

#[derive(Clone, Copy, Default)]
struct PreparedDelay {
    /// Age of the older interpolation sample relative to the write cursor.
    older_age: usize,
    /// Clamped delay retained so the reference interpolation fraction can be
    /// reconstructed from the live cursor without floor or modulo.
    #[cfg(any(test, not(target_arch = "arm")))]
    delay_samples: f32,
    /// Fast embedded interpolation weight. Desktop reconstructs the reference
    /// weight from the live cursor instead.
    #[cfg(any(test, target_arch = "arm"))]
    newer_weight: f32,
}

impl PreparedDelay {
    fn new(delay_samples: f32, maximum_delay: f32) -> Self {
        let delay = delay_samples.clamp(MIN_DELAY_SAMPLES, maximum_delay);
        // Derive the interpolation fraction in the same subtraction order as
        // `DelayLine::read`. Rewriting it as `ceil(delay) - delay` changes a
        // few low bits and can exceed the reverb's transparent-error gate.
        let length = maximum_delay as usize + 2;
        let read_position = length as f32 - delay;
        let read_floor = F32(read_position).floor().as_f32();
        let older_age = length - read_floor as usize;
        Self {
            older_age,
            #[cfg(any(test, not(target_arch = "arm")))]
            delay_samples: delay,
            #[cfg(any(test, target_arch = "arm"))]
            newer_weight: read_position - read_floor,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ReverbLayout {
    buffer_len: usize,
    sample_rate_bits: u32,
    segment_len: usize,
    segment_offsets: [usize; REVERB_SEGMENTS],
    comb_left: [PreparedDelay; 4],
    comb_right: [PreparedDelay; 4],
    allpass_left: [PreparedDelay; 3],
    allpass_right: [PreparedDelay; 3],
}

impl ReverbLayout {
    fn prepare(buffer_len: usize, sample_rate: f32) -> Option<Self> {
        let segment_len = buffer_len / REVERB_SEGMENTS;
        if segment_len < MIN_BUFFER_SAMPLES {
            return None;
        }
        let maximum_delay = (segment_len - 2) as f32;
        Some(Self {
            buffer_len,
            sample_rate_bits: sample_rate.to_bits(),
            segment_len,
            segment_offsets: core::array::from_fn(|index| index * segment_len),
            comb_left: REVERB_COMB_LEFT_SECONDS
                .map(|seconds| PreparedDelay::new(seconds * sample_rate, maximum_delay)),
            comb_right: REVERB_COMB_RIGHT_SECONDS
                .map(|seconds| PreparedDelay::new(seconds * sample_rate, maximum_delay)),
            allpass_left: REVERB_ALLPASS_LEFT_SECONDS
                .map(|seconds| PreparedDelay::new(seconds * sample_rate, maximum_delay)),
            allpass_right: REVERB_ALLPASS_RIGHT_SECONDS
                .map(|seconds| PreparedDelay::new(seconds * sample_rate, maximum_delay)),
        })
    }

    fn matches(self, buffer_len: usize, sample_rate: f32) -> bool {
        self.buffer_len == buffer_len && self.sample_rate_bits == sample_rate.to_bits()
    }
}

/// How a reverb tap reads its interpolated sample.
trait ReverbKernel {
    fn read(samples: &[f32], state: &DelayLineState, delay: PreparedDelay) -> f32;
}

#[cfg(any(test, not(target_arch = "arm")))]
/// Rebuilds the interpolation weight from the live cursor, bit-exact with
/// `DelayLine::read`.
struct ExactReverbKernel;

#[cfg(any(test, not(target_arch = "arm")))]
impl ReverbKernel for ExactReverbKernel {
    #[inline(always)]
    fn read(samples: &[f32], state: &DelayLineState, delay: PreparedDelay) -> f32 {
        reverb_read_exact(samples, state, delay)
    }
}

#[cfg(any(test, target_arch = "arm"))]
/// Uses the interpolation weight prepared once per layout: cheaper on ARM.
struct PreparedReverbKernel;

#[cfg(any(test, target_arch = "arm"))]
impl ReverbKernel for PreparedReverbKernel {
    #[inline(always)]
    fn read(samples: &[f32], state: &DelayLineState, delay: PreparedDelay) -> f32 {
        reverb_read_fast(samples, state, delay)
    }
}

struct ReverbWithKernel<K: ReverbKernel> {
    layout: ReverbLayout,
    /// One write cursor for all fourteen lines: they have the same length,
    /// are cleared together and are each written once per frame, so their
    /// cursors and histories always agree.
    lines: DelayLineState,
    tone_left: [f32; 4],
    tone_right: [f32; 4],
    damping: CachedOnePole,
    kernel: PhantomData<K>,
}

impl<K: ReverbKernel> Default for ReverbWithKernel<K> {
    fn default() -> Self {
        Self {
            layout: ReverbLayout::default(),
            lines: DelayLineState::default(),
            tone_left: [0.0; 4],
            tone_right: [0.0; 4],
            damping: CachedOnePole::default(),
            kernel: PhantomData,
        }
    }
}

impl<K: ReverbKernel> ReverbWithKernel<K> {
    #[audio_rate]
    fn next(
        &mut self,
        left: f32,
        right: f32,
        buffer: &mut [f32],
        settings: SchroederSettings,
        sample_rate: f32,
        ctx: &mut RenderContext<'_>,
    ) -> Option<(f32, f32)> {
        if !self.layout.matches(buffer.len(), sample_rate) {
            self.layout = ReverbLayout::prepare(buffer.len(), sample_rate)?;
            // A cursor from another layout may lie past the new segments.
            if self.lines.index >= self.layout.segment_len {
                self.lines.clear();
            }
        }
        let layout = self.layout;
        let lines = self.lines;
        let segment_len = layout.segment_len;
        let input = (left + right) * 0.5;
        let feedback = settings.feedback;
        let tone = self.damping.coefficient(settings.damping_hz, sample_rate);
        let mut sum_left = 0.0;
        let mut sum_right = 0.0;
        crate::profiler_begin!(ctx, RenderStage::ReverbCombs);
        for index in 0..4 {
            let offset = layout.segment_offsets[index];
            let segment = &mut buffer[offset..offset + segment_len];
            sum_left += reverb_comb::<K>(
                segment,
                &lines,
                &mut self.tone_left[index],
                input,
                layout.comb_left[index],
                feedback,
                tone,
            );
        }
        for index in 0..4 {
            let segment_index = 4 + index;
            let offset = layout.segment_offsets[segment_index];
            let segment = &mut buffer[offset..offset + segment_len];
            sum_right += reverb_comb::<K>(
                segment,
                &lines,
                &mut self.tone_right[index],
                input,
                layout.comb_right[index],
                feedback,
                tone,
            );
        }
        crate::profiler_end!(ctx, RenderStage::ReverbCombs);
        let mut wet_left = sum_left * 0.18;
        let mut wet_right = sum_right * 0.18;
        crate::profiler_begin!(ctx, RenderStage::ReverbAllpasses);
        for index in 0..3 {
            let segment_index = 8 + index;
            let offset = layout.segment_offsets[segment_index];
            let segment = &mut buffer[offset..offset + segment_len];
            wet_left = reverb_allpass::<K>(segment, &lines, wet_left, layout.allpass_left[index]);
        }
        for index in 0..3 {
            let segment_index = 11 + index;
            let offset = layout.segment_offsets[segment_index];
            let segment = &mut buffer[offset..offset + segment_len];
            wet_right =
                reverb_allpass::<K>(segment, &lines, wet_right, layout.allpass_right[index]);
        }
        crate::profiler_end!(ctx, RenderStage::ReverbAllpasses);
        self.lines.index = if lines.index + 1 == segment_len {
            0
        } else {
            lines.index + 1
        };
        if lines.written < segment_len {
            self.lines.written = lines.written + 1;
        }
        Some((
            wet_left * REVERB_OUTPUT_GAIN,
            wet_right * REVERB_OUTPUT_GAIN,
        ))
    }

    fn clear(&mut self) {
        self.lines.clear();
        self.tone_left = [0.0; 4];
        self.tone_right = [0.0; 4];
    }
}

#[inline(always)]
fn reverb_comb<K: ReverbKernel>(
    buffer: &mut [f32],
    state: &DelayLineState,
    tone_state: &mut f32,
    input: f32,
    tap: PreparedDelay,
    feedback: f32,
    tone: f32,
) -> f32 {
    let delayed = K::read(buffer, state, tap);
    *tone_state += (delayed - *tone_state) * tone;
    reverb_write(buffer, state, input * 0.55 + *tone_state * feedback);
    *tone_state
}

#[inline(always)]
fn reverb_allpass<K: ReverbKernel>(
    buffer: &mut [f32],
    state: &DelayLineState,
    input: f32,
    tap: PreparedDelay,
) -> f32 {
    let delayed = K::read(buffer, state, tap);
    let stored = input + delayed * REVERB_ALLPASS_GAIN;
    reverb_write(buffer, state, stored);
    delayed - stored * REVERB_ALLPASS_GAIN
}

#[inline(always)]
#[cfg(any(test, not(target_arch = "arm")))]
fn reverb_read_exact(samples: &[f32], state: &DelayLineState, delay: PreparedDelay) -> f32 {
    let length = samples.len();
    let read_position = state.index as f32 + length as f32 - delay.delay_samples;
    let base_position = state.index + length - delay.older_age;
    let newer_weight = read_position - base_position as f32;
    let older_index = if state.index >= delay.older_age {
        state.index - delay.older_age
    } else {
        length - (delay.older_age - state.index)
    };
    let newer_index = if older_index + 1 == length {
        0
    } else {
        older_index + 1
    };
    let (older, newer) = if state.written == length {
        (samples[older_index], samples[newer_index])
    } else {
        (
            if delay.older_age <= state.written {
                samples[older_index]
            } else {
                0.0
            },
            if delay.older_age > 1 && delay.older_age - 1 <= state.written {
                samples[newer_index]
            } else {
                0.0
            },
        )
    };
    older * (1.0 - newer_weight) + newer * newer_weight
}

#[inline(always)]
#[cfg(any(test, target_arch = "arm"))]
fn reverb_read_fast(samples: &[f32], state: &DelayLineState, delay: PreparedDelay) -> f32 {
    let length = samples.len();
    let older_index = if state.index >= delay.older_age {
        state.index - delay.older_age
    } else {
        length - (delay.older_age - state.index)
    };
    let newer_index = if older_index + 1 == length {
        0
    } else {
        older_index + 1
    };
    let (older, newer) = if state.written == length {
        (samples[older_index], samples[newer_index])
    } else {
        (
            if delay.older_age <= state.written {
                samples[older_index]
            } else {
                0.0
            },
            if delay.older_age > 1 && delay.older_age - 1 <= state.written {
                samples[newer_index]
            } else {
                0.0
            },
        )
    };
    older * (1.0 - delay.newer_weight) + newer * delay.newer_weight
}

/// Stores a line's input at the shared cursor; `next` advances the cursor
/// once all lines are written.
#[inline(always)]
fn reverb_write(samples: &mut [f32], state: &DelayLineState, sample: f32) {
    samples[state.index] = clamp_stored_sample(sample);
}

#[cfg(test)]
mod tests {
    use crate::dsp::effects::{DelayLine, DelayLineState, SchroederSettings};

    use super::{
        ExactReverbKernel, PreparedDelay, PreparedReverbKernel, REVERB_ALLPASS_LEFT_SECONDS,
        REVERB_ALLPASS_RIGHT_SECONDS, REVERB_COMB_LEFT_SECONDS, REVERB_COMB_RIGHT_SECONDS,
        REVERB_SEGMENTS, ReverbWithKernel, reverb_allpass, reverb_read_exact,
    };

    extern crate std;

    #[test]
    fn allpass_stage_passes_all_energy_of_an_impulse() {
        let mut samples = [0.0; 1_000];
        let mut state = DelayLineState::default();
        let tap = PreparedDelay::new(100.0, 998.0);
        let mut energy = 0.0f64;
        for n in 0..20_000 {
            let input = if n == 0 { 1.0 } else { 0.0 };
            let output = reverb_allpass::<ExactReverbKernel>(&mut samples, &state, input, tap);
            energy += f64::from(output * output);
            state.index = (state.index + 1) % samples.len();
            state.written = (state.written + 1).min(samples.len());
        }
        assert!((energy - 1.0).abs() < 1.0e-6, "impulse energy {energy}");
    }

    #[test]
    fn prepared_reverb_taps_match_dynamic_interpolation() {
        let sample_rate = 48_000.0;
        let mut samples = [0.0; 48_000 / REVERB_SEGMENTS];
        for (index, sample) in samples.iter_mut().enumerate() {
            *sample = ((index * 37 % 101) as f32 - 50.0) / 50.0;
        }
        let maximum_delay = (samples.len() - 2) as f32;
        let delays = REVERB_COMB_LEFT_SECONDS
            .into_iter()
            .chain(REVERB_COMB_RIGHT_SECONDS)
            .chain(REVERB_ALLPASS_LEFT_SECONDS)
            .chain(REVERB_ALLPASS_RIGHT_SECONDS);

        for delay_samples in delays.map(|seconds| seconds * sample_rate) {
            let prepared = PreparedDelay::new(delay_samples, maximum_delay);
            for index in 0..samples.len() {
                let mut state = DelayLineState {
                    index,
                    written: samples.len(),
                };
                let expected = {
                    let delay = DelayLine::new(&mut samples, &mut state).unwrap();
                    delay.read(delay_samples)
                };
                let actual = reverb_read_exact(&samples, &state, prepared);
                assert_eq!(
                    actual.to_bits(),
                    expected.to_bits(),
                    "tap differed at delay {delay_samples} and index {index}: {actual} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn prepared_reverb_kernel_stays_close_to_exact_output() {
        let mut exact = ReverbWithKernel::<ExactReverbKernel>::default();
        let mut prepared = ReverbWithKernel::<PreparedReverbKernel>::default();
        let mut exact_buffer = std::vec![0.0; 48_000];
        let mut prepared_buffer = std::vec![0.0; 48_000];
        let settings = SchroederSettings {
            feedback: 0.70 + 0.55 * 0.24,
            damping_hz: 2_500.0,
        };
        let mut maximum_error = 0.0f32;

        for index in 0..32_768 {
            let left = if index == 0 {
                0.8
            } else {
                ((index * 37 % 101) as f32 - 50.0) * 0.0002
            };
            let right = if index == 0 { -0.4 } else { left * -0.37 };
            let mut ctx = crate::create_render_context!();
            let expected = exact
                .next(left, right, &mut exact_buffer, settings, 48_000.0, &mut ctx)
                .unwrap();
            let actual = prepared
                .next(
                    left,
                    right,
                    &mut prepared_buffer,
                    settings,
                    48_000.0,
                    &mut ctx,
                )
                .unwrap();
            maximum_error = maximum_error
                .max((actual.0 - expected.0).abs())
                .max((actual.1 - expected.1).abs());
        }

        assert!(maximum_error <= 2e-6, "maximum error was {maximum_error}");
    }
}
