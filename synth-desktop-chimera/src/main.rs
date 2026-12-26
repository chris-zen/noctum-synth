//! Chimera desktop application: real-time audio, MIDI, and egui UI.
//!
//! The engine of `synth-chimera` runs on the audio thread, on top of the
//! generic host in `synth-desktop-core`.

mod audio_render;
mod config;
mod engine;
mod mcp;
mod midi;
mod patches;
mod ui;

use synth_desktop_core::{cli::Args, config::DesktopSettings, viewport::main_viewport_builder};

use crate::{
    audio_render::{audio_config, start_audio},
    engine::create_engine_bridge,
    ui::app::App,
};

const APP_TITLE: &str = "Noctum Chimera";
const DEFAULT_WINDOW_SIZE: [f32; 2] = [900.0, 700.0];

fn main() -> eframe::Result {
    let Args {
        config_dir,
        midi_port,
        audio_output_device,
        audio_input_device: _,
    } = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("{err}");
            eprintln!(
                "Usage: synth-desktop-chimera [--config <dir>] [midi-port] [audio-output-device]"
            );
            std::process::exit(2);
        }
    };
    if let Some(dir) = config_dir {
        synth_desktop_core::config::override_config_root(dir);
    }

    let (config, desktop) = match (config::load(), DesktopSettings::load()) {
        (Ok(config), Ok(desktop)) => (config, desktop),
        (Err(err), _) | (_, Err(err)) => {
            eprintln!("Failed to load configuration: {err}");
            std::process::exit(1);
        }
    };

    let mut audio_config = audio_config(&desktop);
    if let Some(device) = audio_output_device {
        audio_config.output_pair = desktop.output_pair_for(Some(&device));
        audio_config.output_device = Some(device);
    }
    let (engine_audio, bridge) = create_engine_bridge();
    let audio_manager = start_audio(bridge.clone(), engine_audio, audio_config);

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("app icon png is valid");
    let mut viewport = main_viewport_builder(config.main_viewport).with_icon(icon);
    if config.main_viewport.is_none() {
        viewport = viewport
            .with_maximized(false)
            .with_inner_size(DEFAULT_WINDOW_SIZE);
    }

    eframe::run_native(
        APP_TITLE,
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            Ok(Box::new(App::new(
                cc,
                bridge,
                audio_manager,
                midi_port,
                config,
                desktop,
            )))
        }),
    )
}
