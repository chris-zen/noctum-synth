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
    fn select(mask: WideF32, if_true: Self, if_false: Self) -> Self {
        mask.blend(if_true, if_false)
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
}

#[cfg(test)]
mod tests {
    use crate::math::{
        WideF32,
        vector::{ArrayReg, FloatRegister, Register, Vectorised},
    };

    const LEN: usize = 16;
    const REGISTERS: usize = LEN / WideF32::LANES;

    type Wide = Vectorised<WideF32, REGISTERS>;
    type Reference = Vectorised<ArrayReg<f32, { WideF32::LANES }>, REGISTERS>;

    #[test]
    fn the_target_register_gives_the_requested_logical_length() {
        assert_eq!(LEN % WideF32::LANES, 0);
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
        assert_eq!(v.reduce_add(), 136.0);
    }

    #[test]
    fn map_registers_applies_register_methods() {
        let v = Wide::from_fn(|i| i as f32 - 7.5);
        let mapped = v.map_registers(WideF32::abs);
        for i in 0..LEN {
            assert_eq!(mapped.lane(i), (i as f32 - 7.5).abs());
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
