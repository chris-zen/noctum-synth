use crate::math::{
    WideF32,
    vector::register::{FloatRegister, Register},
};

/// `WideF32` is the target-selected `f32` register: its width and backend follow
/// the `wide-*` and `fast-math` features, and this impl only delegates to its
/// inherent methods, so every backend behaves exactly as it does elsewhere.
///
/// Masks keep the existing convention: a `WideF32` whose lanes are all-ones or
/// zero bit patterns.
impl Register for WideF32 {
    type Scalar = f32;
    type Array = [f32; WideF32::LANES];
    type Mask = WideF32;

    const LANES: usize = WideF32::LANES;
    const ZERO: Self = WideF32::ZERO;

    #[inline]
    fn splat(value: f32) -> Self {
        WideF32::splat(value)
    }

    #[inline]
    fn from_fn(f: impl FnMut(usize) -> f32) -> Self {
        WideF32::new(core::array::from_fn(f))
    }

    #[inline]
    fn into_array(self) -> [f32; WideF32::LANES] {
        WideF32::to_array(self)
    }

    #[inline]
    fn min(self, other: Self) -> Self {
        WideF32::min(self, other)
    }

    #[inline]
    fn max(self, other: Self) -> Self {
        WideF32::max(self, other)
    }

    #[inline]
    fn abs(self) -> Self {
        WideF32::abs(self)
    }

    #[inline]
    fn lt(self, other: Self) -> WideF32 {
        self.simd_lt(other)
    }

    #[inline]
    fn gt(self, other: Self) -> WideF32 {
        self.simd_gt(other)
    }

    #[inline]
    fn ge(self, other: Self) -> WideF32 {
        self.simd_ge(other)
    }

    #[inline]
    fn select(mask: WideF32, if_true: Self, if_false: Self) -> Self {
        mask.blend(if_true, if_false)
    }

    #[inline]
    fn mask_and(a: WideF32, b: WideF32) -> WideF32 {
        a & b
    }

    #[inline]
    fn mask_any(mask: WideF32) -> bool {
        mask.any()
    }

    #[inline]
    fn mask_all(mask: WideF32) -> bool {
        mask.all()
    }

    #[inline]
    fn reduce_add(self) -> f32 {
        WideF32::reduce_add(self)
    }
}

impl FloatRegister for WideF32 {
    #[inline]
    fn floor(self) -> Self {
        WideF32::floor(self)
    }

    #[inline]
    fn is_finite(self) -> WideF32 {
        WideF32::is_finite(self)
    }

    #[inline]
    fn exp2(self) -> Self {
        WideF32::exp2(self)
    }

    #[inline]
    fn sin_cos(self) -> (Self, Self) {
        WideF32::sin_cos(self)
    }

    #[inline]
    fn tan(self) -> Self {
        WideF32::tan(self)
    }

    #[inline]
    fn tanh(self) -> Self {
        WideF32::tanh(self)
    }
}

#[cfg(test)]
mod tests {
    use crate::math::{
        WideF32,
        vector::{ArrayReg, FloatRegister, Register, Vectorised},
    };

    /// Whole registers at every width: 3 lanes do not divide 16.
    const LEN: usize = if cfg!(feature = "wide-3") { 12 } else { 16 };
    const REGISTERS: usize = LEN / WideF32::LANES;

    type Wide = Vectorised<WideF32, REGISTERS>;
    type Reference = Vectorised<ArrayReg<f32, { WideF32::LANES }>, REGISTERS>;

    #[test]
    fn the_target_register_gives_the_requested_logical_length() {
        assert!(LEN.is_multiple_of(WideF32::LANES));
        assert_eq!(Wide::LEN, LEN);
        assert_eq!(Wide::REGISTERS, REGISTERS);
        assert_eq!(<WideF32 as Register>::LANES, WideF32::LANES);
        assert_eq!(size_of::<Wide>(), size_of::<WideF32>() * REGISTERS);
    }

    #[test]
    fn register_methods_match_the_inherent_ones() {
        let a = <WideF32 as Register>::from_fn(|i| i as f32 * 1.5 - 2.0);
        let b = <WideF32 as Register>::from_fn(|i| (i % 3) as f32 - 1.0);
        assert_eq!(Register::min(a, b), a.min(b));
        assert_eq!(Register::max(a, b), a.max(b));
        assert_eq!(Register::abs(a), a.abs());
        assert_eq!(Register::reduce_add(a), a.reduce_add());
        assert_eq!(FloatRegister::floor(a), a.floor());
        assert_eq!(Register::into_array(a), a.to_array());
        assert_eq!(<WideF32 as Register>::splat(2.5), WideF32::splat(2.5));
        assert_eq!(<WideF32 as Register>::ZERO, WideF32::ZERO);
        assert_eq!(
            <WideF32 as Register>::select(a.simd_lt(b), a, b),
            a.simd_lt(b).blend(a, b)
        );
    }

