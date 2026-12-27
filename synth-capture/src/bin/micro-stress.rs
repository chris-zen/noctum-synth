//! Adversarial USB-MIDI load for a Noctum Micro, with a stuck-note check.
//!
//! Sends one scenario as fast as the USB link accepts it, waits for release
//! tails, then records the device's USB audio and reports its level. A level
//! well above the noise floor after every note was released means a stuck note.
//! Leave four seconds between two runs: macOS keeps the capture open for a while,
//! and a capture opened after that replays what the last one had still buffered.
//!
//! usage: micro-stress <scenario> [--repeat N] [--settle-ms MS] [--device SUBSTR] [--syx FILE]
//!     [--bank N] [--program N]
//! scenarios: release-flood, sustain-flood, bend-flood, nrpn-dump, patch-flood, silence,
//! hold, panic, clock, program, chimera-save
//!
//! `hold` strikes a note and leaves it down, so that the level shows whether the
//! device is heard at all; `panic` ends it with All Sound Off. `clock` sends MIDI
//! clock at 150 beats per minute for four seconds under a held key.
//!
//! `program` chooses `--program` of `--bank`. `chimera-save` asks the Chimera
//! firmware to store its sound in the user slot `--program`: this writes to the
//! flash if that firmware was built to.
//!
//! `patch-flood` holds a chord and sends 32 Program Edit Buffer dumps made from
//! the Program Data dumps in `--syx` (RAM only: nothing is written to flash).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use midir::{MidiOutput, MidiOutputConnection};

const DEFAULT_DEVICE: &str = "Noctum";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scenario = args.first().cloned().unwrap_or_else(|| usage());
    let option = |name: &str| {
        args.iter()
            .position(|arg| arg == name)
            .and_then(|index| args.get(index + 1))
            .cloned()
    };
    let repeat: usize = option("--repeat").map_or(1, |value| value.parse().expect("--repeat"));
    let settle = Duration::from_millis(
        option("--settle-ms").map_or(3_000, |value| value.parse().expect("--settle-ms")),
    );
    let device = option("--device").unwrap_or_else(|| DEFAULT_DEVICE.to_string());
    let syx = option("--syx");
    let number = |name: &str| -> u8 {
        let number = option(name).map_or(0, |value| value.parse().expect(name));
        assert!(number < 128, "{name} is 0 to 127");
        number
    };
    let (bank, program) = (number("--bank"), number("--program"));

    let mut midi = open_midi(&device);
    let started = Instant::now();
    let mut messages = 0usize;
    for _ in 0..repeat {
        messages += match scenario.as_str() {
            "release-flood" => release_flood(&mut midi),
            "sustain-flood" => sustain_flood(&mut midi),
            "bend-flood" => bend_flood(&mut midi),
            "nrpn-dump" => nrpn_dump(&mut midi),
            "patch-flood" => patch_flood(&mut midi, syx.as_deref().unwrap_or_else(|| usage())),
            "silence" => 0,
            "hold" => send(&mut midi, &[0x90, 48, 100]),
            "panic" => send(&mut midi, &[0xb0, 120, 0]),
            "clock" => clock(&mut midi),
            "program" => {
                send(&mut midi, &[0xb0, 0, bank])
                    + send(&mut midi, &[0xb0, 32, 0])
                    + send(&mut midi, &[0xc0, program])
            }
            "chimera-save" => send(&mut midi, &[0xf0, 0x7d, 0x43, 0x48, 0x01, program, 0xf7]),
            _ => usage(),
        };
    }
    let sent_in = started.elapsed();
    std::thread::sleep(settle);
    let (left, right) = record_rms(&device, Duration::from_secs(1));
    println!(
        "scenario={scenario} repeat={repeat} messages={messages} send_ms={} settle_ms={} rms_dbfs_left={:.1} rms_dbfs_right={:.1}",
        sent_in.as_millis(),
        settle.as_millis(),
        dbfs(left),
        dbfs(right)
    );
}

