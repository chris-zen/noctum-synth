//! MIDI in the whole app, with devices that the test plays: what comes in, what
//! the engine and the UI make of it, and what goes out. Compared with records in
//! `midi_records/`, which are written as those of
//! [`noctum_desktop_core::layout_record`] are.

use std::{
    fs,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use eframe::{
    App as _,
    egui::{self, Key, Modifiers},
};
use tempfile::TempDir;

use noctum_core::midi::clock::MidiClockMode;
use noctum_desktop_core::{
    audio::{AppliedAudioConfig, AudioManager},
    layout_record::{self, Screen},
    midi::offline::{OfflinePorts, PortEvent},
    render::RenderBridge,
};
use noctum_desktop_hesper::{SynthEngineAudio, SynthEngineBridge};
use noctum_hesper::{
    instrument::{Patch, StoredProgram, midi as hesper},
    prophet_08::midi as p08,
};

use crate::{
    app::{App, Audio},
    engine::EngineLinks,
    load_settings, open_app,
};

const RECORDS_DIR: &str = "src/midi_records";
const WINDOW: egui::Vec2 = egui::vec2(1300.0, 2700.0);
/// Longer than the app takes to notice a device.
const RECONNECT: Duration = Duration::from_millis(550);
const LOAD_TIMEOUT: Duration = Duration::from_secs(5);
/// A clock tick, which the app also sends by itself while it is the master.
const CLOCK: &[u8] = &[0xf8];
const EDIT_BUFFER_REQUEST: &[u8] = &[0xf0, 0x01, 0x2f, 0x06, 0xf7];

/// Every kind of message, on some channels.
const MESSAGES: &[&[u8]] = &[
    &[0x90, 60, 100],
    &[0x91, 61, 100],
    &[0x92, 62, 100],
    &[0x93, 63, 100],
    &[0x90, 60, 0],
    &[0x81, 61, 64],
    &[0xa0, 60, 50],
    &[0xd1, 90],
    &[0xe0, 0, 64],
    &[0xe2, 127, 127],
    &[0xb0, 1, 64],
    &[0xb0, 64, 127],
    &[0xb1, 64, 0],
    // Master volume, cutoff, one that means nothing, pan mode.
    &[0xb0, 7, 64],
    &[0xb0, 102, 64],
    &[0xb3, 102, 32],
    &[0xb0, 20, 5],
    &[0xb0, 10, 1],
    // By NRPN: a parameter of layer A and of layer B.
    &[0xb0, 99, 0],
    &[0xb0, 98, 20],
    &[0xb0, 6, 1],
    &[0xb0, 38, 126],
    &[0xb0, 99, 16],
    &[0xb0, 98, 20],
    &[0xb0, 6, 0],
    &[0xb0, 38, 100],
    // The split point, the layer mode, the layer to edit and the clock mode.
    &[0xb0, 99, 1],
    &[0xb0, 98, 43],
    &[0xb0, 6, 0],
    &[0xb0, 38, 72],
    &[0xb0, 98, 35],
    &[0xb0, 38, 2],
    &[0xb0, 99, 32],
    &[0xb0, 98, 94],
    &[0xb0, 38, 1],
    &[0xb0, 98, 3],
    &[0xb0, 38, 2],
    // The clock divide, which changes the patterns, and a modulation.
    &[0xb0, 99, 1],
    &[0xb0, 98, 52],
    &[0xb0, 6, 0],
    &[0xb0, 38, 3],
    &[0xb0, 99, 0],
    &[0xb0, 98, 83],
    &[0xb0, 38, 200],
    &[0xb0, 123, 0],
    &[0xb1, 120, 0],
    // Bank Select alone.
    &[0xb0, 0, 1],
    &[0xb0, 32, 2],
    CLOCK,
    &[0xfa],
    &[0xfb],
    &[0xfc],
    &[0xfe],
    &[0xf2, 0, 0],
    // Not whole or not allowed.
    &[0x90, 60],
    &[0x90, 60, 200],
    &[0xf0, 0x01, 0x2f],
    &[0xf0, 0x01, 0x2f, 0x03, 0xf7],
    &[0xf0, 0x7e, 0x7f, 0x06, 0x01, 0xf7],
    EDIT_BUFFER_REQUEST,
    // The program in bank 5, which has none: the one that plays.
    &[0xf0, 0x01, 0x2f, 0x05, 4, 9, 0xf7],
];

#[test]
fn every_message_reaches_the_engine_the_ui_and_the_output() {
    let mut log = String::new();
    for (case, port, multi_mode, midi) in [
        (
            "one input for everything",
            "Keys",
            None,
            r#""inputs": [{ "port": "Keys", "forward": true }],
               "clock_mode": "Slave", "clock_source": "Keys", "output_port": "Rev2""#,
        ),
        (
            "Control on channel 2, sent on channel 5",
            "Keys",
            None,
            r#""inputs": [{ "port": "Keys", "patches": false, "channel": 1 }],
               "clock_mode": "Slave", "output_port": "Rev2", "output_channel": 4"#,
        ),
        (
            "Patches alone",
            "Keys",
            None,
            r#""inputs": [{ "port": "Keys", "control": false }],
               "clock_source": "Keys", "output_port": "Rev2""#,
        ),
        (
            "Forward alone, and the clock is made here",
            "Keys",
            None,
            r#""inputs": [{ "port": "Keys", "control": false, "patches": false, "forward": true }],
               "clock_mode": "Master", "clock_source": "Keys", "output_port": "Rev2""#,
        ),
        (
            "no output",
            "Keys",
            None,
            r#""inputs": [{ "port": "Keys", "forward": true }],
               "clock_mode": "Slave", "clock_source": "Keys""#,
        ),
        (
            "Multi Mode from channel 3, on an input for channel 1",
            "Keys",
            Some(2),
            r#""inputs": [{ "port": "Keys", "forward": true, "channel": 0 }],
               "output_port": "Rev2""#,
        ),
        (
            "the synth on the output",
            "Rev2",
            None,
            r#""inputs": [{ "port": "Rev2" }], "output_port": "Rev2""#,
        ),
    ] {
        log += &format!("== {case}\n");
        let ports = OfflinePorts::install();
        ports.plug("Keys");
        ports.plug("Rev2");
        let mut app = Noctum::open(ports, folder_with(midi, multi_mode));
        app.takes_updates = true;
        app.write_down("");
        app.log.clear();
        for (at, message) in (1_000..).step_by(1_000).zip(MESSAGES) {
            app.receive(port, at, message);
        }
        for message in [
            edit_buffer(300.0),
            program_dump(0, 4, 400.0),
            program_dump(5, 1, 400.0),
            p08_program_dump(1, 99),
            // Two in one.
            [program_dump(4, 0, 400.0), edit_buffer(500.0)].concat(),
        ] {
            app.receive(port, 0, &message);
        }
        // From the library, which has none.
        for message in [[0xc2, 3], [0xc3, 4]] {
            app.ports.play(port, 0, &message);
            if !midi.contains(r#""patches": false"#) {
                app.wait_for_a_program();
            }
            app.write_down(&format!("< {message:02x?}"));
        }
        log += &app.log;
        app.close();
    }
    compare("every-message.txt", &log);
}

#[test]
fn a_session_goes_as_before() {
    let ports = OfflinePorts::install();
    // The keyboard plays before the app is ready, and again when it comes back.
    ports.plug_talking("Keys", &[&[0x90, 48, 100], &[0xb0, 1, 32]]);
    ports.plug_talking("Rev2", &[&[0xfe]]);
    ports.plug("Clock Box");
    let mut app = Noctum::open(
        ports,
        folder_with(
            r#""inputs": [
                 { "port": "Keys", "forward": true },
                 { "port": "Rev2", "channel": 4 },
                 { "port": "Clock Box" },
                 { "port": "Not There" }
               ],
               "clock_mode": "Slave", "clock_source": "Clock Box",
               "output_port": "Rev2", "output_channel": 4,
               "output_clock_mode": "SlaveNoStartStop""#,
            None,
        ),
    );
    app.write_down("the start");

    // The app plays, and the synth sends it back. Only the first time is that an echo.
    app.click_first("Keys");
    app.key(Key::A, true);
    app.write_down("a key of the computer");
    for _ in 0..2 {
        app.receive("Rev2", 0, &[0x94, 60, 102]);
    }
    app.key(Key::A, false);
    app.write_down("the key is released");
    app.receive("Keys", 0, &[0x90, 50, 90]);
    app.receive("Rev2", 0, &[0x94, 50, 90]);
    app.receive("Clock Box", 20_000, CLOCK);
    app.receive("Keys", 20_000, CLOCK);

    // A knob of the synth, on its channel.
    app.receive("Rev2", 0, &[0xb4, 102, 64]);
    app.receive("Rev2", 0, &[0xb4, 7, 100]);
    app.frame();
    app.write_down("a frame");
    let volume = app.app.host.master_volume;
    app.log += &format!("  master volume {volume:.4}\n");

    // Programs for the library, then chosen from it.
    app.receive("Keys", 0, &program_dump(0, 4, 440.0));
    app.receive("Keys", 0, &program_dump(1, 6, 880.0));
    app.frame();
    app.write_down("a frame");
    for message in [
        &[0xc0, 4][..],
        &[0xb0, 32, 5],
        &[0xc0, 6],
        &[0xc0, 7],
        &[0xc4, 4],
    ] {
        app.ports.play("Keys", 0, message);
        if message[0] >= 0xc0 {
            app.wait_for_a_program();
        }
        app.write_down(&format!("< {message:02x?}"));
        app.frame();
        app.write_down("a frame");
        app.log += &format!("  patch bar: {:?}\n", app.patch_bar());
    }
    app.receive("Keys", 0, &[0xf0, 0x01, 0x2f, 0x05, 0, 4, 0xf7]);
    app.receive("Keys", 0, EDIT_BUFFER_REQUEST);
    app.receive("Rev2", 0, &edit_buffer(1_000.0));
    app.frame();
    app.write_down("a frame");

    // Unplugged with a note held, and back.
    app.receive("Keys", 0, &[0x90, 52, 90]);
    for port in ["Keys", "Rev2"] {
        app.ports.unplug(port);
    }
    app.wait_for_reconnect();
    app.write_down("two devices are gone");
    app.ports.plug_talking("Keys", &[&[0x80, 52, 0]]);
    app.ports.plug_talking("Rev2", &[&[0xfe]]);
    app.ports.plug("Not There");
    app.wait_for_reconnect();
    app.write_down("they are back, with another");
    app.receive("Not There", 0, &[0x90, 53, 90]);

    // The output is unplugged alone, and a send finds out.
    app.ports.unplug("Rev2");
    app.key(Key::A, true);
    app.key(Key::A, false);
    app.write_down("a key while the output is gone");
    app.ports.plug("Rev2");
    app.wait_for_reconnect();
    app.write_down("the output is back");

    // What the app plays is not heard, and the synth cannot set its volume.
    app.click_first("Ext");
    app.receive("Rev2", 0, &[0xb4, 7, 50]);
    app.frame();
    app.write_down("the app is muted");
    app.click_first("Synth");
    app.write_down("the app is heard");

    // Settings, by hand. Between the changes the keyboard plays.
    app.click_first("Settings");
    app.write_down("Settings are open");
    app.makes_clock = true;
    for (what, list, text, choice) in [
        ("the clock is made here", "MIDI Clock", "Master", None),
        ("no clock", "MIDI Clock", "Off", None),
        ("the clock comes from outside", "MIDI Clock", "Slave", None),
        ("another clock source", "Input Devices", "Clock", None),
        (
            "the synth ignores a clock",
            "MIDI Output Clock",
            "Off",
            None,
        ),
        (
            "Keys is heard on channel 3",
            "Input Devices",
            "All",
            Some("3"),
        ),
        (
            "Keys is heard on channel 1",
            "Input Devices",
            "3",
            Some("1"),
        ),
        ("Keys is not passed on", "Input Devices", "Forward", None),
        ("Keys is passed on", "Input Devices", "Forward", None),
        ("sent on channel 6", "Output Device", "5", Some("6")),
        ("an input less", "Input Devices", "Clock Box", None),
        ("the input again", "Input Devices", "Clock Box", None),
        ("another output", "Output Device", "Clock Box", None),
        ("no output", "Output Device", "None (disconnect)", None),
        ("the output again", "Output Device", "Rev2", None),
        ("Keys is not used", "Input Devices", "Keys", None),
    ] {
        app.click_in(list, text);
        if let Some(choice) = choice {
            app.click_last(choice);
        }
        app.write_down(what);
        app.receive("Keys", 0, &[0x90, 55, 90]);
        app.receive("Keys", 0, &[0x80, 55, 0]);
    }

    app.click_first("Sound");
    app.click_first("Stop All");
    app.write_down("Stop All");
    app.key(Key::A, true);
    app.write_down("a key is held");
    app.app.on_exit();
    app.write_down("the app is told to end");
    compare("session.txt", &app.close());
}

