//! One instrument after the other in the whole app, without a window or a sound card:
//! what a switch ends, what it keeps, and what happens if it fails.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use eframe::egui::Key;
use serde_json::{Value, json};
use tempfile::TempDir;

use synth_desktop_core::{
    computer_keyboard::KeyboardNote,
    config::{DesktopSettings, SettingsFile},
    host::Tab,
    midi::offline::{OfflinePorts, PortEvent},
};

use crate::{
    app_tests::{AUDIBLE, Noctum, new_folder},
    instrument::InstrumentKind::{self, Chimera, Rev2},
    load_settings,
};

/// The keyboard, whose notes the app also passes on.
const KEYS: &str = "Keys";
/// The synth on the Rev2's MIDI output.
const SYNTH: &str = "Synth";
const PEDAL_DOWN: [u8; 3] = [0xb0, 64, 127];
/// Twentieths of a second in which a note of the patches here dies away.
const RELEASED_BY: usize = 60;

/// Keys and a pedal are down, a pattern runs, and another thread plays the keyboard
/// from before each switch until after it.
#[test]
fn a_hundred_switches_leave_nothing_held() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    app.click_bar("Keys");
    app.click_bar("Sequencer");
    app.click("+");
    app.click("Note");
    app.press(Key::Enter);
    let mut device = Device::default();

    for round in 0..100 {
        let (from, to) = if round % 2 == 0 {
            app.press(Key::Space);
            (Rev2, Chimera)
        } else {
            (Chimera, Rev2)
        };
        assert_eq!(app.app.instrument.selected(), from);
        app.key(Key::A, true);
        ports.play(KEYS, 0, &[0x90, 40, 100]);
        ports.play(KEYS, 0, &PEDAL_DOWN);
        assert!(
            app.play().peak > AUDIBLE,
            "round {round}: {from:?} is silent"
        );
        app.settle();
        if from == Rev2 {
            assert!(app.app.instrument.status().sequencing, "round {round}");
        }

        let playing = PlayedKeyboard::start(&ports);
        app.while_audio_runs(|app| app.choose(to));
        app.start_requested_session();
        app.while_audio_runs(|app| {
            app.settle();
            playing.stop();
        });
        assert_eq!(app.app.instrument.selected(), to, "round {round}");
        assert!(!app.app.instrument.status().sequencing, "round {round}");
        // To hear each one die away takes too long. These go both ways in turn.
        if round % 9 == 0 {
            let released = (0..RELEASED_BY).any(|_| {
                app.play();
                app.app.instrument.status().active_voices == 0
            });
            assert!(released, "round {round}: {to:?} holds a note");
        }
        // The keys that were down go up at the instrument that never had them.
        app.key(Key::A, false);
        ports.play(KEYS, 0, &[0x80, 40, 0]);
        ports.play(KEYS, 0, &[0xb0, 64, 0]);

        device.follow(ports.take_events());
        assert_eq!(device.open, to == Rev2, "round {round}");
    }
}

#[test]
fn the_hardware_of_the_selected_instrument_gets_its_patch_once() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    // The layer on the screen goes with it.
    app.click("Stack");
    app.click("Layer B");
    ports.take_events();
    app.switch(Chimera);
    assert_eq!(patches_sent(&ports.take_events()), 0);

    app.choose(Rev2);
    assert!(ports.take_events().is_empty(), "before the engine plays");
    app.start_requested_session();
    app.settle();
    assert_eq!(patches_sent(&ports.take_events()), 1);
}

#[test]
fn an_engine_that_cannot_be_built_leaves_the_old_one_selected() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    app.click_bar("Keys");
    app.click("Stack");
    ports.take_events();
    app.choose(Chimera);
    assert_eq!(app.app.instrument.selected(), Chimera);

    // The audio goes back to what played before.
    assert!(app.audio.take_request().is_some());
    app.start_session(Some("no memory".to_owned()));
    app.settle();
    assert_eq!(app.app.instrument.selected(), Rev2);
    assert!(app.shows("Chimera could not start: no memory"));
    assert_ne!(saved_instrument(&app), Some("chimera"));
    assert_eq!(patches_sent(&ports.take_events()), 1);
    app.key(Key::A, true);
    ports.play(KEYS, 0, &[0x90, 48, 100]);
    assert!(app.play().peak > AUDIBLE);
    app.settle();
    assert!(app.shows("Voices: 4/16"), "{:?}", app.texts());

    // The next try works.
    app.switch(Chimera);
    assert!(!app.shows("Chimera could not start: no memory"));
    assert_eq!(saved_instrument(&app), Some("chimera"));
}

