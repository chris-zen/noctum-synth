use core::{
    fmt::Debug,
    ops::{Add, Div, Mul, Neg, Sub},
};

/// One SIMD register: a fixed number of scalar lanes processed together.
///
/// Implemented by the register types that the target selects (for example
/// `WideF32`) and by [`ArrayReg`](crate::math::vector::ArrayReg), the portable
/// reference register. [`Vectorised`](crate::math::vector::Vectorised) builds a
/// logical vector of any whole number of registers on top of this trait.
///
/// Operators (`+ - *`) are lane-wise. `i16` registers wrap on overflow; use
/// [`IntRegister`] for saturating arithmetic.
pub trait Register:
    Copy + Debug + PartialEq + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self>
{
    /// Element type of one lane.
    type Scalar: Copy;
    /// Lane values as a plain array of `LANES` scalars.
    type Array: Copy + AsRef<[Self::Scalar]> + AsMut<[Self::Scalar]>;
    /// Result of lane-wise comparisons, consumed by [`Register::select`].
    type Mask: Copy;

    /// Number of scalar lanes in one register.
    const LANES: usize;
    /// Register with every lane zero.
    const ZERO: Self;

    fn splat(value: Self::Scalar) -> Self;
    fn from_fn(f: impl FnMut(usize) -> Self::Scalar) -> Self;
    fn into_array(self) -> Self::Array;
    fn min(self, other: Self) -> Self;
    fn max(self, other: Self) -> Self;
    fn abs(self) -> Self;
    fn lt(self, other: Self) -> Self::Mask;
    fn gt(self, other: Self) -> Self::Mask;
    fn ge(self, other: Self) -> Self::Mask;
    /// Per lane: `if_true` where `mask` is set, otherwise `if_false`.
    fn select(mask: Self::Mask, if_true: Self, if_false: Self) -> Self;
    /// Per lane: set where both masks are set.
    fn mask_and(a: Self::Mask, b: Self::Mask) -> Self::Mask;
    /// Whether any lane of the mask is set.
    fn mask_any(mask: Self::Mask) -> bool;
    /// Whether every lane of the mask is set.
    fn mask_all(mask: Self::Mask) -> bool;
    /// Sum of all lanes (wrapping for integers).
    fn reduce_add(self) -> Self::Scalar;
}

/// Floating-point-only register operations.
pub trait FloatRegister: Register<Scalar = f32> + Div<Output = Self> + Neg<Output = Self> {
    fn floor(self) -> Self;
    /// Lanes that are neither infinite nor NaN.
    fn is_finite(self) -> Self::Mask;
    fn exp2(self) -> Self;
    fn sin_cos(self) -> (Self, Self);
    fn tan(self) -> Self;
    fn tanh(self) -> Self;
}

/// `i16` register operations without a floating-point counterpart.
pub trait IntRegister: Register<Scalar = i16> {
    fn saturating_add(self, other: Self) -> Self;
    fn saturating_sub(self, other: Self) -> Self;
    /// Q15 fixed-point product, `(a * b) / 2^15` rounded to nearest with halves
    /// rounding up (towards positive infinity). Only `i16::MIN * i16::MIN`
    /// leaves the range, and saturates to `i16::MAX`.
    fn mul_q15(self, other: Self) -> Self;
}
