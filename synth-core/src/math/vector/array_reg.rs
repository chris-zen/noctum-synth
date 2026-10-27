use core::ops::{Add, Div, Mul, Neg, Sub};

use crate::math::{
    F32,
    vector::register::{FloatRegister, IntRegister, Register},
};

/// Portable reference register: `W` scalar lanes held in a plain array.
///
/// It has no SIMD backing and relies on the compiler to vectorise, so it is the
/// fallback for scalar types a target has no hardware path for (currently `i16`)
/// and the register used to test width-independent code at every width,
/// whatever `wide-*` feature is compiled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrayReg<T, const W: usize>([T; W]);

macro_rules! impl_array_reg_binop {
    ($scalar:ty, $trait:ident, $method:ident, $op:expr) => {
        impl<const W: usize> $trait for ArrayReg<$scalar, W> {
            type Output = Self;

            #[inline]
            fn $method(self, rhs: Self) -> Self {
                Self(core::array::from_fn(|i| $op(self.0[i], rhs.0[i])))
            }
        }
    };
}

impl_array_reg_binop!(f32, Add, add, |a: f32, b: f32| a + b);
impl_array_reg_binop!(f32, Sub, sub, |a: f32, b: f32| a - b);
impl_array_reg_binop!(f32, Mul, mul, |a: f32, b: f32| a * b);
impl_array_reg_binop!(f32, Div, div, |a: f32, b: f32| a / b);
impl_array_reg_binop!(i16, Add, add, i16::wrapping_add);
impl_array_reg_binop!(i16, Sub, sub, i16::wrapping_sub);
impl_array_reg_binop!(i16, Mul, mul, i16::wrapping_mul);

impl<const W: usize> Neg for ArrayReg<f32, W> {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        Self(self.0.map(|v| -v))
    }
}

impl<const W: usize> Register for ArrayReg<f32, W> {
    type Scalar = f32;
    type Array = [f32; W];
    type Mask = [bool; W];

    const LANES: usize = W;
    const ZERO: Self = Self([0.0; W]);

    #[inline]
    fn splat(value: f32) -> Self {
        Self([value; W])
    }

    #[inline]
    fn from_fn(f: impl FnMut(usize) -> f32) -> Self {
        Self(core::array::from_fn(f))
    }

    #[inline]
    fn into_array(self) -> [f32; W] {
        self.0
    }

    #[inline]
    fn min(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].min(other.0[i])))
    }

    #[inline]
    fn max(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].max(other.0[i])))
    }

    #[inline]
    fn abs(self) -> Self {
        Self(self.0.map(f32::abs))
    }

    #[inline]
    fn lt(self, other: Self) -> [bool; W] {
        core::array::from_fn(|i| self.0[i] < other.0[i])
    }

    #[inline]
    fn gt(self, other: Self) -> [bool; W] {
        core::array::from_fn(|i| self.0[i] > other.0[i])
    }

    #[inline]
    fn ge(self, other: Self) -> [bool; W] {
        core::array::from_fn(|i| self.0[i] >= other.0[i])
    }

    #[inline]
    fn select(mask: [bool; W], if_true: Self, if_false: Self) -> Self {
        Self(core::array::from_fn(|i| {
            if mask[i] { if_true.0[i] } else { if_false.0[i] }
        }))
    }

    #[inline]
    fn mask_and(a: [bool; W], b: [bool; W]) -> [bool; W] {
        core::array::from_fn(|i| a[i] && b[i])
    }

    #[inline]
    fn mask_any(mask: [bool; W]) -> bool {
        mask.iter().any(|&lane| lane)
    }

    #[inline]
    fn mask_all(mask: [bool; W]) -> bool {
        mask.iter().all(|&lane| lane)
    }

    #[inline]
    fn reduce_add(self) -> f32 {
        self.0.iter().sum()
    }
}

impl<const W: usize> FloatRegister for ArrayReg<f32, W> {
    #[inline]
    fn floor(self) -> Self {
        Self(self.0.map(|v| F32(v).floor().0))
    }

    #[inline]
    fn is_finite(self) -> [bool; W] {
        self.0.map(f32::is_finite)
    }

    #[inline]
    fn exp2(self) -> Self {
        Self(self.0.map(|v| F32(v).exp2().0))
    }