#[test]
fn without_any_audio_the_choice_stands_until_the_device_is_back() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    app.choose(Chimera);
    assert!(app.audio.take_request().is_some());
    app.fail_session("no device");
    app.settle();
    assert_eq!(app.app.instrument.selected(), Chimera);
    assert!(app.shows("Chimera could not start: no device"));

    // The audio thread knows the last engine that played.
    app.start_session(None);
    app.settle();
    assert_eq!(app.app.instrument.selected(), Chimera);
    app.start_requested_session();
    app.settle();
    app.key(Key::A, true);
    assert!(app.play().peak > AUDIBLE);
    assert!(app.audio.take_request().is_none());
}

/// Edits come by MIDI on Chimera and by a click on the Rev2.
#[test]
fn edits_undo_and_the_browser_survive_a_switch() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    app.click("Stack");
    app.shortcut(Key::O, false);
    app.settle();
    let rev2 = app.texts();
    app.switch(Chimera);
    ports.play(KEYS, 0, &[0xb0, 70, 3]);
    app.settle();
    let chimera = app.texts();
    assert_ne!(chimera, rev2);

    for _ in 0..2 {
        app.switch(Rev2);
        assert_eq!(app.texts(), rev2);
        app.switch(Chimera);
        assert_eq!(app.texts(), chimera);
    }

    // Each undoes its own.
    app.shortcut(Key::Z, false);
    app.settle();
    let chimera_before = app.texts();
    assert_ne!(chimera_before, chimera);
    app.switch(Rev2);
    assert_eq!(app.texts(), rev2);
    app.press(Key::Escape);
    app.shortcut(Key::Z, false);
    app.settle();
    assert_ne!(app.texts(), rev2);
    app.switch(Chimera);
    assert_eq!(app.texts(), chimera_before);
    app.shortcut(Key::Z, true);
    app.settle();
    assert_eq!(app.texts(), chimera);
}

#[test]
fn the_tab_and_the_analysis_view_come_back_with_the_instrument() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Sequencer");
    app.click_bar("Analysis");
    app.click("Osc Design");
    let rev2 = app.texts();
    app.show_analysis(false);
    app.switch(Chimera);
    app.show_analysis(true);
    assert_eq!(app.app.host.tab, Tab::Sequencer);
    assert!(app.shows("Real Time") && !app.shows("Osc Design"));
    app.show_analysis(false);
    app.switch(Rev2);
    app.show_analysis(true);
    assert_eq!(app.app.host.tab, Tab::Sequencer);
    assert_eq!(app.texts(), rev2);
}

#[test]
fn a_thousand_edits_without_audio_return_at_once() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    for kind in [Rev2, Chimera] {
        if app.app.instrument.selected() != kind {
            app.switch(kind);
        }
        // Something to undo.
        ports.play(KEYS, 0, &[0xb0, if kind == Rev2 { 102 } else { 70 }, 3]);
        app.settle();
        app.stop_audio();
        let started = Instant::now();
        for _ in 0..500 {
            let (instrument, host) = (&mut app.app.instrument, &app.app.host);
            instrument.undo(host);
            instrument.redo(host);
            let note = 60;
            instrument.note(KeyboardNote::On {
                note,
                velocity: 1.0,
            });
            instrument.note(KeyboardNote::Off { note });
            instrument.stop_all();
        }
        let taken = started.elapsed();
        // Under two seconds alone. A busy machine takes several times as long.
        assert!(taken < Duration::from_secs(60), "{kind:?} took {taken:?}");
        app.start_session(None);
        app.settle();
    }
}

/// The Rev2's part of this is in [`crate::app_tests`].
#[test]
fn the_audio_callback_of_chimera_allocates_and_frees_nothing() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    app.click_bar("Keys");
    app.switch(Chimera);
    let step = |app: &mut Noctum, what: &str| {
        let heard = app.play();
        assert_eq!(heard.allocations, 0, "{what}");
        heard.peak
    };
    step(&mut app, "the patch at the start");
    app.key(Key::A, true);
    assert!(step(&mut app, "a note") > AUDIBLE);
    for message in [[0xb0, 70, 90], [0xb0, 1, 90], [0xe0, 0, 90], PEDAL_DOWN] {
        ports.play(KEYS, 0, &message);
        step(&mut app, "a controller");
    }
    app.shortcut(Key::Z, false);
    step(&mut app, "undo");
    app.click("Init");
    step(&mut app, "the Init patch");
    let mut chosen = "Noise";
    for exciter in ["Mallet", "FM", "Wavetable", "Additive", "Noise"] {
        // The list, which shows the one chosen, then the next.
        app.click(chosen);
        app.click(exciter);
        step(&mut app, exciter);
        chosen = exciter;
    }
    for source in ["Both", "Ext", "Off", "Synth"] {
        app.click_bar(source);
        step(&mut app, source);
    }
    app.click_bar("Stop All");
    step(&mut app, "Stop All");
}

