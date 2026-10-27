use crate::{
    dsp::rng::voice_noise_words,
    math::{WideF32, WideI32, vector::Vectorised},
};

/// Scales a signed 32-bit lane to the bipolar `[-1, 1)` range.
const NOISE_SCALE: f32 = 2.0 / 0xffff_ffffu32 as f32;

/// White-noise generator with one stream per element of a vector of `N`
/// registers.
///
/// Each element runs an independent copy of the fast xorshift generator from
/// Will Pirkle's SynthLab `NoiseGenerator::doWhiteNoise`. Its seed comes from the
/// element's global voice index alone, so a voice produces the same noise
/// whichever block, register or lane it sits in.
pub struct WhiteNoise<const N: usize> {
    x1: [WideI32; N],
    x2: [WideI32; N],
}

impl<const N: usize> Default for WhiteNoise<N> {
    fn default() -> Self {
        Self::new_seeded(0, 0)
    }
}

impl<const N: usize> WhiteNoise<N> {
    /// Seeds element `i` for voice `first_voice + i`; `role` tells the voice's
    /// random streams apart.
    pub(crate) fn new_seeded(first_voice: usize, role: usize) -> Self {
        let words = |register: usize, word: fn((i32, i32)) -> i32| {
            WideI32::new(core::array::from_fn(|lane| {
                let voice = first_voice + register * WideF32::LANES + lane;
                word(voice_noise_words(voice, role))
            }))
        };
        Self {
            x1: core::array::from_fn(|register| words(register, |pair| pair.0)),
            x2: core::array::from_fn(|register| words(register, |pair| pair.1)),
        }
    }

    /// Advances every element and returns uniform white noise in `[-1, 1)`.
    pub fn render_audio(&mut self) -> Vectorised<WideF32, N> {
        Vectorised::from_registers(core::array::from_fn(|register| {
            white_noise(&mut self.x1[register], &mut self.x2[register])
        }))
    }
}

/// Advances the per-lane xorshift state and returns the next bipolar white
/// sample for each lane.
///
/// Integer XOR/add wrap on overflow, as the generator requires.
fn white_noise(x1: &mut WideI32, x2: &mut WideI32) -> WideF32 {
    *x1 = *x1 ^ *x2;
    let output = x2.round_float() * WideF32::splat(NOISE_SCALE);
    *x2 = *x2 + *x1;
    output
}

/// Filters white noise into pink noise per lane using Paul Kellet's 3-pole
/// approximation, scaled to keep the output within `[-1, 1]`.
///
/// `bn` holds the three per-lane filter poles and persists across calls.
#[expect(dead_code)]
fn pink_filter(bn: &mut [WideF32; 3], white: WideF32) -> WideF32 {
    bn[0] = WideF32::splat(0.99765) * bn[0] + white * WideF32::splat(0.0990460);
    bn[1] = WideF32::splat(0.96300) * bn[1] + white * WideF32::splat(0.2965164);
    bn[2] = WideF32::splat(0.57000) * bn[2] + white * WideF32::splat(1.0526913);
    (bn[0] + bn[1] + bn[2] + white * WideF32::splat(0.1848)) * WideF32::splat(0.25)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::testing::at_every_size;

    extern crate std;
    use std::vec::Vec;

    const SAMPLES: usize = 50_000;
    const MAX_LAG: usize = 8;

    #[test]
    fn default_is_the_first_voice_with_role_zero() {
        let mut default = WhiteNoise::<1>::default();
        let mut explicit = WhiteNoise::<1>::new_seeded(0, 0);
        assert_eq!(bits(default.render_audio()), bits(explicit.render_audio()));
    }

    #[test]
    fn roles_and_voices_give_different_streams() {
        let mut first = WhiteNoise::<1>::new_seeded(0, 0);
        let mut other_role = WhiteNoise::<1>::new_seeded(0, 1);
        let mut other_voice = WhiteNoise::<1>::new_seeded(1, 0);
        let reference = bits(first.render_audio());
        assert_ne!(reference, bits(other_role.render_audio()));
        assert_ne!(reference, bits(other_voice.render_audio()));
    }

    #[test]
    fn a_voice_sounds_the_same_whatever_its_grouping() {
        at_every_size!(check_grouping_independence);
    }

    #[test]
    fn every_stream_is_white_uniform_and_decorrelated() {
        at_every_size!(check_statistics);
    }

    fn check_grouping_independence<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let first_voice = 5;
        let mut together = WhiteNoise::<N>::new_seeded(first_voice, 2);
        let mut alone: Vec<WhiteNoise<1>> = (0..len)
            .map(|element| WhiteNoise::new_seeded(first_voice + element, 2))
            .collect();

        for step in 0..1_000 {
            let output = together.render_audio();
            for (element, noise) in alone.iter_mut().enumerate() {
                assert_eq!(
                    output.lane(element).to_bits(),
                    noise.render_audio().lane(0).to_bits(),
                    "N={N} element {element} step {step}"
                );
            }
        }
    }

    /// Mean, variance, range, autocorrelation up to `MAX_LAG` samples and
    /// correlation with the next element, for every element.
    fn check_statistics<const N: usize>() {
        let len = Vectorised::<WideF32, N>::LEN;
        let mut noise = WhiteNoise::<N>::new_seeded(3, 2);
        let mut streams: Vec<Vec<f64>> = (0..len).map(|_| Vec::with_capacity(SAMPLES)).collect();
        for _ in 0..SAMPLES {
            let output = noise.render_audio();
            for (element, stream) in streams.iter_mut().enumerate() {
                let value = output.lane(element);
                assert!((-1.0..=1.0).contains(&value), "N={N} value {value}");
                stream.push(f64::from(value));
            }
        }

        for (element, stream) in streams.iter().enumerate() {
            let mean = mean(stream);
            assert!(mean.abs() < 0.015, "N={N} element {element} mean {mean}");
            let variance = correlation(stream, stream, 0);
            assert!(
                (variance - 1.0 / 3.0).abs() < 0.02,
                "N={N} element {element} variance {variance}"
            );
            for lag in 1..=MAX_LAG {
                let r = correlation(stream, stream, lag) / variance;
                assert!(r.abs() < 0.025, "N={N} element {element} lag {lag} r {r}");
            }
            if let Some(next) = streams.get(element + 1) {
                let r = correlation(stream, next, 0) / variance;
                assert!(r.abs() < 0.025, "N={N} elements {element}/+1 r {r}");
            }
        }
    }

    fn bits(values: Vectorised<WideF32, 1>) -> [u32; WideF32::LANES] {
        values.into_array::<{ WideF32::LANES }>().map(f32::to_bits)
    }

    fn mean(values: &[f64]) -> f64 {
        values.iter().sum::<f64>() / values.len() as f64
    }

    /// Mean product of `a[t]` and `b[t + lag]`.
    fn correlation(a: &[f64], b: &[f64], lag: usize) -> f64 {
        let count = a.len() - lag;
        a.iter().zip(&b[lag..]).map(|(x, y)| x * y).sum::<f64>() / count as f64
    }
}
