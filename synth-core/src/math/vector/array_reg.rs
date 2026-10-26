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
    fn select(mask: [bool; W], if_true: Self, if_false: Self) -> Self {
        Self(core::array::from_fn(|i| {
            if mask[i] { if_true.0[i] } else { if_false.0[i] }
        }))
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
    fn select(mask: [bool; W], if_true: Self, if_false: Self) -> Self {
        Self(core::array::from_fn(|i| {
            if mask[i] { if_true.0[i] } else { if_false.0[i] }
        }))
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
