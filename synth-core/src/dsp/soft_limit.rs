//! A limiter without memory for signals that build up in a feedback loop.

const KNEE: f32 = 0.8;

/// The largest magnitude [`soft_limit`] returns.
pub const SOFT_LIMIT_CEILING: f32 = 2.0 * KNEE;

/// Leaves a sample up to 0.8 as it is and bends a larger one towards
/// [`SOFT_LIMIT_CEILING`], with a continuous slope.
#[inline]
pub fn soft_limit(sample: f32) -> f32 {
    let magnitude = sample.abs();
    if magnitude <= KNEE {
        return sample;
    }
    let over = (magnitude - KNEE) / KNEE;
    // Written so that an infinite sample gives the ceiling, not NaN.
    (SOFT_LIMIT_CEILING - KNEE / (1.0 + over)).copysign(sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_samples_pass_and_large_ones_stay_below_the_ceiling() {
        assert_eq!(soft_limit(-0.8), -0.8);
        assert!((soft_limit(0.801) - 0.801).abs() < 1e-5);
        assert!((soft_limit(1.6) - 1.2).abs() < 1e-6);
        assert!(soft_limit(-1e9) >= -SOFT_LIMIT_CEILING);
        assert_eq!(soft_limit(f32::INFINITY), SOFT_LIMIT_CEILING);
    }
}
