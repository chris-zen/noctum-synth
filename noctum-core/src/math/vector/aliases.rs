use crate::math::{
    WideF32,
    vector::{ArrayReg, Register, RowsOf, Vectorised},
};

/// `f32` register of this build: `WideF32`, so its width and backend follow the
/// `wide-1`, `wide-4`, `wide-8` and `fast-math` features.
pub type F32Reg = WideF32;

/// Per-element scalar state next to a `Vectorised<F32Reg, N>`.
pub type F32Rows<T, const N: usize> = RowsOf<T, { <F32Reg as Register>::LANES }, N>;

/// `i16` register of this build. Portable for now; a target with `i16` SIMD
/// support changes only this alias.
pub type I16Reg = ArrayReg<i16, 2>;

/// 16 logical `f32` elements: 16, 8, 4 or 2 registers for 1, 2, 4 or 8 lanes.
/// Three lanes do not divide 16.
#[cfg(not(feature = "wide-3"))]
pub type F32x16 = Vectorised<F32Reg, { regs_for(16, <F32Reg as Register>::LANES) }>;

/// 16 logical `i16` elements.
pub type I16x16 = Vectorised<I16Reg, { regs_for(16, <I16Reg as Register>::LANES) }>;

// Evaluated when the crate is built, so a target whose register width cannot
// hold an alias fails here rather than at some later use.
#[cfg(not(feature = "wide-3"))]
const _: () = assert!(F32x16::LEN == 16);
const _: () = assert!(I16x16::LEN == 16);

/// Number of registers of `lanes` lanes that hold `logical` elements.
///
/// Used to derive the register count of a target alias, evaluated at compile
/// time. A logical length that is not a whole number of registers, or a register
/// with no lanes, is a compile error:
///
/// ```
/// use noctum_core::math::vector::{ArrayReg, Vectorised, regs_for};
///
/// type Sixteen = Vectorised<ArrayReg<f32, 4>, { regs_for(16, 4) }>;
/// assert_eq!(Sixteen::REGISTERS, 4);
/// assert_eq!(Sixteen::LEN, 16);
/// ```
///
/// ```compile_fail,E0080
/// use noctum_core::math::vector::{ArrayReg, Vectorised, regs_for};
///
/// // 6 elements do not fill whole 4-lane registers.
/// type Bad = Vectorised<ArrayReg<f32, 4>, { regs_for(6, 4) }>;
/// const _: usize = Bad::LEN;
/// ```
///
/// ```compile_fail,E0080
/// use noctum_core::math::vector::{ArrayReg, Vectorised, regs_for};
///
/// type Bad = Vectorised<ArrayReg<f32, 4>, { regs_for(16, 0) }>;
/// const _: usize = Bad::LEN;
/// ```
pub const fn regs_for(logical: usize, lanes: usize) -> usize {
    assert!(lanes > 0, "a register needs at least one lane");
    assert!(
        logical.is_multiple_of(lanes),
        "the logical vector length is not a multiple of the register width"
    );
    logical / lanes
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "wide-3"))]
    use crate::math::vector::F32x16;
    use crate::{
        BLOCK_REGISTERS, VOICE_COUNT, VOICE_PACKS,
        math::{
            WideF32,
            vector::{ArrayReg, F32Reg, I16Reg, I16x16, Register, Vectorised, aliases::regs_for},
        },
    };

    #[test]
    fn regs_for_divides_the_logical_length_by_the_register_width() {
        assert_eq!(regs_for(16, 1), 16);
        assert_eq!(regs_for(16, 2), 8);
        assert_eq!(regs_for(16, 4), 4);
        assert_eq!(regs_for(16, 8), 2);
        assert_eq!(regs_for(16, 16), 1);
        assert_eq!(regs_for(0, 4), 0);
    }

    #[test]
    #[should_panic(expected = "not a multiple")]
    fn regs_for_rejects_a_partial_register() {
        regs_for(6, 4);
    }

    #[test]
    #[should_panic(expected = "at least one lane")]
    fn regs_for_rejects_a_register_without_lanes() {
        regs_for(16, 0);
    }

    #[cfg(not(feature = "wide-3"))]
    #[test]
    fn aliases_hold_the_requested_number_of_elements() {
        assert_eq!(F32x16::LEN, 16);
        assert_eq!(I16x16::LEN, 16);
        assert_eq!(F32x16::REGISTERS * F32Reg::LANES, 16);
        assert_eq!(I16x16::REGISTERS * <I16Reg as Register>::LANES, 16);
    }

    #[cfg(not(feature = "wide-3"))]
    #[test]
    fn f32_alias_follows_the_compiled_simd_width() {
        assert_eq!(<F32Reg as Register>::LANES, WideF32::LANES);
        assert_eq!(F32x16::REGISTERS, 16 / WideF32::LANES);
        assert_eq!(size_of::<F32x16>(), 16 * size_of::<f32>());
    }

    #[test]
    fn f32_alias_register_count_is_the_voice_pool_register_count() {
        assert_eq!(VOICE_COUNT, VOICE_PACKS * WideF32::LANES * BLOCK_REGISTERS);
    }

    #[cfg(not(feature = "wide-3"))]
    #[test]
    fn aliases_behave_like_vectorised_values() {
        let f = F32x16::from_fn(|i| i as f32);
        assert_eq!(f.lane(15), 15.0);
        let i = I16x16::from_fn(|i| i as i16);
        assert_eq!(i.reduce_add(), 120);
        assert_eq!(
            size_of::<Vectorised<ArrayReg<i16, 2>, 8>>(),
            size_of::<I16x16>()
        );
    }
}
