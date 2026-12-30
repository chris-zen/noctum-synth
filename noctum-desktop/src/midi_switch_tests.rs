//! MIDI in the whole app with two instruments that each have hardware: who hears a
//! message and where it goes, by the table in the user's guide,
//! `docs/user/src/apps/desktop.md`, and what a switch sends.

use std::{path::Path, thread::sleep, time::Duration};

use eframe::egui::Key;
use tempfile::TempDir;

use noctum_core::midi::clock::MidiClockMode;
use noctum_desktop_core::{
    config::{DesktopSettings, OwnInput, SettingsFile},
    layout_record,
    midi::offline::{OfflinePorts, PortEvent},
};
use noctum_selkie::{Patch, midi::FIRST_KNOB};

use crate::{
    app_tests::{AUDIBLE, Noctum, new_folder},
    instrument::{
        Instrument,
        InstrumentKind::{self, Hesper, Selkie, Talos},
    },
};

const RECORDS_DIR: &str = "src/midi_records";
/// A keyboard that is passed on.
const KEYS: &str = "Keys";
/// Another one, heard on channel 10 alone.
const PADS: &str = "Pads";
const REV2: &str = "Rev2";
const MICRO: &str = "Selkie Micro";
/// Has a Selkie Micro store its sound.
const SELKIE_SYSEX: &[u8] = &[0xf0, 0x7d, 0x43, 0x48, 1, 3, 0xf7];
/// Asks a Rev2 for its edit buffer.
const REV2_SYSEX: &[u8] = &[0xf0, 0x01, 0x2f, 0x06, 0xf7];
const RELEASED_BY: usize = 60;

#[test]
fn what_the_app_plays_and_what_is_passed_on_goes_to_the_selected_output() {
    let (mut app, ports) = open(settings());
    app.click_bar("Keys");
    for (kind, channel) in [(Hesper, 1), (Selkie, 2), (Hesper, 1)] {
        select(&mut app, kind);
        ports.take_events();
        // The first C on the computer keyboard.
        app.key(Key::A, true);
        app.key(Key::A, false);
        let played = sent(&ports);
        assert_eq!(played.len(), 2, "{kind:?}: {played:x?}");
        assert_eq!(played[0].1[0], 0x90 | channel);
        assert_eq!(played[1].1[0], 0x80 | channel);
        assert!(played.iter().all(|(port, _)| port == output_of(kind)));

        let to = |message: &[u8]| (output_of(kind).to_owned(), message.to_vec());
        for (message, moved) in [
            ([0x95, 50, 90], [0x90, 50, 90]),
            ([0x85, 50, 0], [0x80, 50, 0]),
            ([0xb3, 1, 20], [0xb0, 1, 20]),
            ([0xb3, 21, 20], [0xb0, 21, 20]),
            ([0xe0, 0, 80], [0xe0, 0, 80]),
        ] {
            ports.play(KEYS, 0, &message);
            let [status, first, second] = moved;
            let moved = to(&[status | channel, first, second]);
            assert_eq!(sent(&ports), [moved], "{kind:?}");
        }

        // Only SysEx that its hardware reads.
        for (message, of) in [(SELKIE_SYSEX, Selkie), (REV2_SYSEX, Hesper)] {
            ports.play(KEYS, 0, message);
            // Hesper also answers it, with the program that it is asked for.
            let expected = (of == kind).then(|| to(message));
            assert_eq!(sent(&ports).into_iter().next(), expected, "{kind:?}");
        }

        end(&mut app);

        // The clock of the source, and nothing on a channel that is not heard.
        for message in [0xf8, 0xfa, 0xfc] {
            ports.play(KEYS, 0, &[message]);
            assert_eq!(sent(&ports), [to(&[message])], "{kind:?}");
            ports.play(PADS, 0, &[message]);
        }
        ports.play(PADS, 0, &[0x90, 60, 100]);
        assert_eq!(sent(&ports), []);
        assert!(!is_heard(&mut app));
        ports.play(PADS, 0, &[0x99, 60, 100]);
        assert_eq!(sent(&ports), [to(&[0x90 | channel, 60, 100])]);
        assert!(is_heard(&mut app));
        ports.play(PADS, 0, &[0x89, 60, 0]);
        ports.play(KEYS, 0, &[0xe0, 0, 64]);
        end(&mut app);
    }
}