/// Whatever cuts them off, on the way or at the end, the old place gets the end of
/// what it holds and the new one nothing of it.
#[test]
fn what_the_inputs_hold_on_the_output_is_ended_there() {
    let ports = OfflinePorts::install();
    for port in ["Keys", "Pads", "Rev2", "Other Synth"] {
        ports.plug(port);
    }
    let mut app = Noctum::open(
        ports,
        folder_with(
            r#""inputs": [
                 { "port": "Keys", "forward": true, "channel": 0 },
                 { "port": "Pads", "forward": true, "channel": 9 }
               ],
               "clock_mode": "Slave", "clock_source": "Keys",
               "output_port": "Rev2", "output_channel": 4"#,
            None,
        ),
    );
    app.click_first("Keys");
    app.click_first("Settings");
    app.write_down("Settings are open");
    for (what, list, text, choice) in [
        ("sent on channel 6", "Output Device", "5", Some("6")),
        ("another output", "Output Device", "Other Synth", None),
        ("no output", "Output Device", "None (disconnect)", None),
        ("the output again", "Output Device", "Rev2", None),
        ("Keys is not passed on", "Input Devices", "Forward", None),
        ("Keys is passed on", "Input Devices", "Forward", None),
        (
            "Keys is heard on channel 3",
            "Input Devices",
            "1",
            Some("3"),
        ),
        (
            "Keys is heard on channel 1",
            "Input Devices",
            "3",
            Some("1"),
        ),
        ("Keys is not used", "Input Devices", "Keys", None),
    ] {
        app.hold_everything();
        app.click_in(list, text);
        if let Some(choice) = choice {
            app.click_last(choice);
        }
        app.write_down(what);
        app.let_go();
    }

    // At the end of the list now.
    app.click_in("Input Devices", "Keys");
    for switch in ["Forward", "Clock"] {
        app.click_last(switch);
    }
    app.write_down("Keys is used and passed on");
    app.hold_everything();
    app.ports.unplug("Keys");
    app.wait_for_reconnect();
    app.write_down("Keys is gone");
    app.ports.plug("Keys");
    app.wait_for_reconnect();
    app.write_down("Keys is back");
    app.let_go();

    app.hold_everything();
    app.click_first("Stop All");
    app.write_down("Stop All");
    app.let_go();

    app.hold_everything();
    app.app.on_exit();
    app.write_down("the app is told to end");
    app.receive("Keys", 0, &[0x90, 66, 90]);
    compare("held.txt", &app.close());
}

