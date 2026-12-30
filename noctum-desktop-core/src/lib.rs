//! Desktop host shared by every instrument app.
//!
//! This crate never names an instrument. It opens audio devices and MIDI
//! ports, draws the analysis views, handles the windows and the config
//! folder, draws the settings of the app ([`settings`]), keeps the live patch
//! with its library and history ([`patches`]), draws the pattern sequencer's
//! views ([`sequencer`]), plays notes from the computer keyboard, draws
//! the knobs, icons and module frames of a panel, names their colours ([`theme`]),
//! and carries the MCP transport. An instrument depends on it
//! and supplies what is specific to the instrument: a renderer for the
//! audio thread ([`render::Render`]), a receiver for each MIDI
//! input port ([`midi::InputReceiver`]), its patch format and player
//! ([`patches`]), its own buttons of the patch bar, its patterns and what plays
//! them ([`sequencer::SequencerHost`]), its panels, and its MCP tools.

#[cfg(feature = "test-support")]
pub mod allocations;
pub mod analysis;
pub mod audio;
mod audio_workgroup;
pub mod computer_keyboard;
pub mod config;
pub mod device;
pub mod device_settings;
pub mod front_panel;
pub mod host;
pub mod icons;
pub mod layout;
#[cfg(feature = "test-support")]
pub mod layout_record;
pub mod library;
pub mod mcp;
pub mod midi;
pub mod midi_learn;
pub mod note_name;
pub mod patches;
pub mod queue;
pub mod render;
pub mod render_threads;
pub mod sequencer;
pub mod settings;
pub mod theme;
pub mod viewport;
pub mod widgets;
