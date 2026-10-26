use core::ops::{Add, Div, Mul, Neg, Sub};

use crate::math::vector::register::{FloatRegister, IntRegister, Register};

/// A logical vector of `LEN = N * R::LANES` scalars held in `N` registers.
///
/// The logical length is independent of the register width: element `i` lives in
/// register `i / R::LANES`, lane `i % R::LANES`, so `from_fn`, `lane`, `load` and
/// `store` behave identically whatever `R` is. Element-wise operations apply the
/// register operation to each register in turn.
///
/// `N` is the register count, not the element count; target aliases derive it
/// from the wanted length (see the vectorisation plan in `plans/vectorisation/`).
///
/// A vector with no registers does not compile, whether its length is read or
/// it is built:
///
/// ```compile_fail,E0080
/// use synth_core::math::vector::{ArrayReg, Vectorised};
///
/// const _: usize = Vectorised::<ArrayReg<f32, 4>, 0>::LEN;
/// ```
///
/// ```compile_fail,E0080
/// use synth_core::math::vector::{ArrayReg, Vectorised};
///
/// let _ = Vectorised::<ArrayReg<f32, 4>, 0>::splat(0.0);
/// ```
///
/// Operations without a counterpart for the scalar type are not available on it:
///
/// ```compile_fail,E0599
/// use synth_core::math::vector::{ArrayReg, Vectorised};
///
/// let _ = Vectorised::<ArrayReg<i16, 2>, 8>::splat(1).floor();
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vectorised<R: Register, const N: usize>([R; N]);

impl<R: Register, const N: usize> Vectorised<R, N> {
    /// Number of registers.
    pub const REGISTERS: usize = N;
    /// Number of logical scalar elements.
    ///
    /// Evaluating it (directly, or through any constructor) rejects a type with
    /// no registers or a register with no lanes at compile time.
    pub const LEN: usize = {
        assert!(N > 0, "a vectorised type needs at least one register");
        assert!(R::LANES > 0, "a register needs at least one lane");
        N * R::LANES
    };
    pub const ZERO: Self = Self([R::ZERO; N]);

    #[inline]
    pub fn splat(value: R::Scalar) -> Self {
        let _ = Self::LEN;
        Self([R::splat(value); N])
    }

    /// Builds the vector from a function of the logical element index.
    #[inline]
    pub fn from_fn(mut f: impl FnMut(usize) -> R::Scalar) -> Self {
        let _ = Self::LEN;
        Self(core::array::from_fn(|register| {
            R::from_fn(|lane| f(register * R::LANES + lane))
        }))
    }

    /// Loads `LEN` scalars; panics if `src.len() != LEN`.
    #[inline]
    pub fn load(src: &[R::Scalar]) -> Self {
        assert_eq!(src.len(), Self::LEN);
        Self::from_fn(|i| src[i])
    }

    /// Stores all `LEN` scalars; panics if `out.len() != LEN`.
    #[inline]
    pub fn store(&self, out: &mut [R::Scalar]) {
        assert_eq!(out.len(), Self::LEN);
        for (register, chunk) in self.0.iter().zip(out.chunks_exact_mut(R::LANES)) {
            chunk.copy_from_slice(register.into_array().as_ref());
        }
    }

    #[inline]
    pub fn lane(&self, index: usize) -> R::Scalar {
        self.0[index / R::LANES].into_array().as_ref()[index % R::LANES]
    }

    #[inline]
    pub fn replace_lane(mut self, index: usize, value: R::Scalar) -> Self {
        let register = &mut self.0[index / R::LANES];
        let mut lanes = register.into_array();
        lanes.as_mut()[index % R::LANES] = value;
        *register = R::from_fn(|lane| lanes.as_ref()[lane]);
        self
    }

    #[inline]
    pub fn registers(&self) -> &[R; N] {
        &self.0
    }

    /// Applies a register-level operation to every register.
    #[inline]
    pub fn map_registers(self, f: impl FnMut(R) -> R) -> Self {
        Self(self.0.map(f))
    }

