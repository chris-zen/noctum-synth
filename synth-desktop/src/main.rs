//! Noctum, the desktop app: one window for every instrument.
//!
//! This is the one crate that knows all instruments. Each is a library on top of
//! `synth-desktop-core`, which never sees this crate: [`instrument`] and
//! [`engine`] hold them in enums, for the UI and for the audio thread, and
//! [`app`] is the window around the one that is selected.

mod app;
mod cli;
mod engine;
mod instrument;
mod ui;

use synth_desktop_core::{
    config::{ConfigError, DesktopSettings, SettingsFile},
    host::HostState,
    render::RenderBridge,
    viewport::main_viewport_builder,
};
use synth_desktop_prophet_rev2::{self as rev2, Rev2};

use crate::{
    app::{APP_TITLE, App},
    cli::Args,
    engine::{EngineLinks, RenderOptions, start_audio},
    instrument::Instrument,
};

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
                "Usage: synth-desktop [--config <dir>] [midi-port] [audio-output-device] [audio-input-device]"
            );
            std::process::exit(2);
        }
    };
    if let Some(dir) = config_dir {
        synth_desktop_core::config::override_config_root(dir);
    }

    let (rev2_config, desktop) = match load_settings() {
        Ok(settings) => settings,
        Err(err) => {
            eprintln!("Failed to load configuration: {err}");
            std::process::exit(1);
        }
    };

    let mut audio_config = desktop.audio_config(RenderOptions::Rev2(rev2_config.engine_options()));
    if let Some(device) = audio_device_arg {
        audio_config.output_pair = desktop.output_pair_for(Some(&device));
        audio_config.output_device = Some(device);
    }
    if let Some(device) = audio_input_arg {
        audio_config.input_pair = desktop.input_pair_for(Some(&device));
        audio_config.input_device = Some(device);
    }
    let links = EngineLinks::default();
    let render = RenderBridge::new();
    let audio_manager = start_audio(&render, links.clone(), audio_config);

    let window = rev2_config.window_settings();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("app icon png is valid");
    let native_options = eframe::NativeOptions {
        viewport: main_viewport_builder(window.main_viewport).with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        native_options,
        Box::new(move |cc| {
            let mut host = HostState::new(desktop, audio_manager.applied());
            host.tab = window.tab;
            host.monitor = window.monitor;
            let rev2 = Rev2::new(&cc.egui_ctx, links.rev2, rev2_config, midi_port, &host);
            Ok(Box::new(App::new(
                cc,
                Instrument::Rev2(rev2),
                host,
                audio_manager,
                render,
                window,
            )))
        }),
    )
}

fn load_settings() -> Result<(rev2::Config, SettingsFile<DesktopSettings>), ConfigError> {
    Ok((rev2::load_config()?, DesktopSettings::load()?))
}