#[test]
fn the_own_input_of_each_synth_plays_both_and_is_never_sent_back() {
    let (mut app, ports) = open(settings());
    app.click_bar("Keys");
    for (kind, own, other) in [(Hesper, REV2, MICRO), (Selkie, MICRO, REV2)] {
        select(&mut app, kind);
        ports.take_events();
        for port in [own, other] {
            let playing = [
                &[0x90, 60, 100][..],
                &[0xe0, 0, 70],
                &[0xd0, 9],
                &[0xb0, 1, 7],
                &[0xb0, 64, 127],
                &[0x80, 60, 0],
            ];
            for message in playing {
                ports.play(port, 0, message);
            }
            assert!(is_heard(&mut app), "{kind:?} from {port}");
            for message in [
                &[0xb0, 64, 0][..],
                &[0xe0, 0, 64],
                &[0xd0, 0],
                &[0xb0, 1, 0],
            ] {
                ports.play(port, 0, message);
            }
            end(&mut app);
        }

        // A knob of the one turns that here, and one of the other nothing. These
        // mean something to both: the volume, and what is the cutoff of a Rev2.
        for (port, turns) in [(other, false), (own, true)] {
            app.app.host.master_volume = 1.0;
            app.settle();
            let before = app.texts();
            for controller in [7, 70, 102] {
                ports.play(port, 0, &[0xb0, controller, 30]);
            }
            app.settle();
            assert_eq!(app.texts() != before, turns, "{kind:?} from {port}");
        }
        assert_eq!(sent(&ports), []);
        app.app.host.master_volume = 1.0;
    }
}

#[test]
fn the_clock_of_the_app_goes_to_the_selected_output_alone() {
    let mut settings = settings();
    settings.midi.clock_mode = MidiClockMode::Master;
    let (mut app, ports) = open(settings);
    for kind in [Hesper, Selkie, Hesper] {
        select(&mut app, kind);
        ports.take_events();
        // Six ticks, at 120 BPM.
        sleep(Duration::from_millis(125));
        let sent = sent(&ports);
        assert!(sent.len() > 2, "{kind:?}: {}", sent.len());
        let ours = (output_of(kind).to_owned(), vec![0xf8]);
        assert!(sent.iter().all(|sent| *sent == ours), "{kind:?}");
    }
}

/// Notes and the pedal are down when each is left, one of them forwarded.
#[test]
fn a_switch_ends_what_the_old_hardware_holds_and_brings_the_new_up_to_date() {
    let (mut app, ports) = open(settings());
    app.click_bar("Keys");
    ports.take_events();
    let mut log = String::new();
    let mut told = |what: &str| {
        log += &format!("{what}\n");
        for event in ports.take_events() {
            log += &match &event {
                // Its bytes are another test's.
                PortEvent::Sent(port, message) if message.len() > SELKIE_SYSEX.len() => {
                    format!("  {port} gets a SysEx of {} bytes\n", message.len())
                }
                event => format!("  {event}\n"),
            };
        }
    };
    for (from, to) in [(Hesper, Selkie), (Selkie, Hesper), (Hesper, Selkie)] {
        app.key(Key::A, true);
        for message in [
            &[0x90, 40, 100][..],
            &[0xb0, 64, 127],
            &[0xb0, 1, 90],
            &[0xe0, 0, 90],
            &[0xfa],
        ] {
            ports.play(KEYS, 0, message);
        }
        told(&format!("{from:?} is played"));
        app.choose(to);
        // Nobody hears it.
        ports.play(KEYS, 0, &[0x90, 41, 100]);
        ports.play(KEYS, 0, &[0x80, 40, 0]);
        told(&format!("{to:?} is chosen"));
        app.start_requested_session();
        app.settle();
        told("its engine plays");
        app.key(Key::A, false);
        for message in [&[0x80, 41, 0][..], &[0xb0, 64, 0], &[0xb0, 1, 0], &[0xfc]] {
            ports.play(KEYS, 0, message);
        }
        told("the keys go up");
        assert!(!is_heard(&mut app));
    }
    // The rest of its ports close in any order.
    app.app.instrument.close();
    told("the app closes");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDS_DIR);
    if let Err(difference) = layout_record::compare(&dir, "switch.txt", &log) {
        panic!("{difference}");
    }
}