/// The input and the output have one name, but nothing comes back from the synth.
#[test]
fn a_keyboard_on_the_interface_of_the_synth_leaves_nothing_on() {
    let ports = OfflinePorts::install();
    ports.plug("Interface");
    let mut app = Noctum::open(
        ports,
        folder_with(
            r#""inputs": [{ "port": "Interface", "forward": true }],
               "output_port": "Interface""#,
            None,
        ),
    );
    app.click_first("Settings");
    app.write_down("Settings are open");
    let key = [[0x90, 60, 100], [0x80, 60, 0]];
    for message in key.iter().chain(&key) {
        app.receive("Interface", 0, message);
    }
    let hold = [[0x90, 72, 90], [0xb0, 64, 127]];
    let let_go = [[0x80, 72, 0], [0xb0, 64, 0]];
    for (what, list, text) in [
        ("it is not passed on", "Input Devices", "Forward"),
        ("it is passed on", "Input Devices", "Forward"),
    ] {
        for message in &hold {
            app.receive("Interface", 0, message);
        }
        app.click_in(list, text);
        app.write_down(what);
        for message in &let_go {
            app.receive("Interface", 0, message);
        }
    }
    for message in &hold {
        app.receive("Interface", 0, message);
    }
    app.click_first("Stop All");
    app.write_down("Stop All");
    for message in &let_go {
        app.receive("Interface", 0, message);
    }
    // It really was sent back, as by a cable: that must not go round for ever.
    for message in &let_go {
        app.receive("Interface", 0, message);
    }
    compare("one-interface.txt", &app.close());
}

