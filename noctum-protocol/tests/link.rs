//! The two ends of the link against each other, over a port that can lose and
//! damage messages.

use noctum_core::sequencer::PatternBank;
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use noctum_protocol::{
    format::{Capabilities, Header, Hesper, InstrumentInfo, Layer, Sound, Writer},
    link::{
        Change, Client, Code, Device, Failure, Frame, Kind, Place, Port, Server,
        device::Setting,
        diff::{Diff, Param, diff},
        file::{from_syx, to_syx},
        screen::{CHUNK, Chunk, Picture, Took, WIDTH, encode},
    },
};

/// A device that holds programs as bytes.
#[derive(Default)]
struct Memory {
    edit: Vec<u8>,
    slots: Vec<Vec<u8>>,
    writes: usize,
}

impl Device for Memory {
    fn capabilities(&mut self) -> Capabilities {
        let mut capabilities = Capabilities::default();
        let _ = capabilities.r#name.push_str("Memory");
        let mut instrument = InstrumentInfo::default();
        instrument.r#id = 1;
        instrument.r#slots = 128;
        let _ = capabilities.r#instruments.push(instrument);
        capabilities
    }

    fn read(&mut self, _: u8, place: Place) -> Result<Vec<u8>, Code> {
        match place {
            Place::EditBuffer => Ok(self.edit.clone()),
            Place::Stored { slot, .. } => self
                .slots
                .get(usize::from(slot))
                .cloned()
                .ok_or(Code::NotFound),
        }
    }

    fn write(&mut self, _: u8, place: Place, program: &[u8]) -> Result<(), Code> {
        self.writes += 1;
        match place {
            Place::EditBuffer => self.edit = program.to_vec(),
            Place::Stored { .. } => return Err(Code::ReadOnly),
        }
        Ok(())
    }

    fn list(&mut self, _: u8, _: u8) -> Result<Vec<(String, bool)>, Code> {
        Ok((0..128)
            .map(|slot| (format!("Slot {slot}"), slot > 1))
            .collect())
    }

    fn store(&mut self, _: u8, _: u8, _: u8) -> Result<(), Code> {
        self.slots.push(self.edit.clone());
        Ok(())
    }

    fn delete(&mut self, _: u8, _: u8, _: u8) -> Result<(), Code> {
        Err(Code::ReadOnly)
    }
}

/// What happens to a message on its way, by its number.
type Fault = fn(usize) -> Option<Damage>;

#[derive(Clone, Copy)]
enum Damage {
    Lose,
    Flip,
}

struct Wire {
    server: Server,
    device: Memory,
    back: VecDeque<Vec<u8>>,
    sent: usize,
    fault: Fault,
    now: u64,
}

impl Wire {
    fn damaged(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        self.sent += 1;
        let mut message = message.to_vec();
        match (self.fault)(self.sent) {
            None => Some(message),
            Some(Damage::Lose) => None,
            Some(Damage::Flip) => {
                let at = message.len() / 2;
                message[at] ^= 1;
                Some(message)
            }
        }
    }
}

impl Port for Wire {
    fn send(&mut self, message: &[u8]) {
        let Some(message) = self.damaged(message) else {
            return;
        };
        let mut answers = Vec::new();
        self.server
            .handle(&message, self.now, &mut self.device, &mut |answer| {
                answers.push(answer.to_vec())
            });
        for answer in answers {
            if let Some(answer) = self.damaged(&answer) {
                self.back.push_back(answer);
            }
        }
    }

    fn receive(&mut self, timeout: Duration) -> Option<Vec<u8>> {
        let next = self.back.pop_front();
        if next.is_none() {
            self.now += timeout.as_millis() as u64 / 4;
        }
        next
    }
}

fn client(fault: Fault) -> Client<Wire> {
    Client::new(Wire {
        server: Server::new(0),
        device: Memory::default(),
        back: VecDeque::new(),
        sent: 0,
        fault,
        now: 0,
    })
}

fn program(length: usize) -> Vec<u8> {
    (0..length).map(|i| (i * 31 % 251) as u8).collect()
}

#[test]
fn a_frame_comes_back_from_its_bytes() {
    let frame = Frame {
        device: 3,
        instrument: 2,
        kind: Kind::Block,
        seq: 9,
        body: program(100),
    };
    let bytes = frame.encode();
    assert!(bytes[1..bytes.len() - 1].iter().all(|&b| b < 0x80));
    assert_eq!(Frame::decode(&bytes), Some(frame));
}