    #[test]
    fn logical_order_and_lane_access_follow_the_register_width() {
        let v = Wide::from_fn(|i| i as f32);
        for i in 0..LEN {
            assert_eq!(v.lane(i), i as f32);
        }
        let mut out = [0.0; LEN];
        v.store(&mut out);
        assert_eq!(out, core::array::from_fn::<f32, LEN, _>(|i| i as f32));
        assert_eq!(Wide::load(&out), v);
        for (r, register) in v.registers().iter().enumerate() {
            let lanes = register.to_array();
            for (l, lane) in lanes.into_iter().enumerate() {
                assert_eq!(lane, (r * WideF32::LANES + l) as f32);
            }
        }
    }

    #[test]
    fn replace_lane_changes_one_element_in_any_register() {
        let base = Wide::from_fn(|i| i as f32);
        for index in [0, WideF32::LANES - 1, WideF32::LANES.min(LEN - 1), LEN - 1] {
            let changed = base.replace_lane(index, -7.0);
            for i in 0..LEN {
                let expected = if i == index { -7.0 } else { i as f32 };
                assert_eq!(changed.lane(i), expected, "replaced {index}, lane {i}");
            }
        }
    }

    #[test]
    fn float_ops_equal_the_array_register_reference_bit_for_bit() {
        let a: [f32; LEN] = core::array::from_fn(|i| i as f32 * 0.75 - 5.5);
        let b: [f32; LEN] = core::array::from_fn(|i| (i % 5) as f32 * 1.25 - 2.0);
        let (wa, wb) = (Wide::load(&a), Wide::load(&b));
        let (ra, rb) = (Reference::load(&a), Reference::load(&b));

        assert_same(wa + wb, ra + rb);
        assert_same(wa - wb, ra - rb);
        assert_same(wa * wb, ra * rb);
        assert_same(wa / (wb.abs() + 1.0), ra / (rb.abs() + 1.0));
        assert_same(-wa, -ra);
        assert_same(wa.abs(), ra.abs());
        assert_same(wa.floor(), ra.floor());
        assert_same(wa.min(wb), ra.min(rb));
        assert_same(wa.max(wb), ra.max(rb));
        assert_same(
            wa.clamp(Wide::splat(-1.0), Wide::splat(2.0)),
            ra.clamp(Reference::splat(-1.0), Reference::splat(2.0)),
        );
        assert_same(wa + 1.5, ra + 1.5);
        assert_same(wa - 1.5, ra - 1.5);
        assert_same(wa * 2.0, ra * 2.0);
        assert_same(wa / 4.0, ra / 4.0);
    }

    #[test]
    fn float_ops_equal_a_scalar_loop() {
        let a: [f32; LEN] = core::array::from_fn(|i| i as f32 * 0.75 - 5.5);
        let b: [f32; LEN] = core::array::from_fn(|i| (i % 5) as f32 * 1.25 - 2.0);
        let (wa, wb) = (Wide::load(&a), Wide::load(&b));
        for i in 0..LEN {
            assert_eq!((wa + wb).lane(i), a[i] + b[i]);
            assert_eq!((wa * wb).lane(i), a[i] * b[i]);
            assert_eq!(wa.min(wb).lane(i), a[i].min(b[i]));
            assert_eq!(wa.max(wb).lane(i), a[i].max(b[i]));
            assert_eq!(wa.abs().lane(i), a[i].abs());
        }
    }

    #[test]
    fn compare_and_select_work_across_register_boundaries() {
        let v = Wide::from_fn(|i| i as f32);
        let mask = v.lt(Wide::splat(5.5));
        let selected = Wide::select(mask, Wide::splat(1.0), Wide::splat(-1.0));
        for i in 0..LEN {
            assert_eq!(selected.lane(i), if i < 6 { 1.0 } else { -1.0 }, "lane {i}");
        }
    }

    #[test]
    fn reduce_add_sums_every_element() {
        let v = Wide::from_fn(|i| i as f32 + 1.0);
        assert_eq!(v.reduce_add(), (LEN * (LEN + 1) / 2) as f32);
    }

    #[test]
    fn new_register_methods_match_the_inherent_ones() {
        let a = <WideF32 as Register>::from_fn(|i| i as f32 * 0.5 - 1.0);
        let b = <WideF32 as Register>::from_fn(|i| (i % 3) as f32 * 0.5 - 0.5);
        assert_same_bits(Register::gt(a, b), a.simd_gt(b));
        assert_same_bits(Register::ge(a, b), a.simd_ge(b));
        let (lt, gt) = (a.simd_lt(b), a.simd_gt(b));
        assert_same_bits(<WideF32 as Register>::mask_and(lt, gt), lt & gt);
        assert_eq!(<WideF32 as Register>::mask_any(gt), gt.any());
        assert_eq!(<WideF32 as Register>::mask_all(gt), gt.all());
        let with_nan = a.replace_lane(0, f32::NAN);
        assert_same_bits(FloatRegister::is_finite(with_nan), with_nan.is_finite());
        assert_same_bits(FloatRegister::exp2(a), a.exp2());
        assert_same_bits(FloatRegister::tan(a), a.tan());
        assert_same_bits(FloatRegister::tanh(a), a.tanh());
        let (sin, cos) = FloatRegister::sin_cos(a);
        assert_same_bits(sin, a.sin_cos().0);
        assert_same_bits(cos, a.sin_cos().1);
    }

