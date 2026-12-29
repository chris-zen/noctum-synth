//! Draws the bars and the settings of the app without a window and compares what was painted with
//! the records in `layout_records/`, by [`noctum_desktop_core::layout_record`].
//! The instruments record their pages themselves.
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p noctum-desktop layout_record
//! ```

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};

use eframe::egui;

use noctum_core::midi::clock::MidiClockMode;
use noctum_desktop_core::{
    computer_keyboard::ComputerKeyboard,
    config::{DesktopSettings, OwnInput, SettingsFile},
    host::{EngineStatus, HostState, InstrumentInfo, Tab},
    layout_record::{self, Screen},
    mcp::McpStatus,
    midi::{MidiInputEntry, PortConnectionState},
    render::{AudioMetrics, Monitor},
    settings::{AudioDevices, McpState, MidiPorts, MidiState},
};
use noctum_desktop_hesper::Hesper;
use noctum_desktop_selkie::Selkie;
use noctum_desktop_talos::Talos;

use crate::{
    instrument::InstrumentKind,
    ui::{
        settings::{self, Asked, Shown},
        status_bar::status_bar,
        top_bar::{Used, top_bar},
    },
};

const RECORDS_DIR: &str = "src/ui/layout_records";
const HEIGHT: f32 = 200.0;
/// The Settings lists grow with the window, so this one has a usual height.
const SETTINGS_HEIGHT: f32 = 1445.0;
/// What an instrument draws there takes, without its lists.
const OWN_SETTINGS_HEIGHT: f32 = 121.0;
/// The narrowest supported window, and what its bars leave free at the sides.
const NARROWEST: f32 = 900.0;
const MARGIN: f32 = 8.0;

const NO_SEQUENCER: InstrumentInfo = InstrumentInfo {
    sequencer: false,
    ..Hesper::INFO
};
const LONG_NAME: InstrumentInfo = InstrumentInfo {
    name: "An Instrument With a Long Name",
    ..Hesper::INFO
};

#[test]
fn bars_of_a_new_install_match() {
    check("bars-default", |screen| {
        let mut bars = Bars::new();
        screen.settle(|ui| bars.show(ui));
    });
}

/// The second row, that no instrument needs yet.
#[test]
fn bars_with_a_long_name_match() {
    check("bars-long-name", |screen| {
        let mut bars = Bars::new();
        bars.info = &LONG_NAME;
        screen.settle(|ui| bars.show(ui));
    });
}

#[test]
fn nothing_in_the_bars_is_cut_off_at_900_points() {
    for info in [
        &Hesper::INFO,
        &Selkie::INFO,
        &Talos::INFO,
        &NO_SEQUENCER,
        &LONG_NAME,
    ] {
        let mut screen = Screen::new(egui::vec2(NARROWEST, HEIGHT), true);
        let mut bars = Bars::new();
        bars.info = info;
        screen.settle(|ui| bars.show(ui));
        let mut texts = screen.texts().to_vec();
        for (text, area) in &texts {
            let inside = area.left() >= MARGIN && area.right() <= NARROWEST - MARGIN;
            assert!(inside, "{text:?} at {area}");
        }
        // Nor does one lie on another.
        while let Some((text, area)) = texts.pop() {
            let under = texts.iter().find(|(_, other)| other.intersects(area));
            assert!(under.is_none(), "{text:?} over {under:?}");
        }
    }
}

#[test]
fn an_instrument_without_a_sequencer_has_no_tab_for_it() {
    let mut screen = Screen::new(egui::vec2(NARROWEST, HEIGHT), true);
    let mut bars = Bars::new();
    bars.info = &NO_SEQUENCER;
    bars.host.tab = Tab::Sequencer;
    screen.settle(|ui| bars.show(ui));
    assert!(screen.texts().iter().all(|(text, _)| text != "Sequencer"));
    assert_eq!(bars.host.tab, Tab::Sound);
    assert_eq!(bars.host.tab_to_save(), Tab::Sequencer);
    screen.click("Settings", |ui| bars.show(ui));
    screen.click("Sound", |ui| bars.show(ui));
    assert_eq!(bars.host.tab_to_save(), Tab::Sound);
}

