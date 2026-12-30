//! A device's end of the link.

use alloc::{string::String, vec::Vec};

use crate::{
    format::{Address, Bank, Begin, Capabilities, Entry, Hello, Outcome, Progress},
    link::{
        ANY_DEVICE, Code, DEFAULT_BODY, Frame, Kind, MAX_BODY, PROTOCOL, body_of, message_of,
        transfer::{self, Answer, INDEX_BYTES, Receiver, WINDOW},
    },
};

/// A transfer silent for this long is dropped.
const SILENCE_MS: u64 = 1000;
pub(crate) const EDIT_BUFFER: u32 = 1;
pub(crate) const STORED: u32 = 2;

/// Where an object is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// What plays now.
    EditBuffer,
    Stored {
        bank: u8,
        slot: u8,
    },
}

impl Place {
    pub(crate) fn of(address: Option<&Address>) -> Option<Self> {
        let address = address?;
        match address.r#place {
            EDIT_BUFFER => Some(Self::EditBuffer),
            STORED => Some(Self::Stored {
                bank: u8::try_from(address.r#bank).ok()?,
                slot: u8::try_from(address.r#slot).ok()?,
            }),
            _ => None,
        }
    }

    pub(crate) fn address(self) -> Address {
        let mut address = Address::default();
        match self {
            Self::EditBuffer => address.r#place = EDIT_BUFFER,
            Self::Stored { bank, slot } => {
                address.r#place = STORED;
                address.r#bank = bank.into();
                address.r#slot = slot.into();
            }
        }
        address
    }
}

/// What a device does for the link. A program is bytes in the preset format.
pub trait Device {
    /// Its name, what it plays and what it holds. The protocol and the frame
    /// size are filled in by the server.
    fn capabilities(&mut self) -> Capabilities;

    fn read(&mut self, instrument: u8, place: Place) -> Result<Vec<u8>, Code>;

    /// Takes a whole program. It changes nothing unless it can take all of it.
    fn write(&mut self, instrument: u8, place: Place, program: &[u8]) -> Result<(), Code>;

    /// The slots of a bank: each one's name, and whether nothing is stored.
    fn list(&mut self, instrument: u8, bank: u8) -> Result<Vec<(String, bool)>, Code>;

    /// Keeps the edit buffer in a slot.
    fn store(&mut self, instrument: u8, bank: u8, slot: u8) -> Result<(), Code>;

    fn delete(&mut self, instrument: u8, bank: u8, slot: u8) -> Result<(), Code>;

    /// Plays an instrument. A device with one only has nothing to choose.
    fn select(&mut self, _instrument: u8) -> Result<(), Code> {
        Err(Code::Unsupported)
    }
}

struct Incoming {
    receiver: Receiver,
    instrument: u8,
    place: Place,
    seq: u8,
    heard: u64,
}

struct Outgoing {
    object: Vec<u8>,
    instrument: u8,
    seq: u8,
    block: usize,
    heard: u64,
}

/// A device's end of the link. It takes one transfer each way at a time.
pub struct Server {
    device: u8,
    /// What the host takes.
    body: usize,
    incoming: Option<Incoming>,
    outgoing: Option<Outgoing>,
    /// The last transfer that ended, to say its outcome again if it was lost.
    done: Option<(u8, u8, Code)>,
}

impl Server {
    pub fn new(device: u8) -> Self {
        Self {
            device,
            body: DEFAULT_BODY,
            incoming: None,
            outgoing: None,
            done: None,
        }
    }

    /// Takes one whole SysEx message and passes what it answers to `out`.
    /// Whether it was one for the link.
    pub fn handle(
        &mut self,
        message: &[u8],
        now_ms: u64,
        device: &mut impl Device,
        out: &mut impl FnMut(&[u8]),
    ) -> bool {
        if let Some(reply) = self.identity(message) {
            out(&reply);
            return true;
        }
        let Some(frame) = Frame::decode(message) else {
            return false;
        };
        if frame.device != self.device && frame.device != ANY_DEVICE {
            return true;
        }
        self.drop_silent(now_ms);
        self.take(&frame, now_ms, device, out);
        true
    }

