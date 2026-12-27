//! Desktop host shared by every instrument app.
//!
//! This crate never names an instrument. It opens audio devices and MIDI
//! ports, draws the analysis views, handles the windows and the config
//! folder, keeps the live patch with its library and history
//! ([`patches`]), plays notes from the computer keyboard, draws
//! the knobs, icons and module frames of a panel, names their colours ([`theme`]),
//! and carries the MCP transport. An instrument app depends on it
//! and supplies what is specific to the instrument: a render closure for the
//! audio thread ([`audio::AudioManager::start`]), a handler for each MIDI
//! input port ([`midi::MidiInputPorts`]), its patch format and player
//! ([`patches`]), its own buttons of the patch bar, its panels, and its MCP
//! tools.

pub mod analysis;
pub mod audio;
mod audio_workgroup;
pub mod cli;
pub mod computer_keyboard;
pub mod config;
pub mod icons;
pub mod layout;
pub mod library;
pub mod mcp;
pub mod midi;
pub mod note_name;
pub mod patches;
pub mod theme;
pub mod viewport;
pub mod widgets;