#[test]
fn a_click_reaches_its_control_on_any_tab() {
    for tab in ["Sound", "Sequencer", "Settings"] {
        let mut screen = Screen::new(egui::vec2(NARROWEST, HEIGHT), true);
        let mut bars = Bars::new();
        screen.settle(|ui| bars.show(ui));
        screen.click(tab, |ui| bars.show(ui));
        assert_eq!(bars.take_used(), Used::default());

        screen.click("Analysis", |ui| bars.show(ui));
        assert!(bars.analysis_open);
        screen.click("Keys", |ui| bars.show(ui));
        assert!(bars.keyboard.enabled);
        assert_eq!(bars.take_used(), Used::default());

        screen.click("Stop All", |ui| bars.show(ui));
        let stop_all = Used {
            stop_all: true,
            ..Used::default()
        };
        assert_eq!(bars.take_used(), stop_all);

        screen.click("Ext", |ui| bars.show(ui));
        assert_eq!(bars.host.monitor, Monitor::External);
        let source = Used {
            source: true,
            ..Used::default()
        };
        assert_eq!(bars.take_used(), source);
    }
}

#[test]
fn the_name_opens_a_list_of_the_instruments() {
    let mut screen = Screen::new(egui::vec2(NARROWEST, HEIGHT), true);
    let mut bars = Bars::new();
    screen.settle(|ui| bars.show(ui));
    for (name, kind) in [
        ("Selkie", InstrumentKind::Selkie),
        ("Talos", InstrumentKind::Talos),
        ("Hesper", InstrumentKind::Hesper),
    ] {
        screen.click_first("Hesper", |ui| bars.show(ui));
        assert_eq!(bars.take_used(), Used::default());
        screen.click(name, |ui| bars.show(ui));
        assert_eq!(bars.take_used().instrument, Some(kind));
    }

    // Not while the audio starts.
    bars.host.audio.applying = true;
    screen.settle(|ui| bars.show(ui));
    screen.click_first("Hesper", |ui| bars.show(ui));
    let is_there = |(text, _): &(String, egui::Rect)| text == "Selkie";
    assert!(!screen.texts().iter().any(is_there));
}

#[test]
fn the_open_selector_matches() {
    check("bars-selector", |screen| {
        let mut bars = Bars::new();
        bars.info = &Selkie::INFO;
        screen.settle(|ui| bars.show(ui));
        screen.click("Selkie", |ui| bars.show(ui));
    });
}

#[test]
fn a_switch_that_failed_matches() {
    check("bars-failed-switch", |screen| {
        let mut bars = Bars::new();
        bars.error = Some("Selkie could not start: no memory (reverted to previous settings)");
        screen.settle(|ui| bars.show(ui));
    });
}

#[test]
fn bars_in_use_match() {
    check("bars-in-use", |screen| {
        let mut bars = Bars::new();
        bars.host.master_volume = 0.4;
        bars.host.monitor = Monitor::Both;
        bars.host.tab = Tab::Settings;
        bars.keyboard = ComputerKeyboard::new(true);
        screen.settle(|ui| bars.show(ui));
    });
}

#[test]
fn settings_of_a_new_install_match() {
    check_settings("settings-default", |screen| {
        let mut page = SettingsPage::new();
        screen.settle(|ui| page.show(ui));
    });
}

#[test]
fn settings_with_devices_chosen_match() {
    check_settings("settings-configured", |screen| {
        let mut page = SettingsPage::new();
        page.configure();
        screen.settle(|ui| page.show(ui));
        screen.click("Connect an AI client", |ui| page.show(ui));
    });
}

#[test]
fn settings_with_the_server_running_match() {
    check_settings("settings-serving", |screen| {
        let mut page = SettingsPage::new();
        page.serve();
        screen.settle(|ui| page.show(ui));
    });
}

