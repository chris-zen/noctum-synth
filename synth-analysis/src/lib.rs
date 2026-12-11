//! Audio analysis for the host: measurements that stand in for listening.
//!
//! This crate knows nothing about a user interface, a protocol or an
//! instrument. It takes samples and returns typed values; callers decide how to
//! name and present them.

pub mod audio;
pub mod compare;
pub mod error;
pub mod features;
pub mod image;
pub mod load;
pub mod onset;
pub mod pitch;
pub mod preview;
pub mod resample;
pub mod separate;
pub mod spectrum;
pub mod stats;
pub mod stft;
pub mod tempo;
pub mod time;
pub mod transcribe;