#[test]
fn the_own_input_has_no_forward_until_it_is_none() {
    let ports = OfflinePorts::install();
    ports.plug("Interface");
    let midi = r#""inputs": [{ "port": "Interface" }], "output_port": "Interface""#;
    let mut app = Noctum::open(ports, folder_with(midi, None));
    app.click_first("Settings");
    app.click_in("Input Devices", "Forward");
    assert!(!app.app.host.desktop.midi.inputs[0].forward);

    app.click_in("Own Input", "Interface");
    app.click_last("None");
    app.click_in("Input Devices", "Forward");
    app.ports.take_events();
    let note = [0x90, 60, 90];
    app.ports.play("Interface", 0, &note);
    let forwarded = PortEvent::Sent("Interface".into(), note.into());
    assert_eq!(app.ports.take_events(), [forwarded]);
    app.close();
}

#[test]
fn all_notes_off_from_an_input_goes_where_its_notes_go() {
    let ports = OfflinePorts::install();
    for port in ["Keys", "Pads", "Rev2"] {
        ports.plug(port);
    }
    let mut app = Noctum::open(
        ports,
        folder_with(
            r#""inputs": [
                 { "port": "Keys", "forward": true }, { "port": "Pads" }, { "port": "Rev2" }
               ],
               "output_port": "Rev2", "output_channel": 4"#,
            None,
        ),
    );
    app.write_down("the start");
    for (port, sent) in [("Pads", 0), ("Rev2", 0), ("Keys", 1)] {
        for controller in [120, 123] {
            app.ports.play("Keys", 0, &[0x90, 60, 90]);
            app.write_down("a note");
            app.ports.play(port, 0, &[0xb0, controller, 0]);
            let engine = app.engine.take_commands();
            assert!(
                engine.iter().any(|command| command.contains("AllNotesOff")),
                "{port}: {engine:?}"
            );
            let forwarded = PortEvent::Sent("Rev2".into(), vec![0xb4, controller, 0]);
            assert_eq!(app.ports.take_events(), vec![forwarded; sent], "{port}");
        }
    }
    app.close();
}

