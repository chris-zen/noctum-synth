use crate::math::WideF32;

/// Runs a generic check with one, two and three registers, so that elements
/// cross register boundaries whatever the width of the build.
macro_rules! at_every_size {
    ($check:ident) => {
        $check::<1>();
        $check::<2>();
        $check::<3>();
    };
}

pub(crate) use at_every_size;

/// Samples per stream that [`assert_white_uniform_streams`] is meant for.
pub const STREAM_SAMPLES: usize = 50_000;

/// Checks random streams drawn uniformly from `[-1, 1]`: the range, the mean, the
/// variance (1/3), the autocorrelation up to eight samples and the correlation
/// with the next stream. The limits are about five standard deviations at
/// [`STREAM_SAMPLES`] samples, so a correct generator fails only by a
/// vanishing chance (the seeds are fixed, so never in practice).
pub fn assert_white_uniform_streams(label: &str, streams: &[&[f64]]) {
    const MAX_LAG: usize = 8;
    for (index, stream) in streams.iter().enumerate() {
        assert!(
            stream.iter().all(|value| (-1.0..=1.0).contains(value)),
            "{label} stream {index} leaves [-1, 1]"
        );
        let mean = stream.iter().sum::<f64>() / stream.len() as f64;
        assert!(mean.abs() < 0.015, "{label} stream {index} mean {mean}");
        let variance = correlation(stream, stream, 0);
        assert!(
            (variance - 1.0 / 3.0).abs() < 0.02,
            "{label} stream {index} variance {variance}"
        );
        for lag in 1..=MAX_LAG {
            let r = correlation(stream, stream, lag) / variance;
            assert!(r.abs() < 0.025, "{label} stream {index} lag {lag} r {r}");
        }
        if let Some(next) = streams.get(index + 1) {
            let r = correlation(stream, next, 0) / variance;
            assert!(r.abs() < 0.025, "{label} streams {index}/+1 r {r}");
        }
    }
}

/// Mean product of `a[t]` and `b[t + lag]`.
fn correlation(a: &[f64], b: &[f64], lag: usize) -> f64 {
    let count = a.len().min(b.len()) - lag;
    a.iter().zip(&b[lag..]).map(|(x, y)| x * y).sum::<f64>() / count as f64
}

#[inline]
pub fn splat(value: f32) -> WideF32 {
    WideF32::splat(value)
}

#[inline]
pub fn from_fn(f: impl FnMut(usize) -> f32) -> WideF32 {
    WideF32::new(core::array::from_fn(f))
}

#[inline]
pub fn lane0(values: WideF32) -> f32 {
    values.to_array()[0]
}

#[inline]
pub fn mask_lane(lane: usize) -> WideF32 {
    from_fn(|i| f32::from_bits(if i == lane { u32::MAX } else { 0 }))
}

#[inline]
pub fn mask_lane_active(mask: WideF32, lane: usize) -> bool {
    mask.to_array()[lane].to_bits() & 0x8000_0000 != 0
}
