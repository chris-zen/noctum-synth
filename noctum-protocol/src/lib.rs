//! The preset format of the Noctum synths.
//!
//! A program is a short prefix and a sequence of records, each a small Protocol
//! Buffers message, so that a reader never holds more than one. [`format`] has
//! the records and [`pattern`] puts patterns into them. An instrument's crate
//! supplies its sound, the rest is the same for all.

#![no_std]

#[cfg(feature = "host")]
extern crate std;

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod format;
#[cfg(feature = "json")]
pub mod json;
#[cfg(feature = "link")]
pub mod link;
pub mod pattern;
