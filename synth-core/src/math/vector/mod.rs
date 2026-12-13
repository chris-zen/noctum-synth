//! Logical vectors of a fixed number of scalars, independent of SIMD width.
//!
//! [`Vectorised`] holds `N` registers of a [`Register`] type, so the number of
//! logical elements (`N * R::LANES`) is decided by the type alias a target
//! chooses, not by the width of the SIMD register underneath. See
//! `plans/vectorisation/README.md` for the design and the integration roadmap.

mod aliases;
mod array_reg;
mod register;
mod rows_of;
mod unrolled;
mod vectorised;
mod wide_f32;

#[cfg(not(feature = "wide-3"))]
pub use aliases::F32x16;
pub use aliases::{F32Reg, F32Rows, I16Reg, I16x16, regs_for};
pub use array_reg::ArrayReg;
pub use register::{FloatRegister, IntRegister, Register};
pub use rows_of::RowsOf;
pub(crate) use unrolled::unrolled;
pub use vectorised::{VMask, Vectorised};