#[test]
fn what_waits_in_the_instrument_can_be_applied_there_too() {
    let mut screen = settings_screen();
    let mut page = SettingsPage::new();
    let buttons = |screen: &Screen| {
        let texts = screen.texts().iter();
        texts.filter(|(text, _)| text == "Apply changes").count()
    };
    screen.settle(|ui| page.show(ui));
    assert_eq!(buttons(&screen), 1);
    screen.click("Apply changes", |ui| page.show(ui));
    assert!(!page.host.restart_audio, "nothing waits");

    page.shown.instrument_waits = true;
    screen.settle(|ui| page.show(ui));
    assert_eq!(buttons(&screen), 2);
    screen.click("Apply changes", |ui| page.show(ui));
    assert!(std::mem::take(&mut page.host.restart_audio));
    screen.click_first("Apply changes", |ui| page.show(ui));
    assert!(page.host.restart_audio);
}

/// Selkie, for one, has none.
#[test]
fn an_instrument_without_a_midi_output_shows_none() {
    let mut screen = settings_screen();
    let mut page = SettingsPage::new();
    page.configure();
    page.shown.midi.output = None;
    screen.settle(|ui| page.show(ui));
    let shows = |text: &str| screen.texts().iter().any(|(shown, _)| shown == text);
    assert!(shows("Fixture Keys") && shows("MIDI Clock"));
    assert!(!shows("Fixture Synth") && !shows("None (disconnect)"));
    assert!(!shows("MIDI Output Clock") && !shows("Own Input"));
}

#[test]
fn the_own_input_of_the_synth_is_listened_to() {
    let mut screen = settings_screen();
    let mut page = SettingsPage::new();
    page.configure();
    let settings = |page: &SettingsPage| page.host.desktop.midi.clone();
    let own_input = |page: &SettingsPage| settings(page).output(Hesper::INFO.folder).own_input;
    screen.settle(|ui| page.show(ui));
    assert_eq!(own_input(&page).port(), Some("Fixture Keys"));
    let inputs = settings(&page).inputs.len();

    // The name in the picker, then the last one in its list.
    page.click(&mut screen, "Fixture Keys");
    page.click(&mut screen, "Fixture Pads");
    assert_eq!(own_input(&page).port(), Some("Fixture Pads"));
    assert_eq!(settings(&page).inputs.len(), inputs + 1);

    page.click(&mut screen, "Fixture Pads");
    page.click(&mut screen, "None");
    assert_eq!(own_input(&page), OwnInput::None);
    assert_eq!(
        settings(&page).inputs.len(),
        inputs + 1,
        "it is still heard"
    );
}

#[test]
fn a_choice_of_a_midi_output_is_connected() {
    let mut screen = settings_screen();
    let mut page = SettingsPage::new();
    page.configure();
    screen.settle(|ui| page.show(ui));

    page.click(&mut screen, "Fixture Synth");
    let port = |page: &SettingsPage| page.host.desktop.midi.output(Hesper::INFO.folder).port;
    assert!(page.take_connect(), "the same one tries again");
    assert_eq!(port(&page).as_deref(), Some("Fixture Synth"));

    page.shown.midi.output = Some(PortConnectionState::Connected);
    page.click(&mut screen, "Fixture Synth");
    assert!(!page.take_connect(), "it is connected");

    page.click(&mut screen, "None (disconnect)");
    assert!(page.take_connect());
    assert_eq!(port(&page), None);
}

#[test]
fn the_mcp_server_follows_its_switch_at_once() {
    let mut screen = settings_screen();
    let mut page = SettingsPage::new();
    screen.settle(|ui| page.show(ui));
    page.click(&mut screen, "Enable MCP server");
    assert!(page.apply_mcp && page.host.desktop.mcp.enabled);
}

fn check_settings(case: &str, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, SETTINGS_HEIGHT, draw);
}

fn settings_screen() -> Screen {
    Screen::new(egui::vec2(NARROWEST, SETTINGS_HEIGHT), true)
}

fn check(case: &str, draw: impl Fn(&mut Screen)) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    layout_record::check(&dir, case, HEIGHT, draw);
}

struct Bars {
    info: &'static InstrumentInfo,
    /// What was used since the last look.
    used: Used,
    /// Of the status bar.
    error: Option<&'static str>,
    host: HostState,
    analysis_open: bool,
    keyboard: ComputerKeyboard,
}

