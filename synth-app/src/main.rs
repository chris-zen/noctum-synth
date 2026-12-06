//! Desktop synthesizer application: real-time audio, MIDI, and egui UI.

mod audio;
mod config;
mod engine;
mod midi;
mod patch_store;
mod ui;

use crate::{audio::AudioManager, engine::create_synth_engine_bridge, ui::app::APP_TITLE};

fn main() -> eframe::Result {
    let (engine_audio, engine_bridge) = create_synth_engine_bridge(synth_core::VOICE_COUNT);

    let mut args = std::env::args().skip(1);
    let midi_port = args.next().filter(|arg| !arg.is_empty());
    let audio_device_arg = args.next().filter(|arg| !arg.is_empty());
    let audio_input_arg = args.next().filter(|arg| !arg.is_empty());

    let config = match config::Config::try_new() {
        Ok(config) => config,
        Err(err) => {
            eprintln!("Failed to load configuration: {err}");
            std::process::exit(1);
        }
    };

    let mut audio_config = config.settings.audio_config(config.filter_type);
    if let Some(device) = audio_device_arg {
        audio_config.output_pair = config.settings.output_pair_for(Some(&device));
        audio_config.output_device = Some(device);
    }
    if let Some(device) = audio_input_arg {
        audio_config.input_pair = config.settings.input_pair_for(Some(&device));
        audio_config.input_device = Some(device);
    }
    let audio_manager = AudioManager::start(engine_bridge.clone(), engine_audio, audio_config);

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("app icon png is valid");

    let native_options = eframe::NativeOptions {
        viewport: ui::viewport::main_viewport_builder(config.main_viewport).with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(ui::app::App::new(
                cc,
                engine_bridge,
                audio_manager,
                midi_port,
                config,
            )))
        }),
    )
}