    #[inline]
    pub fn min(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].min(other.0[i])))
    }

    #[inline]
    pub fn max(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].max(other.0[i])))
    }

    #[inline]
    pub fn clamp(self, min: Self, max: Self) -> Self {
        self.max(min).min(max)
    }

    #[inline]
    pub fn abs(self) -> Self {
        self.map_registers(R::abs)
    }

    #[inline]
    pub fn lt(self, other: Self) -> VMask<R, N> {
        VMask(core::array::from_fn(|i| self.0[i].lt(other.0[i])))
    }

    /// Per element: `if_true` where `mask` is set, otherwise `if_false`.
    #[inline]
    pub fn select(mask: VMask<R, N>, if_true: Self, if_false: Self) -> Self {
        Self(core::array::from_fn(|i| {
            R::select(mask.0[i], if_true.0[i], if_false.0[i])
        }))
    }

    /// Sum of all elements: registers are added lane-wise first, then the lanes
    /// of the result are reduced once. Float results therefore depend on the
    /// register width at the rounding level; integer results do not.
    #[inline]
    pub fn reduce_add(self) -> R::Scalar {
        let _ = Self::LEN;
        self.0
            .iter()
            .skip(1)
            .fold(self.0[0], |sum, &register| sum + register)
            .reduce_add()
    }
}

impl<R: FloatRegister, const N: usize> Vectorised<R, N> {
    #[inline]
    pub fn floor(self) -> Self {
        self.map_registers(R::floor)
    }
}

impl<R: IntRegister, const N: usize> Vectorised<R, N> {
    #[inline]
    pub fn saturating_add(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| {
            self.0[i].saturating_add(other.0[i])
        }))
    }

    #[inline]
    pub fn saturating_sub(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| {
            self.0[i].saturating_sub(other.0[i])
        }))
    }

    #[inline]
    pub fn mul_q15(self, other: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i].mul_q15(other.0[i])))
    }
}

impl<R: Register, const N: usize> Default for Vectorised<R, N> {
    #[inline]
    fn default() -> Self {
        Self::ZERO
    }
}

macro_rules! impl_vectorised_binop {
    ($trait:ident, $method:ident) => {
        impl<R: Register, const N: usize> $trait for Vectorised<R, N> {
            type Output = Self;

            #[inline]
            fn $method(self, rhs: Self) -> Self {
                Self(core::array::from_fn(|i| {
                    $trait::$method(self.0[i], rhs.0[i])
                }))
            }
        }
    };
}

impl_vectorised_binop!(Add, add);
impl_vectorised_binop!(Sub, sub);
impl_vectorised_binop!(Mul, mul);

macro_rules! impl_vectorised_scalar_op {
    ($bound:path, $scalar:ty, $trait:ident, $method:ident) => {
        impl<R: $bound, const N: usize> $trait<$scalar> for Vectorised<R, N> {
            type Output = Self;

            #[inline]
            fn $method(self, rhs: $scalar) -> Self {
                self.map_registers(|register| $trait::$method(register, R::splat(rhs)))
            }
        }
    };
}

impl_vectorised_scalar_op!(FloatRegister, f32, Add, add);
impl_vectorised_scalar_op!(FloatRegister, f32, Sub, sub);
impl_vectorised_scalar_op!(FloatRegister, f32, Mul, mul);
impl_vectorised_scalar_op!(FloatRegister, f32, Div, div);
impl_vectorised_scalar_op!(IntRegister, i16, Add, add);
impl_vectorised_scalar_op!(IntRegister, i16, Sub, sub);
impl_vectorised_scalar_op!(IntRegister, i16, Mul, mul);

impl<R: FloatRegister, const N: usize> Div for Vectorised<R, N> {
    type Output = Self;

    #[inline]
    fn div(self, rhs: Self) -> Self {
        Self(core::array::from_fn(|i| self.0[i] / rhs.0[i]))
    }
}

impl<R: FloatRegister, const N: usize> Neg for Vectorised<R, N> {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        self.map_registers(|register| -register)
    }
}

/// Result of a lane-wise comparison on a [`Vectorised`], consumed by
/// [`Vectorised::select`].
#[derive(Clone, Copy)]
pub struct VMask<R: Register, const N: usize>([R::Mask; N]);

#[cfg(test)]
mod tests {
    use crate::math::vector::{ArrayReg, Vectorised};

    const LEN: usize = 16;

    macro_rules! at_every_width {
        ($check:ident) => {
            $check::<1, 16>();
            $check::<2, 8>();
            $check::<4, 4>();
            $check::<8, 2>();
            $check::<16, 1>();
        };
    }

    #[test]
    fn lengths_and_sizes_follow_registers_times_lanes() {
        at_every_width!(check_lengths_and_sizes);
        assert_eq!(Vectorised::<ArrayReg<f32, 4>, 3>::LEN, 12);
        assert_eq!(Vectorised::<ArrayReg<f32, 3>, 2>::LEN, 6);
        assert_eq!(Vectorised::<ArrayReg<f32, 4>, 3>::REGISTERS, 3);
    }

