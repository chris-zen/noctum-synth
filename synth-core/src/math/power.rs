//! Several powers of one number.

use super::F32;

/// A number above 0 that is raised to more than one power.
///
/// [`Self::powf`] is [`F32::powf`] to the last bit. Under `fast-math`, where that
/// goes through the logarithm, it is taken only once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerBase {
    #[cfg(feature = "fast-math")]
    ln: F32,
    #[cfg(not(feature = "fast-math"))]
    value: F32,
}

impl PowerBase {
    #[inline]
    pub fn new(value: f32) -> Self {
        Self {
            #[cfg(feature = "fast-math")]
            ln: F32(value).ln(),
            #[cfg(not(feature = "fast-math"))]
            value: F32(value),
        }
    }

    #[inline]
    pub fn powf(self, exponent: f32) -> f32 {
        #[cfg(feature = "fast-math")]
        {
            (F32(exponent) * self.ln).exp().as_f32()
        }
        #[cfg(not(feature = "fast-math"))]
        {
            self.value.powf(F32(exponent)).as_f32()
        }
    }
}

/// A base of 1.
impl Default for PowerBase {
    fn default() -> Self {
        Self::new(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_power_is_that_of_the_scalar_to_the_last_bit() {
        for base in [1e-3, 0.4, 1.0, 1.593, 2.0, 17.0, 723.6] {
            for exponent in [-3.0, -0.5, 0.0, 1e-4, 0.3, 1.0, 1.7, 4.0] {
                assert_eq!(
                    PowerBase::new(base).powf(exponent).to_bits(),
                    F32(base).powf(F32(exponent)).as_f32().to_bits(),
                    "{base} to the power of {exponent}"
                );
            }
        }
    }
}