fn usage() -> ! {
    eprintln!(
        "usage: micro-stress <release-flood|sustain-flood|bend-flood|nrpn-dump|patch-flood|silence|hold|panic|clock|program|chimera-save> [--repeat N] [--settle-ms MS] [--device SUBSTR] [--syx FILE] [--bank N] [--program N]"
    );
    std::process::exit(2)
}

fn open_midi(device: &str) -> MidiOutputConnection {
    let output = MidiOutput::new("micro-stress").expect("CoreMIDI client");
    let ports = output.ports();
    let port = ports
        .iter()
        .find(|port| {
            output
                .port_name(port)
                .is_ok_and(|name| name.contains(device))
        })
        .unwrap_or_else(|| panic!("no MIDI output containing `{device}`"));
    output
        .connect(port, "micro-stress")
        .expect("connect MIDI output")
}

fn send(midi: &mut MidiOutputConnection, bytes: &[u8]) -> usize {
    midi.send(bytes).expect("MIDI send");
    1
}

fn clock(midi: &mut MidiOutputConnection) -> usize {
    const TICKS: u32 = 240;
    let mut sent = send(midi, &[0x90, 48, 100]);
    let started = Instant::now();
    for tick in 0..TICKS {
        let due = started + Duration::from_micros(u64::from(tick) * 16_667);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        sent += send(midi, &[0xf8]);
    }
    sent + send(midi, &[0x80, 48, 0])
}

/// Chords struck and released with bend and pressure interleaved, no pauses.
fn release_flood(midi: &mut MidiOutputConnection) -> usize {
    let mut sent = 0;
    for round in 0..200u32 {
        let root = 48 + (round % 24) as u8;
        for offset in [0, 4, 7, 11] {
            sent += send(midi, &[0x90, root + offset, 100]);
        }
        for step in 0..12u32 {
            let bend = (round * 97 + step * 1_301) % 16_384;
            sent += send(midi, &[0xe0, (bend & 0x7f) as u8, (bend >> 7) as u8]);
            sent += send(midi, &[0xd0, (step * 10) as u8]);
        }
        for offset in [0, 4, 7, 11] {
            // Alternate the two release forms.
            if round % 2 == 0 {
                sent += send(midi, &[0x80, root + offset, 0]);
            } else {
                sent += send(midi, &[0x90, root + offset, 0]);
            }
        }
    }
    sent += send(midi, &[0xe0, 0, 64]);
    sent
}

/// Notes played under the pedal, then the pedal released behind a bend burst.
fn sustain_flood(midi: &mut MidiOutputConnection) -> usize {
    let mut sent = send(midi, &[0xb0, 64, 127]);
    for note in 40..88u8 {
        sent += send(midi, &[0x90, note, 90]);
        sent += send(midi, &[0x80, note, 0]);
    }
    for step in 0..400u32 {
        let bend = (step * 523) % 16_384;
        sent += send(midi, &[0xe0, (bend & 0x7f) as u8, (bend >> 7) as u8]);
    }
    for note in 40..72u8 {
        sent += send(midi, &[0x90, note, 90]);
    }
    sent += send(midi, &[0xb0, 64, 0]);
    for note in 40..72u8 {
        sent += send(midi, &[0x80, note, 0]);
    }
    sent += send(midi, &[0xe0, 0, 64]);
    sent
}

/// A 14-bit bend and mod-wheel stream while a chord is held, then released.
fn bend_flood(midi: &mut MidiOutputConnection) -> usize {
    let mut sent = 0;
    for note in [60, 64, 67, 71] {
        sent += send(midi, &[0x90, note, 100]);
    }
    for step in 0..4_000u32 {
        let bend = (step * 37) % 16_384;
        sent += send(midi, &[0xe0, (bend & 0x7f) as u8, (bend >> 7) as u8]);
        sent += send(midi, &[0xb0, 1, (step % 128) as u8]);
    }
    for note in [60, 64, 67, 71] {
        sent += send(midi, &[0x80, note, 0]);
    }
    sent += send(midi, &[0xe0, 0, 64]);
    sent += send(midi, &[0xb0, 1, 0]);
    sent
}