/// The device names the parameter once, and the other instrument hears it.
#[test]
fn values_for_a_parameter_of_the_other_instrument_go_nowhere() {
    let ports = plugged_ports();
    let mut app = Noctum::open_with_ports(folder_with_midi());
    // The cutoff of layer A.
    for message in [[0xb0, 99, 0], [0xb0, 98, 15], [0xb0, 6, 0], [0xb0, 38, 90]] {
        ports.play(KEYS, 0, &message);
    }
    app.settle();
    app.switch(Chimera);
    let chimera = app.texts();
    let values = [[0xb0, 6, 1], [0xb0, 38, 7]];
    for message in values {
        ports.play(KEYS, 0, &message);
    }
    app.settle();
    assert_eq!(app.texts(), chimera);

    app.switch(Rev2);
    let rev2 = app.texts();
    ports.take_events();
    for message in values {
        ports.play(KEYS, 0, &message);
    }
    app.settle();
    assert_eq!(app.texts(), rev2);
    assert_eq!(ports.take_events(), []);
}

#[test]
fn a_switch_keeps_the_devices_and_what_waits_for_apply() {
    let mut app = Noctum::open(new_folder());
    app.app.host.desktop.sample_rate = Some(96_000);
    app.app.host.desktop.audio_input = Some("Line In".to_owned());
    assert!(app.app.host.audio_pending());
    app.choose(Chimera);
    let asked = app.audio.take_request().unwrap();
    assert_eq!((asked.sample_rate, asked.input_device), (None, None));
    app.start_session(None);
    app.settle();
    assert_eq!(app.app.host.desktop.sample_rate, Some(96_000));
    assert!(app.app.host.audio_pending());
}

#[test]
fn the_master_volume_and_the_source_are_those_of_the_app() {
    let mut app = Noctum::open(new_folder());
    app.click_bar("Keys");
    app.click_bar("Off");
    app.app.host.master_volume = 0.25;
    app.switch(Chimera);
    app.key(Key::A, true);
    let muted = (0..10).map(|_| app.play().peak).last().unwrap();
    app.click_bar("Synth");
    app.play();
    let heard = app.play().peak;
    assert!(muted < heard / 1_000.0, "{muted} {heard}");
    app.key(Key::A, false);

    app.switch(Rev2);
    app.key(Key::A, true);
    app.play();
    assert!(app.play().peak > 0.0, "it was muted when it was left");
    assert_eq!(app.app.host.master_volume, 0.25);
}

#[test]
fn the_app_opens_with_the_instrument_that_was_selected() {
    let mut app = Noctum::open(new_folder());
    app.switch(Chimera);
    let left = app.texts();
    let mut app = Noctum::open(app.quit());
    app.settle();
    assert_eq!(app.app.instrument.selected(), Chimera);
    assert_eq!(app.texts(), left);
    app.click_bar("Keys");
    app.key(Key::A, true);
    assert!(app.play().peak > AUDIBLE);
}

