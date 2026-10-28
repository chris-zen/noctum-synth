use core::ops::{Index, IndexMut};

/// Per-element scalar state next to a [`Vectorised`](super::Vectorised): `N`
/// rows of `L` values, indexed by element like the vector itself (element `i`
/// is lane `i % L` of row `i / L`).
///
/// State that is too awkward for a register (tables, flags, counters, random
/// generators) lives here. `L` is the number of lanes of the vector's register,
/// written out because `N * L` cannot be an array length on stable Rust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowsOf<T, const L: usize, const N: usize>([[T; L]; N]);

impl<T, const L: usize, const N: usize> RowsOf<T, L, N> {
    /// Number of elements, `N * L`.
    pub const LEN: usize = {
        assert!(N > 0 && L > 0, "a vector needs at least one element");
        N * L
    };

    /// Builds the rows from a function of the element index.
    pub fn from_fn(mut f: impl FnMut(usize) -> T) -> Self {
        let _ = Self::LEN;
        Self(core::array::from_fn(|row| {
            core::array::from_fn(|lane| f(row * L + lane))
        }))
    }

    /// The elements in order.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.iter().flatten()
    }

    /// The elements in order, mutably.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.iter_mut().flatten()
    }
}

impl<T: Copy, const L: usize, const N: usize> RowsOf<T, L, N> {
    /// Every element set to `value`.
    pub fn splat(value: T) -> Self {
        let _ = Self::LEN;
        Self([[value; L]; N])
    }
}

impl<T, const L: usize, const N: usize> Index<usize> for RowsOf<T, L, N> {
    type Output = T;

    #[inline]
    fn index(&self, element: usize) -> &T {
        // Not `%`: clippy rejects a modulo by a constant that is 1 in some builds.
        let row = element / L;
        &self.0[row][element - row * L]
    }
}

impl<T, const L: usize, const N: usize> IndexMut<usize> for RowsOf<T, L, N> {
    #[inline]
    fn index_mut(&mut self, element: usize) -> &mut T {
        let row = element / L;
        &mut self.0[row][element - row * L]
    }
}

#[cfg(test)]
mod tests {
    use super::RowsOf;
    use crate::math::vector::{ArrayReg, Vectorised};

    macro_rules! at_every_shape {
        ($check:ident) => {
            $check::<1, 1>();
            $check::<1, 4>();
            $check::<2, 4>();
            $check::<3, 8>();
            $check::<5, 1>();
        };
    }

    #[test]
    fn elements_follow_the_order_of_a_vector() {
        at_every_shape!(check_order);
    }

    fn check_order<const N: usize, const L: usize>() {
        type Rows<const N: usize, const L: usize> = RowsOf<usize, L, N>;
        assert_eq!(Rows::<N, L>::LEN, N * L);
        let rows = Rows::<N, L>::from_fn(|element| element * 3);
        let vector = Vectorised::<ArrayReg<f32, L>, N>::from_fn(|element| (element * 3) as f32);
        for element in 0..Rows::<N, L>::LEN {
            assert_eq!(rows[element], element * 3);
            assert_eq!(rows[element] as f32, vector.lane(element));
        }
        assert!(
            rows.iter()
                .copied()
                .eq((0..N * L).map(|element| element * 3))
        );
    }

    #[test]
    fn writes_reach_one_element_only() {
        at_every_shape!(check_writes);
    }

    fn check_writes<const N: usize, const L: usize>() {
        let mut rows = RowsOf::<u8, L, N>::splat(0);
        let last = N * L - 1;
        rows[last] = 7;
        assert_eq!(rows.iter().filter(|value| **value != 0).count(), 1);
        assert_eq!(rows[last], 7);
        for value in rows.iter_mut() {
            *value += 1;
        }
        assert_eq!(rows[0], if last == 0 { 8 } else { 1 });
        assert_eq!(rows[last], 8);
    }

    #[test]
    #[should_panic]
    fn an_element_past_the_end_panics() {
        let rows = RowsOf::<u8, 4, 2>::splat(0);
        let _ = rows[8];
    }
}