#[test]
fn the_app_sends_the_clock_as_master() {
    let ports = OfflinePorts::install();
    ports.plug("Rev2");
    let midi = r#""clock_mode": "Master", "output_port": "Rev2""#;
    let app = Noctum::open(ports, folder_with(midi, None));
    sleep(Duration::from_millis(200));
    let clock = PortEvent::Sent("Rev2".into(), CLOCK.into());
    let ticks = app
        .ports
        .take_events()
        .iter()
        .filter(|&event| *event == clock)
        .count();
    assert!(ticks > 2, "{ticks} ticks");
}

/// The app with devices, and what happened with them so far.
struct Noctum {
    ports: OfflinePorts,
    /// Whether the app sends a clock of its own, whenever that is.
    makes_clock: bool,
    /// Whether the log gets what MIDI tells the UI. The app does not see it then.
    takes_updates: bool,
    dir: TempDir,
    screen: Screen,
    app: App,
    frame: eframe::Frame,
    bridge: SynthEngineBridge,
    engine: SynthEngineAudio,
    log: String,
}

impl Noctum {
    fn open(ports: OfflinePorts, dir: TempDir) -> Self {
        let screen = Screen::new(WINDOW, true);
        let cc = eframe::CreationContext::_new_kittest(screen.ctx.clone());
        let settings = load_settings(dir.path()).unwrap();
        let links = EngineLinks::default();
        let bridge = links.hesper.clone();
        let engine = bridge.rebind();
        let (manager, audio) = AudioManager::offline();
        let audio_side = Audio {
            links,
            manager,
            render: RenderBridge::new(),
            devices: settings.desktop.audio_config(()),
        };
        let makes_clock = settings.desktop.midi.clock_mode == MidiClockMode::Master;
        let app = open_app(&cc, audio_side, settings, None);
        let mut noctum = Self {
            makes_clock,
            takes_updates: false,
            ports,
            dir,
            screen,
            app,
            frame: eframe::Frame::_new_kittest(),
            bridge,
            engine,
            log: String::new(),
        };
        noctum.write_down("the app is made");
        audio.report(AppliedAudioConfig {
            sample_rate: 48_000,
            generation: 1,
            ..Default::default()
        });
        noctum.settle();
        noctum
    }