/// One interface with both synths behind it, on channels of their own.
#[test]
fn two_instruments_share_a_port() {
    let mut settings = settings();
    for kind in [Hesper, Selkie] {
        let output = settings.midi.output_mut(kind.info().folder);
        output.port = Some(REV2.to_owned());
        output.own_input = OwnInput::Port(REV2.to_owned());
    }
    let (mut app, ports) = open(settings);
    for (from, channel, to) in [(Hesper, 1, Selkie), (Selkie, 2, Hesper)] {
        assert_eq!(app.app.instrument.selected(), from);
        ports.play(KEYS, 0, &[0x90, 40, 100]);
        ports.play(KEYS, 0, &[0xb0, 64, 127]);
        ports.take_events();
        app.switch(to);
        let events = ports.take_events();
        let place = |wanted: PortEvent| events.iter().position(|event| *event == wanted);
        let is_sent = |message: &[u8]| {
            let sent = PortEvent::Sent(REV2.to_owned(), message.to_vec());
            place(sent).unwrap_or_else(|| panic!("no {message:x?} in {events:x?}"))
        };
        let closed = place(PortEvent::OutputClosed(REV2.to_owned())).unwrap();
        let opened = place(PortEvent::OutputOpened(REV2.to_owned())).unwrap();
        assert!(is_sent(&[0x80 | channel, 40, 0]) < closed);
        assert!(is_sent(&[0xb0 | channel, 64, 0]) < closed);
        assert!(closed < opened);

        // Both synths are the selected one's own there: all of it is heard.
        ports.play(REV2, 0, &[0x90, 60, 100]);
        assert!(is_heard(&mut app));
        ports.play(REV2, 0, &[0x80, 60, 0]);
        assert_eq!(sent(&ports), []);
        ports.play(KEYS, 0, &[0xb0, 64, 0]);
        ports.play(KEYS, 0, &[0x80, 40, 0]);
        end(&mut app);
    }
}

#[test]
fn the_hardware_of_selkie_follows_the_panel_and_the_patches() {
    let (mut app, ports) = open(settings());
    select(&mut app, Selkie);
    ports.take_events();
    app.click("Init");
    let patch = Patch::default();
    let expected: Vec<_> = (FIRST_KNOB..)
        .zip(noctum_selkie::midi::KNOBS)
        .map(|(controller, id)| (controller, (patch.param(id) * 127.0).round() as u8))
        .chain([(68, 0)])
        .collect();
    assert_eq!(controllers(&ports), expected);
    // An echo has less detail than the patch, and is no turn of a knob.
    for (controller, value) in expected {
        ports.play(MICRO, 0, &[0xb2, controller, value]);
    }
    app.settle();
    assert_eq!(selkie_patch(&app), patch);
    assert_eq!(controllers(&ports), []);

    app.click("Legato");
    assert_eq!(controllers(&ports), [(68, 127)]);
    // A choice goes too: the list of the exciters, then one of them.
    app.click("Noise");
    app.click("Mallet");
    assert_eq!(controllers(&ports), [(12, 51)]);
    app.shortcut(Key::Z, false);
    app.shortcut(Key::Z, false);
    assert_eq!(controllers(&ports).last(), Some(&(68, 0)));

    // A knob of its own turns the panel, and is not told back.
    ports.play(MICRO, 0, &[0xb0, FIRST_KNOB, 127]);
    app.settle();
    assert_eq!(selkie_patch(&app).exciter.colour, 1.0);
    assert_eq!(controllers(&ports), []);

    // It gets all of it once more when it is back.
    ports.unplug(MICRO);
    settle_ports(&mut app);
    ports.plug(MICRO);
    settle_ports(&mut app);
    let again = controllers(&ports);
    assert_eq!(again.len(), 12, "{again:?}");
    assert_eq!(again[0], (FIRST_KNOB, 127));
    settle_ports(&mut app);
    assert_eq!(controllers(&ports), []);
}

