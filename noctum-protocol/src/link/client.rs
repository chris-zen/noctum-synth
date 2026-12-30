//! A host's end of the link: one request at a time, waiting for its answer.

use alloc::{string::String, vec::Vec};
use core::time::Duration;

use micropb::MessageEncode;

use crate::{
    format::{
        Address, Bank, Begin, Capabilities, Changed, Edit, Entry, Hello, Input, Outcome, Progress,
        Screen, Set, Settings, Status, Watch,
    },
    link::{
        ANY_DEVICE, Change, Code, DEFAULT_BODY, Frame, Kind, MAX_BODY, PROTOCOL, Place, body_of,
        device::Setting,
        diff::Param,
        message_of,
        screen::{Chunk, Control},
        transfer::{self, Answer, INDEX_BYTES, Receiver, WINDOW},
    },
};

/// Within the second after which a device drops a silent transfer.
const TIMEOUT: Duration = Duration::from_millis(300);
/// For an answer that the device may take a while to make.
const PATIENCE: Duration = Duration::from_millis(2000);
/// Times that silence or a gap is answered by sending again.
const RETRIES: usize = 4;

/// A way to a device, in whole SysEx messages.
pub trait Port {
    fn send(&mut self, message: &[u8]);

    /// The next message, or `None` if none came within `timeout`.
    fn receive(&mut self, timeout: Duration) -> Option<Vec<u8>>;
}

/// Why something asked of a device did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// No answer, or a transfer that broke off.
    Silent,
    /// The device says no.
    Refused(Code),
    /// The device and this host do not speak the same.
    Confused,
}

/// What a device that was subscribed to tells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Report {
    pub instrument: u8,
    pub revision: u32,
    pub change: Change,
}

pub struct Client<P: Port> {
    pub port: P,
    seq: u8,
    /// Bytes of a block's body that the device takes.
    body: usize,
    /// Slots in each instrument's banks, as the device said.
    slots: Vec<(u32, usize)>,
    /// Reports that came while an answer was waited for.
    reports: Vec<Report>,
}

impl<P: Port> Client<P> {
    pub fn new(port: P) -> Self {
        Self {
            port,
            seq: 0,
            body: DEFAULT_BODY,
            slots: Vec::new(),
            reports: Vec::new(),
        }
    }

    fn send(&mut self, instrument: u8, kind: Kind, body: Vec<u8>) {
        let frame = Frame {
            device: ANY_DEVICE,
            instrument,
            kind,
            seq: self.seq,
            body,
        };
        self.port.send(&frame.encode());
    }

    fn ask(&mut self, instrument: u8, kind: Kind, message: &impl MessageEncode) {
        self.seq = (self.seq + 1) & 0x7F;
        self.send(instrument, kind, body_of(message));
    }

    /// The next frame that answers the request made last.
    fn answer(&mut self, timeout: Duration) -> Option<Frame> {
        loop {
            let message = self.port.receive(timeout)?;
            match Frame::decode(&message) {
                Some(frame) if matches!(frame.kind, Kind::Edit | Kind::Changed) => {
                    self.keep(&frame);
                }
                // The screen that another host watches.
                Some(frame) if frame.kind == Kind::Screen => {}
                Some(frame) if frame.seq == self.seq => return Some(frame),
                _ => {}
            }
        }
    }

