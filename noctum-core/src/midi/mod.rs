//! MIDI channels and a MIDI clock follower, shared by every instrument.

pub mod channel;
pub mod clock;

pub use channel::{ChannelSet, MidiChannel};
