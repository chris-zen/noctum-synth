//! In-place radix-2 complex FFT over interleaved real and imaginary parts.

use crate::math::{F32, TAU};

/// Fills `twiddles` for transforms of `twiddles.len()` complex points: half as
/// many roots of unity as points, interleaved.
pub(super) fn fill_twiddles(twiddles: &mut [f32]) {
    let points = twiddles.len();
    for index in 0..points / 2 {
        let angle = -TAU * index as f32 / points as f32;
        // The error of each butterfly adds up over the stages, so the roots
        // have to be exact even under `fast-math`.
        let (sin, cos) = F32(angle).accurate_sin_cos();
        twiddles[2 * index] = cos.as_f32();
        twiddles[2 * index + 1] = sin.as_f32();
    }
}

/// Transforms `data`, a power-of-two count of complex points. The inverse is
/// not scaled: dividing by the point count is the caller's.
pub(super) fn transform(data: &mut [f32], twiddles: &[f32], inverse: bool) {
    let points = data.len() / 2;
    debug_assert!(points.is_power_of_two() && twiddles.len() == points);
    let shift = u32::BITS - points.trailing_zeros();
    for index in 0..points {
        let other = ((index as u32).reverse_bits() >> shift) as usize;
        if index < other {
            data.swap(2 * index, 2 * other);
            data.swap(2 * index + 1, 2 * other + 1);
        }
    }
    let direction = if inverse { -1.0 } else { 1.0 };
    let mut half = 1;
    while half < points {
        let stride = points / (2 * half);
        for group in (0..points).step_by(2 * half) {
            for offset in 0..half {
                let cosine = twiddles[2 * offset * stride];
                let sine = twiddles[2 * offset * stride + 1] * direction;
                let a = 2 * (group + offset);
                let b = a + 2 * half;
                let re = data[b] * cosine - data[b + 1] * sine;
                let im = data[b] * sine + data[b + 1] * cosine;
                data[b] = data[a] - re;
                data[b + 1] = data[a + 1] - im;
                data[a] += re;
                data[a + 1] += im;
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::{fill_twiddles, transform};

    use crate::math::{F32, TAU};

    #[test]
    fn matches_the_direct_transform_and_inverts() {
        let input: [f32; 32] = core::array::from_fn(|i| ((i * 37 % 19) as f32 - 9.0) / 9.0);
        let mut twiddles = [0.0; 16];
        fill_twiddles(&mut twiddles);
        let mut data = input;
        transform(&mut data, &twiddles, false);
        for bin in 0..16 {
            let (mut re, mut im) = (0.0, 0.0);
            for n in 0..16 {
                let angle = -TAU * (bin * n) as f32 / 16.0;
                let (cos, sin) = (F32(angle).cos().as_f32(), F32(angle).sin().as_f32());
                re += input[2 * n] * cos - input[2 * n + 1] * sin;
                im += input[2 * n] * sin + input[2 * n + 1] * cos;
            }
            assert!((data[2 * bin] - re).abs() < 0.01, "bin {bin}");
            assert!((data[2 * bin + 1] - im).abs() < 0.01, "bin {bin}");
        }
        transform(&mut data, &twiddles, true);
        for (restored, original) in data.into_iter().zip(input) {
            assert!((restored / 16.0 - original).abs() < 0.01);
        }
    }
}