    pub fn hello(&mut self) -> Result<Capabilities, Failure> {
        let mut hello = Hello::default();
        hello.r#protocol = PROTOCOL.into();
        hello.r#max_body = MAX_BODY as u32;
        self.ask(0, Kind::Hello, &hello);
        let frame = self.answer(PATIENCE).ok_or(Failure::Silent)?;
        if frame.kind != Kind::Capabilities {
            return Err(Failure::Confused);
        }
        let capabilities: Capabilities = message_of(&frame.body).ok_or(Failure::Confused)?;
        self.body = (capabilities.r#max_body as usize).clamp(DEFAULT_BODY, MAX_BODY);
        self.slots = capabilities
            .r#instruments
            .iter()
            .map(|one| (one.r#id, one.r#slots as usize))
            .collect();
        Ok(capabilities)
    }

    /// The program at `place`.
    pub fn request(&mut self, instrument: u8, place: Place) -> Result<Vec<u8>, Failure> {
        let frame = self.start(instrument, Kind::Request, &place.address())?;
        let begin: Begin = match frame.kind {
            Kind::Begin => message_of(&frame.body).ok_or(Failure::Confused)?,
            _ => return Err(refusal(&frame)),
        };
        let mut receiver =
            Receiver::new(begin.r#length as usize, begin.r#crc, begin.r#block as usize)
                .ok_or(Failure::Confused)?;
        let progress = |next| {
            let mut progress = Progress::default();
            progress.r#next = next;
            body_of(&progress)
        };
        self.send(instrument, Kind::Ack, progress(0));
        let mut retries = 0;
        loop {
            let Some(frame) = self.answer(TIMEOUT) else {
                retries += 1;
                if retries > RETRIES {
                    return Err(Failure::Silent);
                }
                self.send(instrument, Kind::Nak, progress(receiver.next()));
                continue;
            };
            match frame.kind {
                Kind::Block => {
                    let before = receiver.next();
                    // A gap is asked for at the end of what the device sends.
                    if let Answer::Ack(next) = receiver.block(&frame.body) {
                        self.send(instrument, Kind::Ack, progress(next));
                    }
                    if receiver.next() > before {
                        retries = 0;
                    }
                }
                Kind::End => match receiver.finish() {
                    Ok(object) => return Ok(object.to_vec()),
                    Err(true) => return Err(Failure::Refused(Code::BadCrc)),
                    Err(false) => {
                        retries += 1;
                        if retries > RETRIES {
                            return Err(Failure::Silent);
                        }
                        self.send(instrument, Kind::Nak, progress(receiver.next()));
                    }
                },
                // The request was asked again and answered twice.
                Kind::Begin => {}
                _ => return Err(refusal(&frame)),
            }
        }
    }

    /// Puts a program at `place`.
    pub fn put(&mut self, instrument: u8, place: Place, object: &[u8]) -> Result<(), Failure> {
        let block = self.body - INDEX_BYTES;
        let count = transfer::blocks(object.len(), block);
        let mut begin = Begin::default();
        begin.set_address(place.address());
        begin.r#length = object.len() as u32;
        begin.r#crc = transfer::crc32(object);
        begin.r#block = block as u32;
        let accepted = self.start(instrument, Kind::Begin, &begin)?;
        if accepted.kind != Kind::Ack {
            return Err(refusal(&accepted));
        }
        // The first block not yet acknowledged.
        let mut next = 0;
        let mut retries = 0;
        while retries <= RETRIES {
            // Up to where the device answers.
            let window_end = (next / WINDOW + 1) * WINDOW;
            let end = count.min(window_end);
            for index in next..end {
                self.send(
                    instrument,
                    Kind::Block,
                    transfer::block_body(object, block, index),
                );
            }
            // The last window, unless it is a whole one, is answered after End.
            let whole = next < count && end == window_end;
            if !whole {
                self.send(instrument, Kind::End, Vec::new());
            }
            let to = loop {
                let Some(frame) = self.answer(if whole { TIMEOUT } else { PATIENCE }) else {
                    break None;
                };
                match frame.kind {
                    Kind::Outcome => return outcome(&frame),
                    Kind::Ack | Kind::Nak => {
                        let progress: Progress =
                            message_of(&frame.body).ok_or(Failure::Confused)?;
                        let to = progress.r#next as usize;
                        // Anything else is an answer that comes late.
                        if to > next || (frame.kind == Kind::Nak && to == next) {
                            break Some(to);
                        }
                    }
                    _ => return Err(Failure::Confused),
                }
            };
            match to {
                Some(to) if to > next => {
                    next = to.min(count);
                    retries = 0;
                }
                _ => retries += 1,
            }
        }
        Err(Failure::Silent)
    }

    /// Asks, again if need be, and gives the first answer.
    fn start(
        &mut self,
        instrument: u8,
        kind: Kind,
        message: &impl MessageEncode,
    ) -> Result<Frame, Failure> {
        self.ask(instrument, kind, message);
        for _ in 0..=RETRIES {
            if let Some(frame) = self.answer(PATIENCE) {
                return Ok(frame);
            }
            self.send(instrument, kind, body_of(message));
        }
        Err(Failure::Silent)
    }

    /// The slots of a bank: each one's name, and whether nothing is stored.
    pub fn list(&mut self, instrument: u8, bank: u8) -> Result<Vec<(String, bool)>, Failure> {
        for _ in 0..RETRIES {
            match self.list_once(instrument, bank) {
                Err(Failure::Silent) => {
                    // What is still on its way is of no use.
                    while self.port.receive(TIMEOUT).is_some() {}
                }
                listed => return listed,
            }
        }
        self.list_once(instrument, bank)
    }

    fn list_once(&mut self, instrument: u8, bank: u8) -> Result<Vec<(String, bool)>, Failure> {
        let mut message = Bank::default();
        message.r#bank = bank.into();
        self.ask(instrument, Kind::List, &message);
        let mut slots = Vec::new();
        loop {
            let frame = self.answer(PATIENCE).ok_or(Failure::Silent)?;
            match frame.kind {
                Kind::Entry => {
                    let entry: Entry = message_of(&frame.body).ok_or(Failure::Confused)?;
                    // One lost on the way would shift those after it.
                    if entry.r#slot as usize != slots.len() {
                        return Err(Failure::Silent);
                    }
                    slots.push((String::from(entry.r#name.as_str()), entry.r#empty));
                }
                // The last entries may be the ones lost.
                Kind::Outcome => {
                    outcome(&frame)?;
                    let count = self.slots.iter().find(|(id, _)| *id == instrument.into());
                    return match count {
                        Some(&(_, count)) if count != slots.len() => Err(Failure::Silent),
                        _ => Ok(slots),
                    };
                }
                _ => return Err(Failure::Confused),
            }
        }
    }

    /// Keeps the device's edit buffer in a slot.
    pub fn store(&mut self, instrument: u8, bank: u8, slot: u8) -> Result<(), Failure> {
        self.command(
            instrument,
            Kind::Store,
            Place::Stored { bank, slot }.address(),
        )
    }

    pub fn delete(&mut self, instrument: u8, bank: u8, slot: u8) -> Result<(), Failure> {
        self.command(
            instrument,
            Kind::Delete,
            Place::Stored { bank, slot }.address(),
        )
    }

    /// Asks to be told of changes for a few seconds, and says at which
    /// revision the device's reports are.
    pub fn subscribe(&mut self) -> Result<u32, Failure> {
        self.ask(0, Kind::Subscribe, &Address::default());
        let frame = self.answer(PATIENCE).ok_or(Failure::Silent)?;
        if frame.kind != Kind::Ack {
            return Err(refusal(&frame));
        }
        let progress: Progress = message_of(&frame.body).ok_or(Failure::Confused)?;
        Ok(progress.r#next)
    }

    /// Sets a value of the edit buffer. Nothing comes back.
    pub fn edit(&mut self, instrument: u8, param: Param) {
        let mut edit = Edit::default();
        edit.r#layer = param.layer.into();
        edit.r#position = param.position;
        edit.r#value = param.value;
        self.ask(instrument, Kind::Edit, &edit);
    }

    /// What the device has told, waiting `timeout` if it has told nothing.
    pub fn reports(&mut self, timeout: Duration) -> Vec<Report> {
        let mut wait = if self.reports.is_empty() {
            timeout
        } else {
            Duration::ZERO
        };
        while let Some(message) = self.port.receive(wait) {
            if let Some(frame) = Frame::decode(&message) {
                self.keep(&frame);
            }
            wait = Duration::ZERO;
        }
        core::mem::take(&mut self.reports)
    }

    fn keep(&mut self, frame: &Frame) {
        let report = |revision, change| Report {
            instrument: frame.instrument,
            revision,
            change,
        };
        match frame.kind {
            Kind::Edit => {
                if let Some(edit) = message_of::<Edit>(&frame.body) {
                    let param = Param {
                        layer: edit.r#layer as u8,
                        position: edit.r#position,
                        value: edit.r#value,
                    };
                    self.reports
                        .push(report(edit.r#revision, Change::Param(param)));
                }
            }
            Kind::Changed => {
                if let Some(changed) = message_of::<Changed>(&frame.body) {
                    self.reports
                        .push(report(changed.r#revision, Change::Program));
                }
            }
            _ => {}
        }
    }

    /// Does something to the front panel. Nothing comes back.
    pub fn input(&mut self, control: Control) {
        let mut input = Input::default();
        (input.r#control, input.r#encoder, input.r#amount) = control.numbers();
        self.ask(0, Kind::Input, &input);
    }

    /// Asks for the screen for a few seconds. Its pieces come to [`Self::screen`].
    pub fn watch(&mut self, all: bool) {
        let mut watch = Watch::default();
        watch.r#all = all;
        self.ask(0, Kind::Watch, &watch);
    }

    /// The next piece of the screen, waiting `timeout` for one.
    pub fn screen(&mut self, timeout: Duration) -> Option<Chunk> {
        loop {
            let message = self.port.receive(timeout)?;
            let Some(frame) = Frame::decode(&message) else {
                continue;
            };
            if frame.kind != Kind::Screen {
                continue;
            }
            let screen: Screen = message_of(&frame.body)?;
            return Some(Chunk {
                number: screen.r#number,
                top: screen.r#top as u16,
                offset: screen.r#offset,
                data: screen.r#data.to_vec(),
                last: screen.r#last,
            });
        }
    }

    pub fn settings(&mut self) -> Result<Settings, Failure> {
        self.query(Kind::AskSettings, Kind::Settings)
    }

    pub fn status(&mut self) -> Result<Status, Failure> {
        self.query(Kind::AskStatus, Kind::Status)
    }

    /// Changes one of the device's settings, which takes it a moment.
    pub fn set(&mut self, setting: &Setting) -> Result<(), Failure> {
        let mut set = Set::default();
        let (number, value, text) = setting.numbers();
        set.r#setting = number;
        set.r#value = value;
        let _ = set.r#text.push_str(text);
        self.ask(0, Kind::Set, &set);
        outcome(&self.answer(PATIENCE).ok_or(Failure::Silent)?)
    }

    fn query<M: micropb::MessageDecode + Default>(
        &mut self,
        ask: Kind,
        answer: Kind,
    ) -> Result<M, Failure> {
        self.ask(0, ask, &Address::default());
        let frame = self.answer(PATIENCE).ok_or(Failure::Silent)?;
        if frame.kind != answer {
            return Err(refusal(&frame));
        }
        message_of(&frame.body).ok_or(Failure::Confused)
    }

    pub fn select(&mut self, instrument: u8) -> Result<(), Failure> {
        self.ask(instrument, Kind::Select, &Address::default());
        outcome(&self.answer(PATIENCE).ok_or(Failure::Silent)?)
    }

    fn command(&mut self, instrument: u8, kind: Kind, address: Address) -> Result<(), Failure> {
        self.ask(instrument, kind, &address);
        outcome(&self.answer(PATIENCE).ok_or(Failure::Silent)?)
    }
}

fn outcome(frame: &Frame) -> Result<(), Failure> {
    let outcome: Outcome = match frame.kind {
        Kind::Outcome => message_of(&frame.body).ok_or(Failure::Confused)?,
        _ => return Err(Failure::Confused),
    };
    match Code::from_number(outcome.r#code) {
        Code::Ok => Ok(()),
        code => Err(Failure::Refused(code)),
    }
}

/// Why a frame came in place of the one expected.
fn refusal(frame: &Frame) -> Failure {
    match outcome(frame) {
        Err(failure) => failure,
        Ok(()) => Failure::Confused,
    }
}
