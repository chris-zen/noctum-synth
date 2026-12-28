//! Resonance-control shaping selected at the filter subsystem boundary.

/// Exponent applied to the public resonance control before model calibration.
#[cfg(any(not(target_arch = "arm"), test))]
const RESONANCE_CONTROL_EXPONENT: f32 = 1.75;

#[inline(always)]
pub(super) fn shape(value: f32) -> f32 {
    backend::shape(value)
}

#[cfg(target_arch = "arm")]
mod backend {
    use crate::math::F32;

    /// `x^1.75 == x * sqrt(x) * sqrt(sqrt(x))` on `[0, 1]`.
    ///
    /// Two `VSQRT.F32` instructions replace a general logarithm/exponential
    /// power function.
    #[inline(always)]
    pub(super) fn shape(value: f32) -> f32 {
        let square_root = F32(value).sqrt();
        value * square_root.as_f32() * square_root.sqrt().as_f32()
    }
}

#[cfg(not(target_arch = "arm"))]
mod backend {
    use super::RESONANCE_CONTROL_EXPONENT;
    use crate::math::F32;

    #[inline(always)]
    pub(super) fn shape(value: f32) -> f32 {
        F32(value).powf(F32(RESONANCE_CONTROL_EXPONENT)).as_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::RESONANCE_CONTROL_EXPONENT;

    #[test]
    fn hardware_sqrt_form_tracks_reference_power() {
        let mut maximum_error = 0.0_f32;
        for index in 0..=65_536 {
            let value = index as f32 / 65_536.0;
            let square_root = value.sqrt();
            let actual = value * square_root * square_root.sqrt();
            let expected = libm::powf(value, RESONANCE_CONTROL_EXPONENT);
            maximum_error = maximum_error.max((actual - expected).abs());
        }
        assert!(maximum_error <= 2.0e-7, "maximum error={maximum_error}");
    }
}