    /// Notes what happened since the last time, after `what`.
    fn write_down(&mut self, what: &str) {
        self.log += &format!("{what}\n");
        if self.takes_updates {
            for update in self.bridge.take_midi_updates() {
                self.log += &format!("  ui: {update}\n");
            }
        }
        for command in self.engine.take_commands() {
            self.log += &format!("  engine: {command}\n");
        }
        self.log += &port_events(&self.ports, self.makes_clock);
    }

    /// Has a device send `message`, and notes what comes of it before the next frame.
    fn receive(&mut self, port: &str, at: u64, message: &[u8]) {
        let heard = self.ports.play(port, at, message);
        let start = &message[..message.len().min(8)];
        let unheard = if heard { "" } else { " (not open)" };
        self.write_down(&format!("< {port}{unheard} {start:02x?}"));
    }

    /// Everyone plays the same key, and the two inputs more than that.
    fn hold_everything(&mut self) {
        for message in [
            &[0xfa][..],
            &[0x90, 60, 90],
            &[0x90, 64, 90],
            &[0xb0, 64, 127],
            &[0xb0, 1, 50],
            &[0xe0, 0, 90],
        ] {
            self.receive("Keys", 0, message);
        }
        for message in [[0x99, 60, 90], [0x99, 67, 90], [0xb9, 64, 127]] {
            self.receive("Pads", 0, &message);
        }
        self.key(Key::A, true);
        self.write_down("a key of the computer");
    }

    fn let_go(&mut self) {
        self.key(Key::A, false);
        self.write_down("the key is released");
        for message in [
            &[0x80, 60, 0][..],
            &[0x80, 64, 0],
            &[0xb0, 64, 0],
            &[0xb0, 1, 0],
            &[0xe0, 0, 64],
            &[0xfc],
        ] {
            self.receive("Keys", 0, message);
        }
        for message in [[0x89, 60, 0], [0x89, 67, 0], [0xb9, 64, 0]] {
            self.receive("Pads", 0, &message);
        }
    }

    /// The library is read on a thread of its own. The app is told after the engine.
    fn wait_for_a_program(&self) {
        let start = Instant::now();
        while !self.bridge.has_midi_updates() {
            assert!(start.elapsed() < LOAD_TIMEOUT, "no program came");
            sleep(Duration::from_millis(1));
        }
    }

    /// The patch that is loaded, and what failed last.
    fn patch_bar(&self) -> Vec<&str> {
        let texts = self.screen.texts().iter().map(|(text, _)| text.as_str());
        texts
            .filter(|text| text.contains("F1-") || text.contains("F2-"))
            .collect()
    }

    fn wait_for_reconnect(&mut self) {
        sleep(RECONNECT);
        self.frame();
    }

    fn frame(&mut self) {
        self.frame_with(Vec::new());
    }

    fn frame_with(&mut self, events: Vec<egui::Event>) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.frame(events, &mut |ui| draw(app, frame, ui));
    }

    fn settle(&mut self) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.settle(|ui| draw(app, frame, ui));
    }

    fn click_first(&mut self, text: &str) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.click_first(text, |ui| draw(app, frame, ui));
    }

    fn click_last(&mut self, text: &str) {
        let (app, frame) = (&mut self.app, &mut self.frame);
        self.screen.click(text, |ui| draw(app, frame, ui));
    }

    /// Clicks the first text that reads `text` after the title `list`.
    fn click_in(&mut self, list: &str, text: &str) {
        let texts = self.screen.texts().iter();
        let in_list = texts.skip_while(|(title, _)| title != list);
        let place = in_list.clone().find(|(shown, _)| shown == text);
        let (_, area) = place.unwrap_or_else(|| panic!("no {text:?} in {list:?}"));
        let pos = area.center();
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame_with(vec![egui::Event::PointerMoved(pos), button]);
        }
        self.settle();
    }

    fn key(&mut self, key: Key, pressed: bool) {
        let mut input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..Default::default()
        };
        self.app.raw_input_hook(&self.screen.ctx, &mut input);
        self.frame();
    }

    /// Drops the app, and returns the log with how it left its ports and what it
    /// saved.
    fn close(self) -> String {
        let Self {
            ports, dir, app, ..
        } = self;
        let mut log = self.log;
        drop(app);
        log += &format!("the app is gone\n{}", port_events(&ports, self.makes_clock));
        // The thread that loads programs ends by itself, and has the output too.
        drop((self.screen, self.bridge, self.engine));
        let start = Instant::now();
        while ports.has_open_outputs() {
            assert!(start.elapsed() < LOAD_TIMEOUT, "the output stays open");
            sleep(Duration::from_millis(1));
        }
        log += &port_events(&ports, self.makes_clock);
        log + &saved_in(dir.path())
    }
}