    #[inline]
    fn sin_cos(self) -> (Self, Self) {
        let pairs = self.0.map(|v| F32(v).sin_cos());
        (
            Self(pairs.map(|(sin, _)| sin.0)),
            Self(pairs.map(|(_, cos)| cos.0)),
        )
    }

    #[inline]
    fn tan(self) -> Self {
        Self(self.0.map(|v| F32(v).tan().0))
    }

    #[inline]
    fn tanh(self) -> Self {
        Self(self.0.map(|v| F32(v).tanh().0))
    }
}

impl<const W: usize> Register for ArrayReg<i16, W> {
    type Scalar = i16;
    type Array = [i16; W];
    type Mask = [bool; W];

    const LANES: usize = W;
    const ZERO: Self = Self([0; W]);

    #[inline]
    fn splat(value: i16) -> Self {
        Self([value; W])
    }

    #[inline]
    fn from_fn(f: impl FnMut(usize) -> i16) -> Self {
        Self(core::array::from_fn(f))
    }

    #[inline]
    fn into_array(self) -> [i16; W] {
        self.0
    }

    #[inline]
    fn min(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].min(other.0[i])))
    }

    #[inline]
    fn max(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].max(other.0[i])))
    }

    /// Wrapping: `i16::MIN` stays `i16::MIN`.
    #[inline]
    fn abs(self) -> Self {
        Self(self.0.map(i16::wrapping_abs))
    }

    #[inline]
    fn lt(self, other: Self) -> [bool; W] {
        core::array::from_fn(|i| self.0[i] < other.0[i])
    }

    #[inline]
    fn gt(self, other: Self) -> [bool; W] {
        core::array::from_fn(|i| self.0[i] > other.0[i])
    }

    #[inline]
    fn ge(self, other: Self) -> [bool; W] {
        core::array::from_fn(|i| self.0[i] >= other.0[i])
    }

    #[inline]
    fn select(mask: [bool; W], if_true: Self, if_false: Self) -> Self {
        Self(core::array::from_fn(|i| {
            if mask[i] { if_true.0[i] } else { if_false.0[i] }
        }))
    }

    #[inline]
    fn mask_and(a: [bool; W], b: [bool; W]) -> [bool; W] {
        core::array::from_fn(|i| a[i] && b[i])
    }

    #[inline]
    fn mask_any(mask: [bool; W]) -> bool {
        mask.iter().any(|&lane| lane)
    }

    #[inline]
    fn mask_all(mask: [bool; W]) -> bool {
        mask.iter().all(|&lane| lane)
    }

    #[inline]
    fn reduce_add(self) -> i16 {
        self.0
            .iter()
            .fold(0, |sum, &lane| i16::wrapping_add(sum, lane))
    }
}