    /// The reply to the standard Identity Request.
    fn identity(&self, message: &[u8]) -> Option<[u8; 15]> {
        let [0xF0, 0x7E, to, 0x06, 0x01, 0xF7] = *message else {
            return None;
        };
        (to == self.device || to == ANY_DEVICE).then_some([
            0xF0,
            0x7E,
            self.device,
            0x06,
            0x02,
            0x7D,
            0x4E,
            0x43,
            0,
            0,
            PROTOCOL,
            0,
            0,
            0,
            0xF7,
        ])
    }

    fn drop_silent(&mut self, now: u64) {
        let silent = |heard: u64| now.saturating_sub(heard) > SILENCE_MS;
        if self.incoming.as_ref().is_some_and(|t| silent(t.heard)) {
            self.incoming = None;
        }
        if self.outgoing.as_ref().is_some_and(|t| silent(t.heard)) {
            self.outgoing = None;
        }
    }

    fn take(
        &mut self,
        frame: &Frame,
        now: u64,
        device: &mut impl Device,
        out: &mut impl FnMut(&[u8]),
    ) {
        let mine = self.device;
        let mut reply = |kind, body| {
            let reply = Frame {
                device: mine,
                instrument: frame.instrument,
                kind,
                seq: frame.seq,
                body,
            };
            out(&reply.encode());
        };
        let outcome = |code: Code| {
            let mut outcome = Outcome::default();
            outcome.r#code = code.number();
            body_of(&outcome)
        };
        let done = |result: Result<(), Code>| outcome(result.err().unwrap_or(Code::Ok));
        match frame.kind {
            Kind::Hello => {
                let hello: Hello = message_of(&frame.body).unwrap_or_default();
                self.body = (hello.r#max_body as usize).clamp(DEFAULT_BODY, MAX_BODY);
                let mut capabilities = device.capabilities();
                capabilities.r#protocol = PROTOCOL.into();
                capabilities.r#max_body = MAX_BODY as u32;
                reply(Kind::Capabilities, body_of(&capabilities));
            }
            Kind::Request => {
                let address: Option<Address> = message_of(&frame.body);
                let Some(place) = Place::of(address.as_ref()) else {
                    return reply(Kind::Outcome, outcome(Code::Unsupported));
                };
                match device.read(frame.instrument, place) {
                    Ok(object) => {
                        let block = self.body - INDEX_BYTES;
                        let mut begin = Begin::default();
                        begin.set_address(place.address());
                        begin.r#length = object.len() as u32;
                        begin.r#crc = transfer::crc32(&object);
                        begin.r#block = block as u32;
                        reply(Kind::Begin, body_of(&begin));
                        self.outgoing = Some(Outgoing {
                            object,
                            instrument: frame.instrument,
                            seq: frame.seq,
                            block,
                            heard: now,
                        });
                    }
                    Err(code) => reply(Kind::Outcome, outcome(code)),
                }
            }
            // The host asks for the next blocks of what it requested.
            Kind::Ack | Kind::Nak => {
                let progress: Option<Progress> = message_of(&frame.body);
                let (Some(progress), Some(sending)) = (progress, self.outgoing.as_mut()) else {
                    return;
                };
                if (sending.instrument, sending.seq) != (frame.instrument, frame.seq) {
                    return;
                }
                sending.heard = now;
                let count = transfer::blocks(sending.object.len(), sending.block);
                let next = progress.r#next as usize;
                for index in next..count.min(next + WINDOW) {
                    let body = transfer::block_body(&sending.object, sending.block, index);
                    reply(Kind::Block, body);
                }
                if next + WINDOW >= count {
                    reply(Kind::End, Vec::new());
                }
            }
            Kind::Begin => {
                let begin: Option<Begin> = message_of(&frame.body);
                let taken = begin.and_then(|begin| {
                    let place = Place::of(begin.address())?;
                    let receiver = Receiver::new(
                        begin.r#length as usize,
                        begin.r#crc,
                        begin.r#block as usize,
                    )?;
                    Some((place, receiver))
                });
                let Some((place, receiver)) = taken else {
                    return reply(Kind::Outcome, outcome(Code::NoRoom));
                };
                self.done = None;
                self.incoming = Some(Incoming {
                    receiver,
                    instrument: frame.instrument,
                    place,
                    seq: frame.seq,
                    heard: now,
                });
                reply(Kind::Ack, body_of(&Progress::default()));
            }
            Kind::Block | Kind::End => {
                let Some(taking) = self
                    .incoming
                    .as_mut()
                    .filter(|t| (t.instrument, t.seq) == (frame.instrument, frame.seq))
                else {
                    if frame.kind == Kind::End {
                        let code = self
                            .done
                            .filter(|&(i, s, _)| (i, s) == (frame.instrument, frame.seq))
                            .map_or(Code::NotFound, |(.., code)| code);
                        reply(Kind::Outcome, outcome(code));
                    }
                    return;
                };
                taking.heard = now;
                let progress = |next| {
                    let mut progress = Progress::default();
                    progress.r#next = next;
                    body_of(&progress)
                };
                if frame.kind == Kind::Block {
                    match taking.receiver.block(&frame.body) {
                        Answer::Nothing => {}
                        Answer::Ack(next) => reply(Kind::Ack, progress(next)),
                        Answer::Nak(next) => reply(Kind::Nak, progress(next)),
                    }
                    return;
                }
                let result = match taking.receiver.finish() {
                    Ok(object) => device.write(taking.instrument, taking.place, object),
                    Err(true) => Err(Code::BadCrc),
                    Err(false) => {
                        let next = taking.receiver.next();
                        return reply(Kind::Nak, progress(next));
                    }
                };
                self.incoming = None;
                let code = result.err().unwrap_or(Code::Ok);
                self.done = Some((frame.instrument, frame.seq, code));
                reply(Kind::Outcome, outcome(code));
            }
            Kind::List => {
                let bank: Bank = message_of(&frame.body).unwrap_or_default();
                let listed = u8::try_from(bank.r#bank)
                    .map_err(|_| Code::NotFound)
                    .and_then(|bank| device.list(frame.instrument, bank));
                match listed {
                    Ok(slots) => {
                        for (slot, (name, empty)) in slots.into_iter().enumerate() {
                            let mut entry = Entry::default();
                            entry.r#bank = bank.r#bank;
                            entry.r#slot = slot as u32;
                            entry.r#empty = empty;
                            for char in name.chars() {
                                if entry.r#name.push(char).is_err() {
                                    break;
                                }
                            }
                            reply(Kind::Entry, body_of(&entry));
                        }
                        reply(Kind::Outcome, outcome(Code::Ok));
                    }
                    Err(code) => reply(Kind::Outcome, outcome(code)),
                }
            }
            Kind::Store | Kind::Delete => {
                let address: Option<Address> = message_of(&frame.body);
                let result = match Place::of(address.as_ref()) {
                    Some(Place::Stored { bank, slot }) if frame.kind == Kind::Store => {
                        device.store(frame.instrument, bank, slot)
                    }
                    Some(Place::Stored { bank, slot }) => {
                        device.delete(frame.instrument, bank, slot)
                    }
                    _ => Err(Code::Unsupported),
                };
                reply(Kind::Outcome, done(result));
            }
            Kind::Select => reply(Kind::Outcome, done(device.select(frame.instrument))),
            // Answers meant for a host.
            Kind::Outcome | Kind::Capabilities | Kind::Entry => {}
            Kind::Unknown(..) => reply(Kind::Outcome, outcome(Code::Unsupported)),
        }
    }
}