    #[test]
    fn logical_order_is_the_same_at_every_width() {
        at_every_width!(check_logical_order);
    }

    #[test]
    fn load_and_store_round_trip() {
        at_every_width!(check_load_store);
    }

    #[test]
    #[should_panic]
    fn store_rejects_a_wrong_length_slice() {
        let v = Vectorised::<ArrayReg<f32, 4>, 4>::splat(1.0);
        v.store(&mut [0.0; 15]);
    }

    #[test]
    #[should_panic]
    fn load_rejects_a_wrong_length_slice() {
        let _ = Vectorised::<ArrayReg<f32, 4>, 4>::load(&[0.0; 17]);
    }

    #[test]
    fn replace_lane_touches_one_element_across_register_boundaries() {
        at_every_width!(check_replace_lane);
    }

    #[test]
    fn float_ops_match_a_scalar_reference_at_every_width() {
        at_every_width!(check_float_ops);
    }

    #[test]
    fn float_ops_are_bit_identical_across_widths() {
        let reference = float_battery::<1, 16>();
        assert_eq!(float_battery::<2, 8>(), reference);
        assert_eq!(float_battery::<4, 4>(), reference);
        assert_eq!(float_battery::<8, 2>(), reference);
        assert_eq!(float_battery::<16, 1>(), reference);
    }

    #[test]
    fn select_follows_the_mask_across_register_boundaries() {
        at_every_width!(check_select);
    }

    #[test]
    fn scalar_right_hand_sides_apply_to_every_element() {
        at_every_width!(check_scalar_rhs);
    }

    #[test]
    fn float_reduction_sums_every_element() {
        at_every_width!(check_float_reduction);
    }

    #[test]
    fn int_reduction_wraps_exactly_at_every_width() {
        at_every_width!(check_int_reduction);
    }

    #[test]
    fn int_ops_wrap_saturate_and_scale_q15() {
        at_every_width!(check_int_ops);
    }

    #[test]
    fn int_ops_are_bit_identical_across_widths() {
        let reference = int_battery::<1, 16>();
        assert_eq!(int_battery::<2, 8>(), reference);
        assert_eq!(int_battery::<4, 4>(), reference);
        assert_eq!(int_battery::<8, 2>(), reference);
        assert_eq!(int_battery::<16, 1>(), reference);
    }

    #[test]
    fn int_compare_select_min_max_follow_the_logical_order() {
        at_every_width!(check_int_ordering);
    }

    #[test]
    fn map_registers_visits_each_register_once() {
        let v = Vectorised::<ArrayReg<f32, 4>, 4>::from_fn(|i| i as f32);
        let mut visits = 0;
        let doubled = v.map_registers(|register| {
            visits += 1;
            register + register
        });
        assert_eq!(visits, 4);
        assert_eq!(doubled.lane(15), 30.0);
        assert_eq!(doubled.registers().len(), 4);
    }

    #[test]
    fn default_and_zero_are_all_zero() {
        let zero = Vectorised::<ArrayReg<f32, 4>, 4>::ZERO;
        assert_eq!(zero, Vectorised::default());
        assert_eq!(zero.reduce_add(), 0.0);
        assert_eq!(Vectorised::<ArrayReg<i16, 2>, 8>::ZERO.reduce_add(), 0);
    }

    fn check_lengths_and_sizes<const W: usize, const N: usize>() {
        assert_eq!(Vectorised::<ArrayReg<f32, W>, N>::LEN, LEN);
        assert_eq!(Vectorised::<ArrayReg<f32, W>, N>::REGISTERS, N);
        assert_eq!(size_of::<Vectorised<ArrayReg<f32, W>, N>>(), LEN * 4);
        assert_eq!(size_of::<Vectorised<ArrayReg<i16, W>, N>>(), LEN * 2);
    }

    fn check_logical_order<const W: usize, const N: usize>() {
        let v = Vectorised::<ArrayReg<f32, W>, N>::from_fn(|i| i as f32);
        for i in 0..LEN {
            assert_eq!(v.lane(i), i as f32, "W={W} lane {i}");
        }
        let mut out = [0.0; LEN];
        v.store(&mut out);
        assert_eq!(out, core::array::from_fn::<f32, LEN, _>(|i| i as f32));
    }

