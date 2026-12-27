//! Draws the bars of the app without a window and compares what was painted with
//! the records in `layout_records/`, by [`synth_desktop_core::layout_record`].
//! The instruments record their pages themselves.
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p synth-desktop layout_record
//! ```

use std::path::{Path, PathBuf};

use eframe::egui;

use synth_desktop_core::{
    audio::AppliedAudioConfig,
    computer_keyboard::ComputerKeyboard,
    config::{DesktopSettings, SettingsFile},
    host::{EngineStatus, HostState},
    layout_record::{self, Screen},
    render::{AudioMetrics, Monitor},
};

use crate::ui::{
    status_bar::status_bar,
    top_bar::{command_row, tab_bar},
};

const RECORDS_DIR: &str = "src/ui/layout_records";
const HEIGHT: f32 = 200.0;

#[test]
fn bars_of_a_new_install_match() {
    check("bars-default", |screen| {
        let mut bars = Bars::new();
        screen.settle(|ui| bars.show(ui));
    });
}

#[test]
fn bars_in_use_match() {
    check("bars-in-use", |screen| {
        let mut bars = Bars::new();
        bars.host.master_volume = 0.4;
        bars.host.monitor = Monitor::Both;
        bars.keyboard = ComputerKeyboard::new(true);
        screen.settle(|ui| bars.show(ui));
    });
}

fn check(case: &str, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, HEIGHT, draw);
}

struct Bars {
    host: HostState,
    analysis_open: bool,
    keyboard: ComputerKeyboard,
}

impl Bars {
    fn new() -> Self {
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        Self {
            host: HostState::new(desktop, AppliedAudioConfig::default()),
            analysis_open: false,
            keyboard: ComputerKeyboard::new(false),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        tab_bar(ui, &mut self.host.tab);
        let status = EngineStatus {
            active_voices: 3,
            total_voices: 16,
            sequencing: false,
        };
        status_bar(ui, status, Some(metrics()));
        egui::CentralPanel::default().show_inside(ui, |ui| {
            command_row(
                ui,
                &mut self.host,
                &mut self.analysis_open,
                &mut self.keyboard,
            );
        });
    }
}

fn metrics() -> AudioMetrics {
    AudioMetrics {
        callback_avg_ms: 1.25,
        callback_max_ms: 2.5,
        render_avg_ms: 1.0,
        render_max_ms: 2.0,
        deadline_ms: 5.33,
        overruns: 1,
        render_overruns: 2,
        callbacks: 1000,
    }
}
