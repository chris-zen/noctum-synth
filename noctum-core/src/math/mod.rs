mod power;
mod scalar;

#[cfg(feature = "fast-math")]
mod micro;
#[cfg(not(feature = "fast-math"))]
mod simd;

pub use power::PowerBase;
pub use scalar::F32;

pub mod vector;

#[cfg(feature = "fast-math")]
pub use micro::WideF32;
#[cfg(not(feature = "fast-math"))]
pub use simd::WideF32;

#[cfg(test)]
pub(crate) mod testing;

#[cfg(feature = "fast-math")]
#[allow(unused_imports)]
pub(crate) use micro::WideI32;
#[cfg(not(feature = "fast-math"))]
#[allow(unused_imports)]
pub(crate) use simd::WideI32;

#[inline(always)]
pub fn uniform_lane_value(value: WideF32) -> Option<f32> {
    let lanes = value.to_array();
    lanes[1..]
        .iter()
        .all(|lane| lane.to_bits() == lanes[0].to_bits())
        .then_some(lanes[0])
}

/// Circle constant π.
pub const PI: f32 = core::f32::consts::PI;
/// Full circle in radians (2π).
pub const TAU: f32 = 2.0 * PI;