#[test]
fn programs_of_every_size_go_and_come_back() {
    let mut client = client(|_| None);
    assert_eq!(client.hello().unwrap().r#name.as_str(), "Memory");
    for length in [1, 509, 510, 511, 4079, 4080, 4081, 20_000, 100_000] {
        let sent = program(length);
        client.put(1, Place::EditBuffer, &sent).unwrap();
        assert_eq!(client.port.device.edit, sent, "{length}");
        assert_eq!(client.request(1, Place::EditBuffer), Ok(sent), "{length}");
    }
    client.store(1, 0, 0).unwrap();
    assert_eq!(client.port.device.slots.len(), 1);
    assert_eq!(client.list(1, 0).unwrap().len(), 128);
}

#[test]
fn lost_and_damaged_messages_are_sent_again() {
    let faults: [Fault; 4] = [
        |n| (n % 11 == 0).then_some(Damage::Lose),
        |n| (n % 13 == 0).then_some(Damage::Flip),
        |n| (n == 5).then_some(Damage::Lose),
        |n| (n % 17 == 3).then_some(Damage::Lose),
    ];
    for (index, fault) in faults.into_iter().enumerate() {
        let mut client = client(fault);
        let sent = program(30_000);
        assert_eq!(client.put(1, Place::EditBuffer, &sent), Ok(()), "{index}");
        assert_eq!(client.port.device.edit, sent, "{index}");
        assert_eq!(client.request(1, Place::EditBuffer), Ok(sent), "{index}");
    }
}

/// Whichever one message is lost, the program arrives and the host knows.
#[test]
fn no_single_loss_is_noticed() {
    for lost in 1..80 {
        static LOST: AtomicUsize = AtomicUsize::new(0);
        LOST.store(lost, Ordering::Relaxed);
        let mut client = client(|n| (n == LOST.load(Ordering::Relaxed)).then_some(Damage::Lose));
        let sent = program(12_000);
        assert_eq!(client.put(1, Place::EditBuffer, &sent), Ok(()), "{lost}");
        assert_eq!(client.port.device.edit, sent, "{lost}");
        assert_eq!(client.request(1, Place::EditBuffer), Ok(sent), "{lost}");
    }
}

#[test]
fn a_listing_with_an_entry_lost_is_asked_again() {
    // An entry in the middle, the last one, and the outcome.
    for lost in [50, 131, 132] {
        static LOST: AtomicUsize = AtomicUsize::new(0);
        LOST.store(lost, Ordering::Relaxed);
        let mut client = client(|n| (n == LOST.load(Ordering::Relaxed)).then_some(Damage::Lose));
        client.hello().unwrap();
        assert_eq!(client.list(1, 0).unwrap().len(), 128, "{lost}");
    }
}

#[test]
fn a_transfer_that_breaks_off_changes_nothing() {
    let mut client = client(|n| (n > 20).then_some(Damage::Lose));
    client.port.device.edit = program(8);
    let failed = client.put(1, Place::EditBuffer, &program(30_000));
    assert_eq!(failed, Err(Failure::Silent));
    assert_eq!(client.port.device.edit, program(8));
    assert_eq!(client.port.device.writes, 0);
}

#[test]
fn what_the_device_refuses_is_told() {
    let mut client = client(|_| None);
    let stored = Place::Stored { bank: 0, slot: 0 };
    assert_eq!(
        client.put(1, stored, &program(10)),
        Err(Failure::Refused(Code::ReadOnly))
    );
    assert_eq!(
        client.request(1, stored),
        Err(Failure::Refused(Code::NotFound))
    );
    assert_eq!(
        client.delete(1, 0, 0),
        Err(Failure::Refused(Code::ReadOnly))
    );
}

#[test]
fn a_subscriber_is_told_of_changes_and_nobody_else() {
    let mut client = client(|_| None);
    let param = Param {
        layer: 1,
        position: 7,
        value: 0.5,
    };
    let tell = |wire: &mut Wire, change| {
        let back = &mut wire.back;
        wire.server.report(1, change, wire.now, &mut |frame| {
            back.push_back(frame.to_vec())
        });
    };
    tell(&mut client.port, Change::Program);
    assert!(client.reports(Duration::ZERO).is_empty());
    assert_eq!(client.subscribe(), Ok(0));
    tell(&mut client.port, Change::Param(param));
    tell(&mut client.port, Change::Program);
    let told: Vec<_> = client
        .reports(Duration::ZERO)
        .into_iter()
        .map(|report| (report.revision, report.change))
        .collect();
    assert_eq!(told, [(1, Change::Param(param)), (2, Change::Program)]);
    assert_eq!(client.subscribe(), Ok(2));
    client.port.now += 10_000;
    tell(&mut client.port, Change::Program);
    assert!(client.reports(Duration::ZERO).is_empty());
}

#[test]
fn a_standard_identity_request_is_answered() {
    let mut answers = Vec::new();
    let taken = Server::new(0).handle(
        &[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7],
        0,
        &mut Memory::default(),
        &mut |answer| answers.push(answer.to_vec()),
    );
    assert!(taken);
    assert_eq!(
        answers[0][..8],
        [0xF0, 0x7E, 0, 0x06, 0x02, 0x7D, 0x4E, 0x43]
    );
}

#[test]
fn a_syx_file_holds_a_program() {
    let sent = program(5_000);
    let place = Place::Stored { bank: 1, slot: 2 };
    let file = to_syx(3, place, &sent);
    assert_eq!(from_syx(&file), Some((3, place, sent)));
    assert_eq!(from_syx(&file[..file.len() - 1]), None);
}

#[test]
fn only_turned_values_are_told_apart_from_other_changes() {
    let program = |values: &[f32], name: &str| {
        let mut header = Header::default();
        header.r#instrument = 1;
        let _ = header.r#name.push_str(name);
        let mut bytes = Vec::new();
        let mut writer = Writer::new(&mut bytes, &header).unwrap();
        let mut sound = Hesper::default();
        for &value in values {
            sound.r#values.push(value).unwrap();
        }
        let mut layer = Layer::default();
        layer.r#sound = Some(Sound::Hesper(sound));
        writer.layer(&mut layer, &PatternBank::default()).unwrap();
        writer.finish().unwrap();
        bytes
    };
    let old = program(&[0.0, 1.0, 2.0], "a");
    assert_eq!(diff(&old, &old), Diff::Same);
    let turned = Param {
        layer: 0,
        position: 1,
        value: 0.25,
    };
    assert_eq!(
        diff(&old, &program(&[0.0, 0.25, 2.0], "a")),
        Diff::Params(vec![turned])
    );
    assert_eq!(diff(&old, &program(&[0.0, 0.25, 2.0], "b")), Diff::Program);
    assert_eq!(diff(&old, &program(&[0.0, 1.0], "a")), Diff::Program);
}

#[test]
fn a_picture_arrives_in_pieces_and_a_lost_one_shows() {
    let mut pixels = vec![0u8; WIDTH * 20 * 2];
    for (at, byte) in pixels.iter_mut().enumerate().take(4000) {
        *byte = (at / 3) as u8;
    }
    let runs = encode(&pixels);
    let chunks: Vec<Chunk> = runs
        .chunks(CHUNK)
        .enumerate()
        .map(|(index, data)| Chunk {
            number: index as u32,
            top: 40,
            offset: (index * CHUNK) as u32,
            data: data.to_vec(),
            last: (index + 1) * CHUNK >= runs.len(),
        })
        .collect();
    assert!(chunks.len() > 2);

    // Over the wire and back.
    let mut client = client(|_| None);
    for chunk in &chunks {
        let message = client.port.server.screen_message(chunk);
        client.port.back.push_back(message);
    }
    let mut picture = Picture::default();
    let mut took = Vec::new();
    while let Some(chunk) = client.screen(Duration::ZERO) {
        took.push(picture.take(&chunk));
    }
    assert_eq!(took.last(), Some(&Took::Band));
    assert_eq!(
        &picture.pixels()[40 * WIDTH * 2..][..pixels.len()],
        &pixels[..]
    );

    let mut picture = Picture::default();
    picture.take(&chunks[0]);
    assert_eq!(picture.take(&chunks[2]), Took::Lost);
}

#[test]
fn a_setting_out_of_range_is_refused() {
    let mut client = client(|_| None);
    assert_eq!(
        client.set(&Setting::Channel(17)),
        Err(Failure::Refused(Code::Unsupported))
    );
    assert_eq!(client.status(), Err(Failure::Refused(Code::Unsupported)));
}
