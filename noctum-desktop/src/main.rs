//! Noctum, the desktop app: one window for every instrument.
//!
//! This is the one crate that knows all instruments. Each is a library on top of
//! `noctum-desktop-core`, which never sees this crate: [`instrument`] and
//! [`engine`] hold them in enums, for the UI and for the audio thread, and
//! [`app`] is the window around the one that is selected.

mod app;
#[cfg(test)]
mod app_tests;
mod cli;
mod engine;
mod instrument;
mod legacy_names;
mod mcp;
#[cfg(test)]
mod mcp_switch_tests;
#[cfg(test)]
mod mcp_tests;
mod midi;
#[cfg(test)]
mod midi_switch_tests;
#[cfg(test)]
mod midi_tests;
#[cfg(test)]
mod switch_tests;
mod ui;

use std::path::Path;

use noctum_desktop_core::{
    config::{ConfigError, DesktopSettings, SettingsFile, config_root},
    host::HostState,
    render::RenderBridge,
    viewport::main_viewport_builder,
};
use noctum_desktop_hesper::{self as hesper, Hesper};
use noctum_desktop_selkie::{self as selkie, Selkie};
use noctum_desktop_talos::{self as talos, Talos};

use crate::{
    app::{APP_TITLE, App, Audio},
    cli::Args,
    engine::{EngineLinks, RenderOptions, audio_config, start_audio},
    instrument::{InstrumentKind, Instruments},
    midi::{InstrumentInputs, MidiInputs},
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
                "Usage: noctum-desktop [--config <dir>] [midi-port] [audio-output-device] [audio-input-device]"
            );
            std::process::exit(2);
        }
    };
    if let Some(dir) = config_dir {
        noctum_desktop_core::config::override_config_root(dir);
    }

    let root = config_root().ok_or(ConfigError::NoConfigDir);
    let settings = match root.and_then(|root| load_settings(&root)) {
        Ok(settings) => settings,
        Err(err) => {
            eprintln!("Failed to load configuration: {err}");
            std::process::exit(1);
        }
    };

    let desktop = &settings.desktop;
    let mut devices = desktop.audio_config(());
    if let Some(device) = audio_device_arg {
        devices.output_pair = desktop.output_pair_for(Some(&device));
        devices.output_device = Some(device);
    }
    if let Some(device) = audio_input_arg {
        devices.input_pair = desktop.input_pair_for(Some(&device));
        devices.input_device = Some(device);
    }
    let links = EngineLinks::default();
    let render = RenderBridge::new();
    let config = audio_config(&devices, settings.render_options());
    let audio = Audio {
        manager: start_audio(&render, links.clone(), config),
        links,
        render,
        devices,
    };

    let main_viewport = desktop.window.main_viewport;
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("app icon png is valid");
    let native_options = eframe::NativeOptions {
        viewport: main_viewport_builder(main_viewport).with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        native_options,
        Box::new(move |cc| Ok(Box::new(open_app(cc, audio, settings, midi_port)))),
    )
}

/// Opens the app as its settings left it, around audio that plays already.
fn open_app(
    cc: &eframe::CreationContext<'_>,
    audio: Audio,
    settings: Settings,
    midi_port: Option<String>,
) -> App {
    let selected = settings.selected();
    let Settings {
        hesper,
        selkie,
        talos,
        mut desktop,
    } = settings;
    if let Some(port) = midi_port {
        desktop.midi.add_input(port);
    }
    let host = HostState::new(desktop);
    let hesper = Hesper::new(audio.links.hesper.clone(), hesper, &host);
    let selkie = Selkie::new(audio.links.selkie.clone(), selkie, &host);
    let talos = Talos::new(audio.links.talos.clone(), talos, &host);
    let inputs = InstrumentInputs {
        hesper: hesper.midi_input(),
        selkie: selkie.midi_input(),
        talos: talos.midi_input(),
    };
    let mut instrument = Instruments::new(hesper, selkie, talos, selected);
    // Before the output, so that what a synth sends back of the patch is known as
    // an echo.
    let midi_inputs = MidiInputs::open(inputs, &host.desktop.midi, selected);
    instrument.start(&host);
    App::new(cc, instrument, midi_inputs, host, audio)
}

/// The settings files, as they were read.
struct Settings {
    hesper: hesper::Config,
    selkie: selkie::Config,
    talos: talos::Config,
    desktop: SettingsFile<DesktopSettings>,
}

impl Settings {
    /// The instrument that was selected last. One that this build does not have, from a
    /// newer build, stays in the file until the user selects another.
    fn selected(&self) -> InstrumentKind {
        let saved = self.desktop.instrument.as_deref();
        saved
            .and_then(InstrumentKind::with_folder)
            .unwrap_or(InstrumentKind::ALL[0])
    }

    /// The engine to start the audio with.
    fn render_options(&self) -> RenderOptions {
        match self.selected() {
            InstrumentKind::Hesper => RenderOptions::Hesper(self.hesper.engine_options()),
            InstrumentKind::Selkie => RenderOptions::Selkie,
            InstrumentKind::Talos => RenderOptions::Talos,
        }
    }
}

/// Reads the files in the config root `root`. What the app's own does not have
/// yet comes from Hesper's, where older builds had it. Selkie's has such entries
/// too, from when it was an app of its own, and they give way to these.
fn load_settings(root: &Path) -> Result<Settings, ConfigError> {
    legacy_names::migrate(root);
    let hesper = hesper::load_config(root)?;
    let desktop = DesktopSettings::load(root, hesper::app_settings(&hesper))?;
    Ok(Settings {
        selkie: selkie::load_config(root)?,
        talos: talos::load_config(root)?,
        hesper,
        desktop,
    })
}
