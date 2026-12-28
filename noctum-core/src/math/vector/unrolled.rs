/// `core::array::from_fn` with a body that is always laid out straight, one call
/// after another.
///
/// `core::array::from_fn` is a loop with a drop guard; when the body is large (a
/// whole filter step per register, say) the compiler keeps the loop and calls the
/// body for each element, which costs the iterations and calls that vectorised
/// code is meant to avoid. This version evaluates `f(0)`, `f(1)`, ... in order as
/// separate statements, so every register's work sits in the same basic block and
/// can be scheduled together. Arrays of more than eight elements fall back to
/// `core::array::from_fn`.
#[inline(always)]
pub(crate) fn unrolled<T: Copy, const N: usize>(mut f: impl FnMut(usize) -> T) -> [T; N] {
    if N > 8 {
        return core::array::from_fn(f);
    }
    let mut out = [f(0); N];
    macro_rules! element {
        ($index:expr) => {
            if let Some(slot) = out.get_mut($index) {
                *slot = f($index);
            }
        };
    }
    element!(1);
    element!(2);
    element!(3);
    element!(4);
    element!(5);
    element!(6);
    element!(7);
    out
}

#[cfg(test)]
mod tests {
    use super::unrolled;

    #[test]
    fn evaluates_in_order_for_every_size() {
        fn check<const N: usize>() {
            let mut calls = [usize::MAX; 16];
            let mut count = 0;
            let out: [usize; N] = unrolled(|index| {
                calls[count] = index;
                count += 1;
                index * 3 + 1
            });
            assert_eq!(count, N);
            assert!(calls[..N].iter().copied().eq(0..N));
            assert!(out.iter().copied().eq((0..N).map(|index| index * 3 + 1)));
        }
        check::<1>();
        check::<2>();
        check::<3>();
        check::<4>();
        check::<5>();
        check::<8>();
        check::<9>();
        check::<12>();
    }
}