#[test]
fn settings_has_the_output_of_the_selected_instrument() {
    let (mut app, _ports) = open(settings());
    // Only Hesper can be told how to treat the clock.
    for (kind, clock) in [(Hesper, true), (Selkie, false), (Hesper, true)] {
        select(&mut app, kind);
        app.click_bar("Settings");
        assert!(app.shows("Own Input"), "{kind:?}");
        assert_eq!(app.shows("MIDI Output Clock"), clock, "{kind:?}");
    }
}

fn open(settings: DesktopSettings) -> (Noctum, OfflinePorts) {
    let ports = OfflinePorts::install();
    for port in [KEYS, PADS, REV2, MICRO] {
        ports.plug(port);
    }
    let dir: TempDir = new_folder();
    SettingsFile::new(dir.path().join("desktop.json"), settings).save();
    (Noctum::open_with_ports(dir), ports)
}

/// Each instrument has its hardware, with an input of its own. Hesper's is on
/// channel 2 and Selkie's on channel 3.
fn settings() -> DesktopSettings {
    let mut settings = DesktopSettings::default();
    let midi = &mut settings.midi;
    for port in [KEYS, PADS, REV2, MICRO] {
        midi.add_input(port.to_owned());
    }
    midi.inputs[0].forward = true;
    midi.inputs[1].forward = true;
    midi.inputs[1].channel = Some(9);
    midi.clock_mode = MidiClockMode::Slave;
    midi.clock_source = Some(KEYS.to_owned());
    for (kind, channel) in [(Hesper, 1), (Selkie, 2)] {
        let output = midi.output_mut(kind.info().folder);
        output.port = Some(output_of(kind).to_owned());
        output.channel = channel;
        output.own_input = OwnInput::Port(output_of(kind).to_owned());
    }
    settings
}

fn output_of(kind: InstrumentKind) -> &'static str {
    match kind {
        Hesper => REV2,
        Selkie => MICRO,
        Talos => unreachable!("no hardware of its own yet"),
    }
}

fn select(app: &mut Noctum, kind: InstrumentKind) {
    if app.app.instrument.selected() != kind {
        app.switch(kind);
    }
}

/// Whether the engine plays.
fn is_heard(app: &mut Noctum) -> bool {
    app.play();
    app.play().peak > AUDIBLE
}

fn end(app: &mut Noctum) {
    let ended = (0..RELEASED_BY).any(|_| app.play().peak < AUDIBLE);
    assert!(ended, "a note is held");
}

/// Long enough for the app to look for its devices again.
fn settle_ports(app: &mut Noctum) {
    sleep(Duration::from_millis(550));
    app.settle();
}

fn sent(ports: &OfflinePorts) -> Vec<(String, Vec<u8>)> {
    let events = ports.take_events().into_iter();
    events
        .filter_map(|event| match event {
            PortEvent::Sent(port, message) => Some((port, message)),
            _ => None,
        })
        .collect()
}

/// What Selkie's hardware got, which is nothing but controllers on its channel.
fn controllers(ports: &OfflinePorts) -> Vec<(u8, u8)> {
    let sent = sent(ports).into_iter();
    sent.map(|(port, message)| match message[..] {
        [0xb2, controller, value] if port == MICRO => (controller, value),
        _ => panic!("{port} got {message:x?}"),
    })
    .collect()
}

fn selkie_patch(app: &Noctum) -> Patch {
    let Instrument::Selkie(selkie) = &*app.app.instrument else {
        panic!("Selkie is not selected");
    };
    selkie.patch()
}
