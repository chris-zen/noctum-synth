//! Draws Chimera's pages without a window and compares what was painted with the
//! records in `layout_records/`, by [`synth_desktop_core::layout_record`].
//!
//! After an intended change, rewrite the records and review their diff:
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p synth-desktop-chimera layout_record
//! ```

use std::path::Path;

use eframe::egui;
use tempfile::TempDir;

use synth_chimera::{ExciterEngine, Multi, ParamId, Patch, ResonatorEngine};
use synth_desktop_core::{
    config::{DesktopSettings, SettingsFile},
    host::HostState,
    layout_record::{self, Screen},
};

use crate::{config, engine::EngineBridge, instrument::Chimera};

/// Of the page, without the bars of the app around it: tall enough for all of it.
const SOUND_HEIGHT: f32 = 1100.0;
const SETTINGS_HEIGHT: f32 = 100.0;
const RECORDS_DIR: &str = "src/ui/layout_records";

#[test]
fn the_sound_of_the_default_patch_matches() {
    check("sound-default", SOUND_HEIGHT, |screen| {
        let mut page = Page::new();
        screen.settle(|ui| page.sound(ui));
    });
}

/// The engines with the most settings, a synced LFO and delay, a route in use and
/// the history.
#[test]
fn the_sound_with_the_most_settings_matches() {
    check("sound-full", SOUND_HEIGHT, |screen| {
        let mut patch = Patch::default();
        patch.exciter.engine = ExciterEngine::Fm;
        patch.resonator.engine = ResonatorEngine::Filter;
        patch.set_param(ParamId::LfoClockSync, 1.0);
        patch.set_param(ParamId::DelaySync, 2.0);
        patch.set_param(ParamId::Mod1Source, 1.0);
        patch.set_param(ParamId::Mod1Destination, 3.0);
        patch.set_param(ParamId::Mod1Amount, 0.4);
        patch.arp.enabled = true;
        let mut page = Page::new();
        page.chimera.set_patch(patch);
        screen.settle(|ui| page.sound(ui));
        screen.click("History", |ui| page.sound(ui));
        screen.settle(|ui| page.sound(ui));
    });
}

/// Four layers with a split, a channel and another one edited.
#[test]
fn the_sound_with_four_layers_matches() {
    check("sound-layers", SOUND_HEIGHT, |screen| {
        let mut multi = Multi::default();
        multi.set_count(4);
        multi.layer_mut(0).zone.high = 47;
        multi.layer_mut(1).zone.low = 48;
        multi.layer_mut(2).zone.channel = 10;
        multi.layer_mut(3).zone.transpose = -12;
        let mut page = Page::new();
        page.chimera.set_patch(multi);
        page.chimera.select_layer(1);
        screen.settle(|ui| page.sound(ui));
    });
}

#[test]
fn the_settings_match() {
    check("settings", SETTINGS_HEIGHT, |screen| {
        let mut page = Page::new();
        screen.settle(|ui| page.settings(ui));
    });
}

struct Page {
    chimera: Chimera,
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
            chimera: Chimera::new(EngineBridge::new(), config, &host),
            host,
            _dir: dir,
        }
    }

    fn sound(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(ui, |ui| self.chimera.sound_tab(ui, &self.host));
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show_inside(ui, |ui| self.chimera.settings_tab(ui));
    }
}

fn check(case: &str, height: f32, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, height, draw);
}