    fn check_load_store<const W: usize, const N: usize>() {
        let src: [i16; LEN] = core::array::from_fn(|i| i as i16 * 3 - 20);
        let v = Vectorised::<ArrayReg<i16, W>, N>::load(&src);
        let mut out = [0; LEN];
        v.store(&mut out);
        assert_eq!(out, src);
    }

    fn check_replace_lane<const W: usize, const N: usize>() {
        let base = Vectorised::<ArrayReg<f32, W>, N>::from_fn(|i| i as f32);
        for index in [0, W - 1, W.min(LEN - 1), LEN - 1] {
            let changed = base.replace_lane(index, 99.0);
            for i in 0..LEN {
                let expected = if i == index { 99.0 } else { i as f32 };
                assert_eq!(
                    changed.lane(i),
                    expected,
                    "W={W} replaced {index}, lane {i}"
                );
            }
        }
    }

    fn float_inputs() -> ([f32; LEN], [f32; LEN]) {
        let a = core::array::from_fn(|i| i as f32 * 0.75 - 5.5);
        let b = core::array::from_fn(|i| (i % 5) as f32 * 1.25 - 2.0);
        (a, b)
    }

    fn float_battery<const W: usize, const N: usize>() -> [u32; LEN * 8] {
        type V<const W: usize, const N: usize> = Vectorised<ArrayReg<f32, W>, N>;
        let (a, b) = float_inputs();
        let (a, b) = (V::<W, N>::load(&a), V::<W, N>::load(&b));
        let results = [
            a + b,
            a - b,
            a * b,
            a / (b.abs() + 1.0),
            -a,
            a.min(b),
            a.max(b),
            a.clamp(V::<W, N>::splat(-1.0), V::<W, N>::splat(2.0)),
        ];
        let mut bits = [0; LEN * 8];
        for (row, result) in results.iter().enumerate() {
            let mut out = [0.0; LEN];
            result.store(&mut out);
            for (i, value) in out.into_iter().enumerate() {
                bits[row * LEN + i] = value.to_bits();
            }
        }
        bits
    }

    fn check_float_ops<const W: usize, const N: usize>() {
        type V<const W: usize, const N: usize> = Vectorised<ArrayReg<f32, W>, N>;
        let (a, b) = float_inputs();
        let (va, vb) = (V::<W, N>::load(&a), V::<W, N>::load(&b));
        for i in 0..LEN {
            assert_eq!((va + vb).lane(i), a[i] + b[i]);
            assert_eq!((va - vb).lane(i), a[i] - b[i]);
            assert_eq!((va * vb).lane(i), a[i] * b[i]);
            assert_eq!((va / (vb.abs() + 1.0)).lane(i), a[i] / (b[i].abs() + 1.0));
            assert_eq!((-va).lane(i), -a[i]);
            assert_eq!(va.abs().lane(i), a[i].abs());
            assert_eq!(va.floor().lane(i), a[i].floor());
            assert_eq!(va.min(vb).lane(i), a[i].min(b[i]));
            assert_eq!(va.max(vb).lane(i), a[i].max(b[i]));
            assert_eq!(
                va.clamp(V::<W, N>::splat(-1.0), V::<W, N>::splat(2.0))
                    .lane(i),
                a[i].clamp(-1.0, 2.0)
            );
        }
    }

    fn check_select<const W: usize, const N: usize>() {
        type V<const W: usize, const N: usize> = Vectorised<ArrayReg<f32, W>, N>;
        let v = V::<W, N>::from_fn(|i| i as f32);
        let mask = v.lt(V::<W, N>::splat(5.5));
        let selected = V::<W, N>::select(mask, V::splat(1.0), V::splat(-1.0));
        for i in 0..LEN {
            assert_eq!(
                selected.lane(i),
                if i < 6 { 1.0 } else { -1.0 },
                "W={W} lane {i}"
            );
        }
    }

    fn check_scalar_rhs<const W: usize, const N: usize>() {
        let f = Vectorised::<ArrayReg<f32, W>, N>::from_fn(|i| i as f32);
        let g = Vectorised::<ArrayReg<i16, W>, N>::from_fn(|i| i as i16);
        for i in 0..LEN {
            assert_eq!((f + 1.5).lane(i), i as f32 + 1.5);
            assert_eq!((f - 1.5).lane(i), i as f32 - 1.5);
            assert_eq!((f * 2.0).lane(i), i as f32 * 2.0);
            assert_eq!((f / 4.0).lane(i), i as f32 / 4.0);
            assert_eq!((g + 3).lane(i), i as i16 + 3);
            assert_eq!((g - 3).lane(i), i as i16 - 3);
            assert_eq!((g * 3).lane(i), i as i16 * 3);
        }
    }

