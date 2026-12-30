//! A device's end of the link.

use alloc::{string::String, vec::Vec};

use crate::{
    format::{
        Address, Bank, Begin, Capabilities, Changed, Edit, Entry, Hello, Input, Outcome, Progress,
        Screen, Set, Settings, Status, Watch,
    },
    link::{
        ANY_DEVICE, Code, DEFAULT_BODY, Frame, Kind, MAX_BODY, PROTOCOL, body_of,
        device::Setting,
        diff::Param,
        message_of,
        screen::{Chunk, Control},
        transfer::{self, Answer, INDEX_BYTES, Receiver, WINDOW},
    },
};

/// A transfer silent for this long is dropped.
const SILENCE_MS: u64 = 1000;
/// How long a subscription lasts unless renewed.
const SUBSCRIPTION_MS: u64 = 5000;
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
    /// A stored program from its bank and number as people count them, from 1.
    pub fn from_one(bank: &str, slot: &str) -> Option<Self> {
        let from_one = |part: &str| part.parse::<u8>().ok()?.checked_sub(1);
        Some(Self::Stored {
            bank: from_one(bank)?,
            slot: from_one(slot)?,
        })
    }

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

/// A change made on the device, to tell a subscriber of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Change {
    Param(Param),
    /// Anything that values do not tell: the edit buffer has to be asked for.
    Program,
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

    /// Sets a value of the edit buffer, as a turned knob does.
    fn edit(&mut self, _instrument: u8, _param: Param) -> Result<(), Code> {
        Err(Code::Unsupported)
    }

    fn settings(&mut self) -> Result<Settings, Code> {
        Err(Code::Unsupported)
    }

    fn set(&mut self, _setting: Setting) -> Result<(), Code> {
        Err(Code::Unsupported)
    }

    fn status(&mut self) -> Result<Status, Code> {
        Err(Code::Unsupported)
    }

    /// Does to the front panel what a host does.
    fn input(&mut self, _control: Control) -> Result<(), Code> {
        Err(Code::Unsupported)
    }

    /// A host wants the screen; `all` of it, or what changes from now on.
    fn watch(&mut self, _all: bool) -> Result<(), Code> {
        Err(Code::Unsupported)
    }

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
    /// Until when changes are told.
    subscribed: Option<u64>,
    revision: u32,
    /// Until when the screen is sent.
    mirrored: Option<u64>,
}

impl Server {
    pub fn new(device: u8) -> Self {
        Self {
            device,
            body: DEFAULT_BODY,
            incoming: None,
            outgoing: None,
            done: None,
            subscribed: None,
            revision: 0,
            mirrored: None,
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

    /// The number that the device answers to.
    pub fn set_device(&mut self, device: u8) {
        self.device = device;
    }

    /// Whether anyone wants to hear of changes.
    pub fn is_watched(&self, now_ms: u64) -> bool {
        self.subscribed.is_some_and(|until| now_ms < until)
    }

    /// Whether anyone wants to see the screen.
    pub fn is_mirrored(&self, now_ms: u64) -> bool {
        self.mirrored.is_some_and(|until| now_ms < until)
    }

    /// Whether a transfer is under way, which nothing else should slow.
    pub fn is_busy(&self) -> bool {
        self.incoming.is_some() || self.outgoing.is_some()
    }

    /// A piece of the screen, as a message.
    pub fn screen_message(&self, chunk: &Chunk) -> Vec<u8> {
        let mut screen = Screen::default();
        screen.r#number = chunk.number;
        screen.r#top = chunk.top.into();
        screen.r#offset = chunk.offset;
        let _ = screen.r#data.extend_from_slice(&chunk.data);
        screen.r#last = chunk.last;
        let frame = Frame {
            device: self.device,
            instrument: 0,
            kind: Kind::Screen,
            seq: 0,
            body: body_of(&screen),
        };
        frame.encode()
    }

    /// Tells a subscriber of a change.
    pub fn report(
        &mut self,
        instrument: u8,
        change: Change,
        now_ms: u64,
        out: &mut impl FnMut(&[u8]),
    ) {
        if !self.is_watched(now_ms) {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        let (kind, body) = match change {
            Change::Param(param) => {
                let mut edit = Edit::default();
                edit.r#revision = self.revision;
                edit.r#layer = param.layer.into();
                edit.r#position = param.position;
                edit.r#value = param.value;
                (Kind::Edit, body_of(&edit))
            }
            Change::Program => {
                let mut changed = Changed::default();
                changed.r#revision = self.revision;
                (Kind::Changed, body_of(&changed))
            }
        };
        let frame = Frame {
            device: self.device,
            instrument,
            kind,
            seq: 0,
            body,
        };
        out(&frame.encode());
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
            Kind::Subscribe => {
                self.subscribed = Some(now + SUBSCRIPTION_MS);
                // Where the reports are, for the host to see a lost one.
                let mut progress = Progress::default();
                progress.r#next = self.revision;
                reply(Kind::Ack, body_of(&progress));
            }
            // Not answered, unless it cannot be done.
            Kind::Edit => {
                let edit: Option<Edit> = message_of(&frame.body);
                let param = edit.and_then(|edit| {
                    Some(Param {
                        layer: u8::try_from(edit.r#layer).ok()?,
                        position: edit.r#position,
                        value: edit.r#value,
                    })
                });
                let result = param
                    .ok_or(Code::Unsupported)
                    .and_then(|param| device.edit(frame.instrument, param));
                if let Err(code) = result {
                    reply(Kind::Outcome, outcome(code));
                }
            }
            // Neither is answered, unless it cannot be done: a host that only
            // watches must not get replies that another one waits for.
            Kind::Input => {
                let result = message_of(&frame.body)
                    .and_then(|input: Input| {
                        Control::from_numbers(input.r#control, input.r#encoder, input.r#amount)
                    })
                    .ok_or(Code::Unsupported)
                    .and_then(|control| device.input(control));
                if let Err(code) = result {
                    reply(Kind::Outcome, outcome(code));
                }
            }
            Kind::Watch => {
                let watch: Watch = message_of(&frame.body).unwrap_or_default();
                match device.watch(watch.r#all) {
                    Ok(()) => self.mirrored = Some(now + SUBSCRIPTION_MS),
                    Err(code) => reply(Kind::Outcome, outcome(code)),
                }
            }
            Kind::AskSettings => match device.settings() {
                Ok(settings) => reply(Kind::Settings, body_of(&settings)),
                Err(code) => reply(Kind::Outcome, outcome(code)),
            },
            Kind::AskStatus => match device.status() {
                Ok(status) => reply(Kind::Status, body_of(&status)),
                Err(code) => reply(Kind::Outcome, outcome(code)),
            },
            Kind::Set => {
                let setting = message_of(&frame.body).and_then(|set: Set| {
                    Setting::from_numbers(set.r#setting, set.r#value, &set.r#text)
                });
                let result = setting.ok_or(Code::Unsupported).and_then(|setting| {
                    let number = match setting {
                        Setting::Device(number) => Some(number),
                        _ => None,
                    };
                    device.set(setting)?;
                    Ok(number)
                });
                reply(Kind::Outcome, outcome(result.err().unwrap_or(Code::Ok)));
                if let Ok(Some(number)) = result {
                    self.device = number;
                }
            }
            Kind::Settings | Kind::Status => {}
            Kind::Screen => {}
            Kind::Changed => {}
            // Answers meant for a host.
            Kind::Outcome | Kind::Capabilities | Kind::Entry => {}
            Kind::Unknown(..) => reply(Kind::Outcome, outcome(Code::Unsupported)),
        }
    }
}
