//! Hesper in the desktop app.
//!
//! [`Hesper`] is the instrument: its live patch with library and history, its
//! panels, its MIDI output, its answers to MCP clients and its settings. The app shows it in a
//! window and calls it on the UI thread. [`Renderer`] is its engine from
//! `noctum-hesper` on the audio thread, and [`SynthEngineBridge`] the queues
//! between the two. All of it is built on the generic host in
//! `noctum-desktop-core`.
//!
//! The order at the start: [`load_config`], then the app's settings, with what
//! older builds had of them here ([`app_settings`]), the audio with a [`Renderer`]
//! from the bridge and [`HesperConfig::engine_options`], then [`Rev2::new`], the
//! app's MIDI inputs with a receiver from [`Rev2::midi_input`] for each, and
//! [`Rev2::start`], which connects the MIDI output and plays the patch as it was
//! left.

mod audio_render;
mod config;
mod engine;
mod instrument;
mod library_migration;
pub mod mcp;
mod midi;
mod patch_format;
mod patch_player;
mod patch_store;
use noctum_desktop_core::render_threads;
#[cfg(feature = "test-support")]
mod test_support;
mod ui;

pub use audio_render::{EngineOptions, Renderer};
pub use config::{Config, HesperConfig, app_settings, load as load_config};
pub use engine::{SynthEngineAudio, SynthEngineBridge};
pub use instrument::Hesper;
pub use midi::{MidiInput, MidiReceiver};
pub use ui::analysis::AnalysisViews;
