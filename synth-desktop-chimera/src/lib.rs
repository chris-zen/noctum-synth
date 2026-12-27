//! Chimera in the desktop app.
//!
//! [`Chimera`] is the instrument: its live patch with library and history, its
//! panel and its controllers. The app shows it in a window and calls it on the UI
//! thread. [`Renderer`] is its engine from `synth-chimera` on the audio thread, and
//! [`EngineBridge`] the queues between the two. All of it is built on the generic
//! host in `synth-desktop-core`.
//!
//! The order at the start: [`load_config`], the audio with a [`Renderer`] from the
//! bridge, [`Chimera::new`], the app's MIDI inputs with a receiver from
//! [`Chimera::midi_input`] for each, and [`Chimera::start`].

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
pub use config::{ChimeraConfig, Config, load as load_config};
pub use engine::{EngineAudio, EngineBridge};
pub use instrument::Chimera;
pub use midi::{MidiInput, MidiReceiver};
pub use output::Wanted;