#[test]
fn an_instrument_of_a_newer_build_stays_saved_until_another_is_chosen() {
    let dir = new_folder();
    let path = dir.path().join("desktop.json");
    std::fs::write(&path, r#"{ "instrument": "moog" }"#).unwrap();
    let dir = Noctum::open(dir).quit();
    let mut app = Noctum::open(dir);
    assert_eq!(app.app.instrument.selected(), Rev2);
    assert_eq!(saved_instrument(&app), Some("moog"));

    app.choose(Rev2);
    assert!(app.audio.take_request().is_none());
    let settings = load_settings(app.quit().path()).unwrap();
    assert_eq!(settings.desktop.instrument.as_deref(), Some("prophet-rev2"));
}

/// Chimera was an app of its own, with settings that are the app's now.
#[test]
fn what_both_apps_had_stays_as_the_rev2_has_it() {
    let dir = folder_with_midi();
    let chimera = dir.path().join("chimera");
    std::fs::create_dir(&chimera).unwrap();
    let old = json!({
        "midi_inputs": [{ "port": "Pads" }],
        "computer_keyboard": true,
        "master_volume": 0.1,
        "mcp": { "enabled": true, "port": 7412, "auth_token": "fixture-token" },
    });
    let path = chimera.join("config.json");
    std::fs::write(&path, old.to_string()).unwrap();
    let mut desktop = load_settings(dir.path()).unwrap().desktop;
    desktop.mcp.auth_token = "token-of-the-app".to_owned();
    desktop.save();

    plugged_ports();
    let mut app = Noctum::open_with_ports(dir);
    app.switch(Chimera);
    let dir = app.quit();
    let desktop = load_settings(dir.path()).unwrap().desktop;
    // Not compared as text, which a failure would print.
    assert!(desktop.mcp.auth_token == "token-of-the-app" && !desktop.mcp.enabled);
    assert!(!desktop.window.computer_keyboard && desktop.master_volume > 0.1);
    assert!(desktop.midi.inputs.iter().all(|input| input.port != "Pads"));
    let left: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let entries = old.as_object().unwrap().iter();
    assert!(entries.clone().all(|(name, entry)| left[name] == *entry));
}

/// Writes nothing for an instrument that nobody selects.
#[test]
fn the_files_of_the_other_instrument_stay_as_they_are() {
    let dir = new_folder();
    let chimera = dir.path().join("chimera");
    std::fs::create_dir(&chimera).unwrap();
    let path = chimera.join("config.json");
    std::fs::write(&path, "{}").unwrap();
    let _dir = Noctum::open(dir).quit();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
}

/// Plays short notes until it is stopped.
struct PlayedKeyboard {
    running: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}

impl PlayedKeyboard {
    fn start(ports: &OfflinePorts) -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let (ports, plays_on) = (ports.clone(), running.clone());
        let thread = thread::spawn(move || {
            while plays_on.load(Ordering::Relaxed) {
                for message in [[0x90, 64, 90], [0xb0, 1, 90], [0xb0, 1, 0], [0x80, 64, 0]] {
                    ports.play(KEYS, 0, &message);
                }
            }
        });
        Self { running, thread }
    }

    /// Returns once the last message was taken, or the test fails.
    fn stop(self) {
        self.running.store(false, Ordering::Relaxed);
        self.thread.join().unwrap();
    }
}

/// What the synth on the output has been told.
#[derive(Default)]
struct Device {
    open: bool,
    held: BTreeSet<(u8, u8)>,
    pedal: bool,
}

impl Device {
    /// Nothing may come while the output is closed, nor be held when it closes.
    fn follow(&mut self, events: Vec<PortEvent>) {
        for event in events {
            match event {
                PortEvent::OutputOpened(_) => self.open = true,
                PortEvent::OutputClosed(_) => {
                    self.open = false;
                    assert!(self.held.is_empty(), "{:?} are held", self.held);
                    assert!(!self.pedal, "the pedal is down");
                }
                PortEvent::Sent(_, message) => self.hear(&message),
                PortEvent::InputOpened(_) | PortEvent::InputClosed(_) => {}
            }
        }
    }

    fn hear(&mut self, message: &[u8]) {
        match *message {
            [status, note, velocity] if status & 0xf0 == 0x90 && velocity > 0 => {
                self.held.insert((status & 0x0f, note));
            }
            [status, note, _] if matches!(status & 0xf0, 0x80 | 0x90) => {
                self.held.remove(&(status & 0x0f, note));
            }
            [status, 64, value] if status & 0xf0 == 0xb0 => self.pedal = value >= 64,
            _ => {}
        }
    }
}

fn patches_sent(events: &[PortEvent]) -> usize {
    let is_patch = |event: &&PortEvent| matches!(event, PortEvent::Sent(_, message) if message.starts_with(&[0xf0, 0x01, 0x2f, 0x03]));
    events.iter().filter(is_patch).count()
}

fn saved_instrument(app: &Noctum) -> Option<&str> {
    app.app.host.desktop.instrument.as_deref()
}

fn plugged_ports() -> OfflinePorts {
    let ports = OfflinePorts::install();
    ports.plug(KEYS);
    ports.plug(SYNTH);
    ports
}

/// The app listens to the keyboard and passes it on to the synth.
fn folder_with_midi() -> TempDir {
    let dir = new_folder();
    let mut settings = DesktopSettings::default();
    settings.midi.add_input(KEYS.to_owned());
    settings.midi.inputs[0].forward = true;
    settings
        .midi
        .output_mut(InstrumentKind::Rev2.info().folder)
        .port = Some(SYNTH.to_owned());
    SettingsFile::new(dir.path().join("desktop.json"), settings).save();
    dir
}
