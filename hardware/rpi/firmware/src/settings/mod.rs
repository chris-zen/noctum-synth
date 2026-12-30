//! What the Noctum Mini lets its player change from the front panel: the audio
//! output, the MIDI input and channel, the network, and power.
//!
//! The panel crate draws the pages ([`pages`]); this module says what they
//! hold and does what they ask. Choices that last are kept in a small file
//! ([`store`]) that the next start reads.

pub mod host;
pub mod midi;
pub mod mini;
pub mod network;
pub mod pages;
pub mod store;

pub use mini::Mini;

/// The settings are process-wide, as the audio and MIDI threads read them: the
/// tests that change them take turns.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
