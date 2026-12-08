//! Prophet '08 program import.
//!
//! This is not an instrument. It reads a Prophet '08 program dump and turns
//! it into a [`crate::prophet_rev2`] patch, which the Rev2 engine plays:
//! Sequential documents Prophet '08 programs as compatible with the Rev2.
//!
//! The decoder names Rev2 parameters and modulation sources and destinations
//! throughout, and uses the Prophet unit conversions in
//! [`crate::prophet_rev2::units`], so this module depends on `prophet_rev2`:
//!
//! ```text
//! prophet_08  ──uses──►  prophet_rev2  ──uses──►  generic parts
//! ```
//!
//! It has a module of its own, named after the instrument whose format it
//! reads, so that the format has one home and a Prophet '08 voice, should one
//! be built, has a place to go. Only [`midi`] exists today.

pub mod midi;
