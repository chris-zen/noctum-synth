//! The little trigonometry the widgets need, without linking `libm`: the
//! firmware's release check forbids it.

const DEGREES_PER_RADIAN: f32 = 180.0 / core::f32::consts::PI;

/// The nearest whole pixel, halves rounding up.
pub(crate) fn round(x: f32) -> i32 {
    let shifted = x + 0.5;
    let truncated = shifted as i32;
    if shifted < truncated as f32 {
        truncated - 1
    } else {
        truncated
    }
}

/// The sine and cosine of an angle of -360 to 720 degrees.
pub(crate) fn sin_cos(degrees: f32) -> (f32, f32) {
    (sin(degrees), sin(degrees + 90.0))
}

/// The direction of (`x`, `y`) in degrees from 0 to 360, clockwise on screen
/// from 3 o'clock. Within 0.001 degrees.
pub(crate) fn angle(y: i32, x: i32) -> f32 {
    let (ax, ay) = (x.unsigned_abs() as f32, y.unsigned_abs() as f32);
    if ax == 0.0 && ay == 0.0 {
        return 0.0;
    }
    let z = ax.min(ay) / ax.max(ay);
    let z2 = z * z;
    let octant = DEGREES_PER_RADIAN
        * z
        * (0.999_866 - z2 * (0.330_299_5 - z2 * (0.180_141 - z2 * (0.085_133 - z2 * 0.020_835_1))));
    let quadrant = if ay > ax { 90.0 - octant } else { octant };
    match (x < 0, y < 0) {
        (false, false) => quadrant,
        (true, false) => 180.0 - quadrant,
        (true, true) => 180.0 + quadrant,
        (false, true) => 360.0 - quadrant,
    }
}

/// `e` to the minus `x`, for `x` of 0 or more. Close enough for a graph.
pub(crate) fn exp_neg(x: f32) -> f32 {
    const SQUARINGS: u32 = 10;
    if x > 12.0 {
        return 0.0;
    }
    let mut y = 1.0 - x / (1u32 << SQUARINGS) as f32;
    for _ in 0..SQUARINGS {
        y *= y;
    }
    y
}

fn sin(degrees: f32) -> f32 {
    let mut d = degrees;
    while d > 180.0 {
        d -= 360.0;
    }
    while d < -180.0 {
        d += 360.0;
    }
    if d > 90.0 {
        d = 180.0 - d;
    } else if d < -90.0 {
        d = -180.0 - d;
    }
    let r = d / DEGREES_PER_RADIAN;
    let r2 = r * r;
    r * (1.0 - r2 / 6.0 * (1.0 - r2 / 20.0 * (1.0 - r2 / 42.0 * (1.0 - r2 / 72.0))))
}

#[cfg(test)]
mod tests {
    use crate::ui::draw::math::{angle, exp_neg, round, sin_cos};

    #[test]
    fn angles_match_the_standard_library() {
        for y in -27i32..=27 {
            for x in -27i32..=27 {
                if (x, y) == (0, 0) {
                    continue;
                }
                let expected = f64::from(y)
                    .atan2(f64::from(x))
                    .to_degrees()
                    .rem_euclid(360.0);
                assert!(
                    (f64::from(angle(y, x)) - expected).abs() < 1e-3,
                    "{x},{y}: {}",
                    angle(y, x)
                );
            }
        }
    }

    #[test]
    fn sine_and_cosine_match_the_standard_library() {
        for degrees in -360..=720 {
            let (sin, cos) = sin_cos(degrees as f32);
            let radians = f64::from(degrees).to_radians();
            assert!((f64::from(sin) - radians.sin()).abs() < 1e-4, "{degrees}");
            assert!((f64::from(cos) - radians.cos()).abs() < 1e-4, "{degrees}");
        }
    }

    #[test]
    fn halves_round_up() {
        assert_eq!([round(1.5), round(-1.5), round(2.4)], [2, -1, 2]);
    }

    #[test]
    fn the_exponential_is_close() {
        for tenths in 0..100 {
            let x = tenths as f32 / 10.0;
            assert!((exp_neg(x) - (-f64::from(x)).exp() as f32).abs() < 1e-2);
        }
    }
}
