//! Draws Talos's pages without a window and compares what was painted with the
//! records in `layout_records/`, by [`noctum_desktop_core::layout_record`].
//!
//! After an intended change, rewrite the records and review their diff:
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p noctum-desktop-talos layout_record
//! ```

use std::path::Path;

use eframe::egui;
use tempfile::TempDir;

use noctum_desktop_core::{
    config::{DesktopSettings, SettingsFile},
    host::HostState,
    layout_record::{self, Screen},
};
use noctum_talos::FACTORY_KITS;

use crate::{config, engine::EngineBridge, instrument::Talos};

/// Of the page, without the bars of the app around it: tall enough for all of it.
const SOUND_HEIGHT: f32 = 700.0;
const SEQUENCER_HEIGHT: f32 = 700.0;
const SETTINGS_HEIGHT: f32 = 160.0;
const RECORDS_DIR: &str = "src/ui/layout_records";

#[test]
fn the_sound_of_the_default_kit_matches() {
    check("sound-default", SOUND_HEIGHT, |screen| {
        let mut page = Page::new();
        screen.settle(|ui| page.draw(ui, |talos, ui, host| talos.sound_tab(ui, host)));
    });
}

/// With the drums' own rows and one that moves a parameter.
#[test]
fn the_pattern_of_a_factory_kit_matches() {
    check("sequencer-factory", SEQUENCER_HEIGHT, |screen| {
        let mut page = Page::new();
        page.talos.set_patch(FACTORY_KITS[0].program());
        screen.settle(|ui| page.draw(ui, |talos, ui, host| talos.sequencer_tab(ui, host)));
    });
}

#[test]
fn the_settings_match() {
    check("settings", SETTINGS_HEIGHT, |screen| {
        let mut page = Page::new();
        screen.settle(|ui| page.draw(ui, |talos, ui, _| talos.settings_tab(ui)));
    });
}

struct Page {
    talos: Talos,
    host: HostState,
    _dir: TempDir,
}

impl Page {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let desktop =
            SettingsFile::new(dir.path().join("desktop.json"), DesktopSettings::default());
        let host = HostState::new(desktop);
        let config = config::load(dir.path()).unwrap();
        Self {
            talos: Talos::new(EngineBridge::new(), config, &host),
            host,
            _dir: dir,
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui, tab: impl Fn(&mut Talos, &mut egui::Ui, &HostState)) {
        egui::CentralPanel::default().show_inside(ui, |ui| tab(&mut self.talos, ui, &self.host));
    }
}

fn check(case: &str, height: f32, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, height, draw);
}
