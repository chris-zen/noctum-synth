//! Prophet Rev2 desktop application: real-time audio, MIDI, and egui UI.
//!
//! The Rev2 engine from `synth-prophet` runs on the audio thread, on top of the
//! generic host in `synth-desktop-core`. This crate supplies what is specific
//! to the Rev2: the renderer, MIDI handling, the panels and the MCP tools.

mod audio_render;
mod config;
mod engine;
mod library_migration;
mod mcp;
mod midi;
mod patch_format;
mod patch_player;
mod patch_store;
mod render_threads;
mod ui;

use synth_desktop_core::{cli::Args, config::DesktopSettings, render::RenderBridge};

use crate::{audio_render::start_audio, engine::create_synth_engine_bridge, ui::app::APP_TITLE};

fn main() -> eframe::Result {
    let Args {
        config_dir,
        midi_port,
        audio_output_device: audio_device_arg,
        audio_input_device: audio_input_arg,
    } = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("{err}");
            eprintln!(
                "Usage: synth-desktop-prophet-rev2 [--config <dir>] [midi-port] [audio-output-device] [audio-input-device]"
            );
            std::process::exit(2);
        }
    };
    if let Some(dir) = config_dir {
        synth_desktop_core::config::override_config_root(dir);
    }

    let (engine_audio, engine_bridge) = create_synth_engine_bridge(synth_core::VOICE_COUNT);
    let render_bridge = RenderBridge::new();

    let config = match config::load() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("Failed to load configuration: {err}");
            std::process::exit(1);
        }
    };
    let desktop = match DesktopSettings::load() {
        Ok(desktop) => desktop,
        Err(err) => {
            eprintln!("Failed to load configuration: {err}");
            std::process::exit(1);
        }
    };

    let mut audio_config = desktop.audio_config(config.settings.engine_options(config.filter_type));
    if let Some(device) = audio_device_arg {
        audio_config.output_pair = desktop.output_pair_for(Some(&device));
        audio_config.output_device = Some(device);
    }
    if let Some(device) = audio_input_arg {
        audio_config.input_pair = desktop.input_pair_for(Some(&device));
        audio_config.input_device = Some(device);
    }
    let audio_manager = start_audio(
        &render_bridge,
        engine_bridge.clone(),
        engine_audio,
        audio_config,
    );

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("app icon png is valid");

    let native_options = eframe::NativeOptions {
        viewport: synth_desktop_core::viewport::main_viewport_builder(config.main_viewport)
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ui::app::App::new(
                cc,
                engine_bridge,
                render_bridge,
                audio_manager,
                midi_port,
                config,
                desktop,
            )))
        }),
    )
}
