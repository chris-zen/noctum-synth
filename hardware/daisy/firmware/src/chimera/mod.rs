//! The Chimera firmware's own parts: [Chimera](synth_chimera) from USB MIDI to
//! the codec and USB audio.
//!
//! ```text
//! USB MIDI -> midi -> queue::EventQueue -> player::Player -> audio -> codec
//!  (P2)         |                              (P1) |         \-> USB audio
//!               \------> program::Programs <--------/
//!                               |
//!                         storage::task (thread) -> QSPI flash
//! ```
//!
//! It shares with the Rev2 firmware what is tied to no instrument: the USB
//! device, the USB audio ring, the status LED, the stack mark and the start-up.
//! It runs from RAM. In the QSPI flash, where the owner's Rev2 image and programs
//! are, it only has the region of [`storage`], and it writes there only when it is
//! built with the feature `chimera-storage-write`.

#[cfg(target_arch = "arm")]
pub mod audio;
pub mod clock;
pub mod meter;
pub mod midi;
pub mod player;
pub mod program;
pub mod queue;
#[cfg(all(target_arch = "arm", feature = "chimera-self-test"))]
pub mod self_test;
pub mod sequences;
pub mod storage;