    fn check_float_reduction<const W: usize, const N: usize>() {
        let v = Vectorised::<ArrayReg<f32, W>, N>::from_fn(|i| i as f32 + 1.0);
        // Small integers are exact in f32, so every summation order agrees.
        assert_eq!(v.reduce_add(), 136.0);
    }

    fn check_int_reduction<const W: usize, const N: usize>() {
        let v = Vectorised::<ArrayReg<i16, W>, N>::from_fn(|i| 30_000 + i as i16);
        let expected = (0..LEN as i16).fold(0i16, |sum, i| sum.wrapping_add(30_000 + i));
        assert_eq!(v.reduce_add(), expected);
    }

    fn int_inputs() -> ([i16; LEN], [i16; LEN]) {
        let a = core::array::from_fn(|i| {
            [i16::MIN, -20_000, -1, 0, 1, 20_000, i16::MAX, 16_384][i % 8]
        });
        let b = core::array::from_fn(|i| {
            [1, i16::MAX, i16::MIN, -16_384, 3, -7, i16::MIN, 16_384][(i + 3) % 8]
        });
        (a, b)
    }

    fn int_battery<const W: usize, const N: usize>() -> [i16; LEN * 9] {
        type V<const W: usize, const N: usize> = Vectorised<ArrayReg<i16, W>, N>;
        let (a, b) = int_inputs();
        let (a, b) = (V::<W, N>::load(&a), V::<W, N>::load(&b));
        let results = [
            a + b,
            a - b,
            a * b,
            a.saturating_add(b),
            a.saturating_sub(b),
            a.mul_q15(b),
            a.abs(),
            a.min(b),
            V::select(a.lt(b), a, b),
        ];
        let mut out = [0; LEN * 9];
        for (row, result) in results.iter().enumerate() {
            result.store(&mut out[row * LEN..(row + 1) * LEN]);
        }
        out
    }

    fn check_int_ordering<const W: usize, const N: usize>() {
        type V<const W: usize, const N: usize> = Vectorised<ArrayReg<i16, W>, N>;
        let (a, b) = int_inputs();
        let (va, vb) = (V::<W, N>::load(&a), V::<W, N>::load(&b));
        let lt = va.lt(vb);
        let picked = V::select(lt, va, vb);
        for i in 0..LEN {
            assert_eq!(va.min(vb).lane(i), a[i].min(b[i]), "W={W} min {i}");
            assert_eq!(va.max(vb).lane(i), a[i].max(b[i]), "W={W} max {i}");
            assert_eq!(
                picked.lane(i),
                if a[i] < b[i] { a[i] } else { b[i] },
                "W={W} select {i}"
            );
            assert_eq!(
                va.clamp(V::splat(-100), V::splat(100)).lane(i),
                a[i].clamp(-100, 100),
                "W={W} clamp {i}"
            );
        }
    }

    fn check_int_ops<const W: usize, const N: usize>() {
        type V<const W: usize, const N: usize> = Vectorised<ArrayReg<i16, W>, N>;
        let max = V::<W, N>::splat(i16::MAX);
        let min = V::<W, N>::splat(i16::MIN);
        let one = V::<W, N>::splat(1);
        assert_eq!((max + one).lane(LEN - 1), i16::MIN);
        assert_eq!(max.saturating_add(one).lane(LEN - 1), i16::MAX);
        assert_eq!(min.saturating_sub(one).lane(0), i16::MIN);
        assert_eq!(min.abs().lane(0), i16::MIN);
        assert_eq!((V::<W, N>::splat(-7).abs()).lane(3), 7);

        let half = V::<W, N>::splat(16_384);
        assert_eq!(half.mul_q15(half).lane(5), 8_192);
        assert_eq!(min.mul_q15(min).lane(5), i16::MAX);
        assert_eq!(V::<W, N>::splat(1).mul_q15(V::splat(16_384)).lane(0), 1);
        assert_eq!(V::<W, N>::splat(1).mul_q15(V::splat(16_383)).lane(0), 0);
        assert_eq!(V::<W, N>::splat(-1).mul_q15(V::splat(16_384)).lane(0), 0);
    }
}