/// Every Rev2 layer A/B program parameter as NRPN, as an editor sends a patch.
fn nrpn_dump(midi: &mut MidiOutputConnection) -> usize {
    let mut sent = 0;
    for base in [0u16, 2_048] {
        for parameter in 0..=170u16 {
            let number = base + parameter;
            let value = 0u16;
            sent += send(midi, &[0xb0, 99, (number >> 7) as u8]);
            sent += send(midi, &[0xb0, 98, (number & 0x7f) as u8]);
            sent += send(midi, &[0xb0, 6, (value >> 7) as u8]);
            sent += send(midi, &[0xb0, 38, (value & 0x7f) as u8]);
        }
    }
    sent
}

/// Program changes while a chord sounds, each one a Program Edit Buffer dump.
fn patch_flood(midi: &mut MidiOutputConnection, syx: &str) -> usize {
    let bytes = std::fs::read(syx).expect("read --syx file");
    let programs: Vec<Vec<u8>> = bytes
        .split_inclusive(|byte| *byte == 0xf7)
        .filter(|message| message.len() > 6 && message[..4] == [0xf0, 0x01, 0x2f, 0x02])
        .take(32)
        .map(|message| {
            // Program Data: F0 01 2F 02 bank program data… F7 → Edit Buffer: F0 01 2F 03 data… F7.
            let mut edit = std::vec![0xf0, 0x01, 0x2f, 0x03];
            edit.extend_from_slice(&message[6..]);
            edit
        })
        .collect();
    assert!(!programs.is_empty(), "no Rev2 Program Data dumps in {syx}");
    let mut sent = 0;
    for note in [48, 55, 60, 64] {
        sent += send(midi, &[0x90, note, 100]);
    }
    for program in &programs {
        sent += send(midi, program);
        std::thread::sleep(Duration::from_millis(60));
    }
    for note in [48, 55, 60, 64] {
        sent += send(midi, &[0x80, note, 0]);
    }
    sent
}

fn record_rms(device: &str, duration: Duration) -> (f64, f64) {
    let host = cpal::default_host();
    let input = host
        .input_devices()
        .expect("audio input devices")
        .find(|candidate| {
            candidate
                .description()
                .is_ok_and(|description| description.name().contains(device))
        })
        .unwrap_or_else(|| panic!("no audio input containing `{device}`"));
    let config = input.default_input_config().expect("input config");
    let channels = usize::from(config.channels());
    let sums = Arc::new(Mutex::new((0.0f64, 0.0f64, 0usize)));
    let writer = Arc::clone(&sums);
    let stream = input
        .build_input_stream(
            config.config(),
            move |data: &[f32], _| {
                let mut sums = writer.lock().unwrap();
                for frame in data.chunks(channels) {
                    let left = f64::from(frame[0]);
                    let right = f64::from(*frame.get(1).unwrap_or(&frame[0]));
                    sums.0 += left * left;
                    sums.1 += right * right;
                    sums.2 += 1;
                }
            },
            |error| eprintln!("audio input error: {error}"),
            None,
        )
        .expect("build input stream (device must offer f32)");
    stream.play().expect("start input");
    // Let the device stream prime before measuring.
    std::thread::sleep(Duration::from_millis(300));
    *sums.lock().unwrap() = (0.0, 0.0, 0);
    std::thread::sleep(duration);
    drop(stream);
    let (left, right, frames) = *sums.lock().unwrap();
    let frames = frames.max(1) as f64;
    ((left / frames).sqrt(), (right / frames).sqrt())
}

fn dbfs(rms: f64) -> f64 {
    20.0 * rms.max(1e-9).log10()
}