impl<const W: usize> IntRegister for ArrayReg<i16, W> {
    #[inline]
    fn saturating_add(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| {
            self.0[i].saturating_add(other.0[i])
        }))
    }

    #[inline]
    fn saturating_sub(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| {
            self.0[i].saturating_sub(other.0[i])
        }))
    }

    #[inline]
    fn mul_q15(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| {
            let product = i32::from(self.0[i]) * i32::from(other.0[i]);
            ((product + (1 << 14)) >> 15).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::math::vector::{ArrayReg, IntRegister, Register};

    type Reg = ArrayReg<i16, 2>;

    const EDGES: [i16; 16] = [
        i16::MIN,
        i16::MIN + 1,
        -16_385,
        -16_384,
        -16_383,
        -2,
        -1,
        0,
        1,
        2,
        16_383,
        16_384,
        16_385,
        i16::MAX - 1,
        i16::MAX,
        255,
    ];

    #[test]
    fn wrapping_operators_match_i32_arithmetic_truncated_to_i16() {
        for (a, b) in value_pairs() {
            let (ra, rb) = (Reg::splat(a), Reg::splat(b));
            assert_eq!(
                (ra + rb).into_array()[0],
                (i32::from(a) + i32::from(b)) as i16
            );
            assert_eq!(
                (ra - rb).into_array()[0],
                (i32::from(a) - i32::from(b)) as i16
            );
            assert_eq!(
                (ra * rb).into_array()[0],
                (i32::from(a) * i32::from(b)) as i16
            );
        }
    }

    #[test]
    fn saturating_add_and_sub_clamp_to_the_i16_range() {
        for (a, b) in value_pairs() {
            let (ra, rb) = (Reg::splat(a), Reg::splat(b));
            assert_eq!(
                ra.saturating_add(rb).into_array()[0],
                clamp_i16(i32::from(a) + i32::from(b))
            );
            assert_eq!(
                ra.saturating_sub(rb).into_array()[0],
                clamp_i16(i32::from(a) - i32::from(b))
            );
        }
    }

    #[test]
    fn q15_multiply_rounds_halves_up_and_saturates() {
        for (a, b) in value_pairs() {
            let got = Reg::splat(a).mul_q15(Reg::splat(b)).into_array()[0];
            assert_eq!(got, q15_reference(a, b), "{a} * {b}");
        }
    }

    #[test]
    fn q15_multiply_known_values() {
        let q = |a: i16, b: i16| Reg::splat(a).mul_q15(Reg::splat(b)).into_array()[0];
        assert_eq!(q(16_384, 16_384), 8_192); // 0.5 * 0.5 = 0.25
        assert_eq!(q(i16::MIN, i16::MIN), i16::MAX); // -1 * -1 saturates just below 1
        assert_eq!(q(i16::MIN, i16::MAX), -32_767);
        assert_eq!(q(1, 16_384), 1); // +0.5 of an LSB rounds up
        assert_eq!(q(-1, 16_384), 0); // -0.5 of an LSB rounds up, towards zero
        assert_eq!(q(1, 16_383), 0);
        assert_eq!(q(-1, 16_383), 0);
        assert_eq!(q(12_345, 0), 0);
        assert_eq!(q(i16::MAX, i16::MAX), 32_766);
    }

    #[test]
    fn q15_multiply_is_commutative() {
        for (a, b) in value_pairs() {
            let ab = Reg::splat(a).mul_q15(Reg::splat(b));
            let ba = Reg::splat(b).mul_q15(Reg::splat(a));
            assert_eq!(ab, ba, "{a} * {b}");
        }
    }

    #[test]
    fn lanes_are_independent() {
        let a = Reg::from_fn(|i| [i16::MAX, i16::MIN][i]);
        let b = Reg::from_fn(|i| [1, -1][i]);
        assert_eq!((a + b).into_array(), [i16::MIN, i16::MAX]);
        assert_eq!(a.saturating_add(b).into_array(), [i16::MAX, i16::MIN]);
        assert_eq!(
            a.saturating_sub(b).into_array(),
            [i16::MAX - 1, i16::MIN + 1]
        );
        assert_eq!(a.abs().into_array(), [i16::MAX, i16::MIN]);
        assert_eq!(a.min(b).into_array(), [1, i16::MIN]);
        assert_eq!(a.max(b).into_array(), [i16::MAX, -1]);
        assert_eq!(a.reduce_add(), -1);
    }

    #[test]
    fn abs_wraps_at_the_most_negative_value() {
        assert_eq!(Reg::splat(i16::MIN).abs().into_array(), [i16::MIN; 2]);
        assert_eq!(Reg::splat(i16::MIN + 1).abs().into_array(), [i16::MAX; 2]);
        assert_eq!(Reg::splat(-5).abs().into_array(), [5; 2]);
    }

    #[test]
    fn compare_and_select_pick_per_lane() {
        let a = Reg::from_fn(|i| [3, 9][i]);
        let b = Reg::from_fn(|i| [5, 5][i]);
        let picked = Reg::select(a.lt(b), a, b);
        assert_eq!(picked.into_array(), [3, 5]);
        assert_eq!(a.lt(a), [false, false]);
        assert_eq!(Reg::splat(i16::MIN).lt(Reg::splat(i16::MAX)), [true, true]);
    }

    fn value_pairs() -> impl Iterator<Item = (i16, i16)> {
        let grid = (i16::MIN..=i16::MAX).step_by(997);
        let values: [i16; EDGES.len()] = EDGES;
        let all = values.into_iter().chain(grid);
        all.clone()
            .flat_map(move |a| all.clone().map(move |b| (a, b)))
    }

    fn clamp_i16(value: i32) -> i16 {
        value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    }

    /// Exact in `f64`: the product has at most 31 bits and the scale is a power of two.
    fn q15_reference(a: i16, b: i16) -> i16 {
        let exact = f64::from(a) * f64::from(b) / 32_768.0;
        (exact + 0.5)
            .floor()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
    }
}