fn draw(app: &mut App, frame: &mut eframe::Frame, ui: &mut egui::Ui) {
    app.logic(&ui.ctx().clone(), frame);
    app.ui(ui, frame);
}

/// What the app did with the ports since the last time. `makes_clock` leaves the
/// clock out.
fn port_events(ports: &OfflinePorts, makes_clock: bool) -> String {
    let mut log = String::new();
    let mut events = ports.take_events();
    // In no order of their own.
    let same = |a: &PortEvent, b: &PortEvent| {
        use PortEvent::{InputClosed, InputOpened};
        matches!(
            (a, b),
            (InputOpened(_), InputOpened(_)) | (InputClosed(_), InputClosed(_))
        )
    };
    for inputs in events.chunk_by_mut(same) {
        inputs.sort_by_key(PortEvent::to_string);
    }
    for event in events {
        match event {
            PortEvent::Sent(_, message) if makes_clock && message == CLOCK => {}
            PortEvent::Sent(port, message) if message.len() > 16 => {
                let (start, length) = (&message[..6], message.len());
                let sum = checksum(&message);
                log += &format!("  {port} gets {start:02x?}, {length} bytes, {sum:016x}\n");
            }
            event => log += &format!("  {event}\n"),
        }
    }
    log
}

/// The live patch and the library, as the app left them.
fn saved_in(root: &Path) -> String {
    let folder = root.join("hesper");
    let mut files = vec![folder.join("patch.json")];
    let mut folders = vec![folder.join("patches")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut log = String::new();
    for path in files.iter().filter(|path| path.exists()) {
        let sum = checksum(&fs::read(path).unwrap());
        let name = path.strip_prefix(&folder).unwrap().display();
        log += &format!("{name} {sum:016x}\n");
    }
    log
}

/// FNV-1a, which does not change with the compiler.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn compare(name: &str, log: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    if let Err(difference) = layout_record::compare(&dir, name, log) {
        panic!("{difference}");
    }
}

/// A folder with these MIDI settings, in the file where older builds had them.
fn folder_with(midi: &str, multi_mode: Option<u8>) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("hesper");
    fs::create_dir(&folder).unwrap();
    let multi_mode = multi_mode.map_or("null".to_owned(), |channel| channel.to_string());
    let config = format!(
        r#"{{ "settings": {{ "midi": {{ {midi} }}, "multi_mode_channel": {multi_mode} }} }}"#
    );
    fs::write(folder.join("config.json"), config).unwrap();
    dir
}

/// A program that tells itself from others by `cutoff`.
fn stored(cutoff: f32) -> StoredProgram {
    let mut patch = Patch::default();
    patch.layer_a.filter.cutoff = cutoff;
    patch.layer_b.filter.cutoff = cutoff * 2.0;
    StoredProgram::from(patch)
}

fn edit_buffer(cutoff: f32) -> Vec<u8> {
    let mut message = [0; hesper::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
    hesper::encode::program_edit_buffer(&stored(cutoff), &mut message).unwrap();
    message.to_vec()
}

fn program_dump(bank: u8, program: u8, cutoff: f32) -> Vec<u8> {
    let mut message = [0; hesper::PROGRAM_DATA_SYSEX_LEN];
    hesper::encode::program_data(bank, program, &stored(cutoff), &mut message).unwrap();
    message.to_vec()
}

/// All zero, which is a valid program.
fn p08_program_dump(bank: u8, program: u8) -> Vec<u8> {
    let mut message = vec![0; p08::PROGRAM_DATA_SYSEX_LEN];
    message[..6].copy_from_slice(&[0xf0, 0x01, 0x23, 0x02, bank, program]);
    *message.last_mut().unwrap() = 0xf7;
    message
}