    #[test]
    fn comparisons_and_mask_reductions_work_across_register_boundaries() {
        let v = Wide::from_fn(|i| i as f32);
        let limit = Wide::splat(5.0);
        let above = Wide::select(v.gt(limit), Wide::splat(1.0), Wide::ZERO);
        let at_or_above = Wide::select(v.ge(limit), Wide::splat(1.0), Wide::ZERO);
        for i in 0..LEN {
            assert_eq!(above.lane(i), f32::from(i > 5), "gt {i}");
            assert_eq!(at_or_above.lane(i), f32::from(i >= 5), "ge {i}");
        }
        assert!(v.gt(limit).any() && !v.gt(limit).all());
        assert!(!v.lt(Wide::ZERO).any());
        assert!(v.lt(Wide::splat(100.0)).all());
        let band = v.ge(Wide::splat(7.0)) & v.lt(Wide::splat(9.0));
        let count = Wide::select(band, Wide::splat(1.0), Wide::ZERO).reduce_add();
        assert_eq!(count, 2.0);
    }

    #[test]
    fn is_finite_flags_non_finite_elements_in_every_register() {
        let clean = Wide::from_fn(|i| i as f32);
        assert!(clean.is_finite().all());
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for index in 0..LEN {
                let mask = clean.replace_lane(index, bad).is_finite();
                assert!(!mask.all(), "{bad} at {index}");
                let kept = Wide::select(mask, Wide::splat(1.0), Wide::ZERO);
                for i in 0..LEN {
                    assert_eq!(kept.lane(i), f32::from(i != index), "{bad} at {index}, {i}");
                }
            }
        }
    }

    #[test]
    fn math_functions_agree_with_the_array_reference() {
        let inputs: [f32; LEN] = core::array::from_fn(|i| i as f32 * 0.15 - 1.2);
        let (wide, reference) = (Wide::load(&inputs), Reference::load(&inputs));
        let (wide_sin, wide_cos) = wide.sin_cos();
        let (ref_sin, ref_cos) = reference.sin_cos();
        let pairs = [
            (wide.exp2(), reference.exp2()),
            (wide_sin, ref_sin),
            (wide_cos, ref_cos),
            (wide.tan(), reference.tan()),
            (wide.tanh(), reference.tanh()),
            (wide.wrap01(), reference.wrap01()),
        ];
        for (row, (got, expected)) in pairs.iter().enumerate() {
            for (i, input) in inputs.iter().enumerate() {
                let (got, expected) = (got.lane(i), expected.lane(i));
                let tolerance = 5e-3 * expected.abs().max(1.0);
                assert!(
                    (got - expected).abs() <= tolerance,
                    "function {row}, input {input}: {got} vs {expected}"
                );
            }
        }
    }

    #[test]
    fn reduce_mean_matches_the_register_mean_for_a_single_register() {
        let v = Wide::from_fn(|i| i as f32 + 1.0);
        assert_eq!(v.reduce_mean(), (LEN + 1) as f32 / 2.0);
        let one = Vectorised::<WideF32, 1>::from_fn(|i| i as f32 + 1.0);
        assert_eq!(one.reduce_mean(), one.registers()[0].reduce_mean(),);
    }

    #[test]
    fn array_conversion_and_assignment_work_on_wide_registers() {
        let array: [f32; LEN] = core::array::from_fn(|i| i as f32 - 3.0);
        let v = Wide::from_array(array);
        assert_eq!(v.into_array::<LEN>(), array);
        let mut x = v;
        x += 1.0;
        x *= v;
        assert_eq!(x, (v + 1.0) * v);
        assert_eq!(2.0 - v, Wide::splat(2.0) - v);
        assert_eq!(Wide::splat(0.5).uniform_value(), Some(0.5));
        assert_eq!(v.uniform_value(), None);
    }

    #[test]
    fn map_registers_applies_register_methods() {
        let v = Wide::from_fn(|i| i as f32 - 7.5);
        let mapped = v.map_registers(WideF32::abs);
        for i in 0..LEN {
            assert_eq!(mapped.lane(i), (i as f32 - 7.5).abs());
        }
    }

    fn assert_same_bits(a: WideF32, b: WideF32) {
        let (a, b) = (a.to_array(), b.to_array());
        for lane in 0..WideF32::LANES {
            assert_eq!(a[lane].to_bits(), b[lane].to_bits(), "lane {lane}");
        }
    }

    fn assert_same(wide: Wide, reference: Reference) {
        let (mut got, mut expected) = ([0.0; LEN], [0.0; LEN]);
        wide.store(&mut got);
        reference.store(&mut expected);
        for i in 0..LEN {
            assert_eq!(got[i].to_bits(), expected[i].to_bits(), "lane {i}");
        }
    }
}