impl Bars {
    fn new() -> Self {
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        Self {
            info: &Hesper::INFO,
            used: Used::default(),
            error: None,
            host: HostState::new(desktop),
            analysis_open: false,
            keyboard: ComputerKeyboard::new(false),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let used = top_bar(
            ui,
            self.info,
            &mut self.host,
            &mut self.analysis_open,
            &mut self.keyboard,
        );
        self.used.instrument = self.used.instrument.or(used.instrument);
        self.used.stop_all |= used.stop_all;
        self.used.master_volume |= used.master_volume;
        self.used.source |= used.source;
        let status = EngineStatus {
            active_voices: 3,
            total_voices: 16,
            sequencing: false,
        };
        status_bar(ui, status, Some(metrics()), self.error);
        egui::CentralPanel::default().show_inside(ui, |_| {});
    }

    fn take_used(&mut self) -> Used {
        std::mem::take(&mut self.used)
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

/// The page with an instrument that draws nothing.
struct SettingsPage {
    host: HostState,
    shown: Shown,
    /// What was asked for since the last look.
    connect_midi_output: bool,
    apply_mcp: bool,
}

impl SettingsPage {
    fn new() -> Self {
        let desktop = SettingsFile::new(PathBuf::new(), DesktopSettings::default());
        Self {
            host: HostState::new(desktop),
            shown: Shown {
                midi: MidiState {
                    output: Some(PortConnectionState::Unavailable),
                    output_clock: true,
                    ..MidiState::default()
                },
                midi_ports: MidiPorts::default(),
                audio: AudioDevices::default(),
                mcp: McpState {
                    status: McpStatus::Stopped,
                    pending: false,
                },
                instrument_waits: false,
            },
            connect_midi_output: false,
            apply_mcp: false,
        }
    }

    /// Devices listed and chosen, one of them unplugged, changes not applied,
    /// and the MCP server enabled and open to the network.
    fn configure(&mut self) {
        self.shown.midi_ports = MidiPorts {
            inputs: vec!["Fixture Keys".into(), "Fixture Pads".into()],
            outputs: vec!["Fixture Synth".into()],
            connected_inputs: Vec::new(),
        };
        self.shown.midi.channels_set_by = Some("Multi Mode");
        self.shown.audio = AudioDevices {
            outputs: vec!["Fixture Speakers".into()],
            inputs: vec!["Fixture Line In".into()],
            output_channels: Some(4),
            input_channels: Some(2),
        };
        self.shown.mcp.pending = true;
        let desktop = &mut self.host.desktop;
        desktop.midi.inputs = ["Fixture Keys", "Unplugged Controller"]
            .map(MidiInputEntry::new)
            .into();
        let output = desktop.midi.output_mut(Hesper::INFO.folder);
        output.port = Some("Fixture Synth".into());
        output.own_input = OwnInput::Port("Fixture Keys".into());
        desktop.midi.clock_mode = MidiClockMode::Slave;
        desktop.mcp.enabled = true;
        desktop.mcp.allow_lan = true;
        desktop.mcp.auth_token = "fixture-token".into();
        desktop.audio_device = Some("Fixture Speakers".into());
        desktop.audio_input = Some("Unplugged Mixer".into());
        desktop.sample_rate = Some(48_000);
    }

    fn serve(&mut self) {
        let settings = &mut self.host.desktop.mcp;
        settings.enabled = true;
        let address = SocketAddr::from(([127, 0, 0, 1], settings.port));
        self.shown.mcp.status = McpStatus::Running(address);
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        // The theme box shows the theme that is drawn.
        self.host.desktop.dark_theme = ui.visuals().dark_mode;
        egui::CentralPanel::default().show_inside(ui, |ui| {
            let own = |ui: &mut egui::Ui, list_height: f32| {
                let height = OWN_SETTINGS_HEIGHT + list_height;
                ui.allocate_space(egui::vec2(ui.available_width(), height));
            };
            let Asked {
                connect_midi_output,
                apply_mcp,
            } = settings::page(ui, &Hesper::INFO, &mut self.host, &self.shown, own);
            self.connect_midi_output |= connect_midi_output;
            self.apply_mcp |= apply_mcp;
        });
    }

    fn click(&mut self, screen: &mut Screen, text: &str) {
        screen.click(text, |ui| self.show(ui));
    }

    fn take_connect(&mut self) -> bool {
        std::mem::take(&mut self.connect_midi_output)
    }
}
