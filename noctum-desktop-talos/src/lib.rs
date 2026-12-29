//! Talos in the desktop app.
//!
//! [`Talos`] is the instrument: its live program with library and history, its
//! panel, its pads and its controllers. The app shows it in a window and calls it on
//! the UI thread. [`Renderer`] is its engine from `noctum-talos` on the audio thread,
//! and [`EngineBridge`] the queues between the two. All of it is built on the generic
//! host in `noctum-desktop-core`.
//!
//! The order at the start: [`load_config`], the audio with a [`Renderer`] from the
//! bridge, [`Talos::new`], the app's MIDI inputs with a receiver from
//! [`Talos::midi_input`] for each, and [`Talos::start`].

mod audio_render;
mod config;
mod engine;
mod instrument;
pub mod mcp;
mod midi;
mod output;
mod patch_format;
mod patch_player;
mod patch_store;
#[cfg(test)]
mod test_engine;
#[cfg(feature = "test-support")]
mod test_support;
mod ui;

pub use audio_render::Renderer;
pub use config::{Config, TalosConfig, load as load_config};
pub use engine::{EngineAudio, EngineBridge};
pub use instrument::Talos;
pub use midi::{MidiInput, MidiReceiver};
pub use output::Wanted;
