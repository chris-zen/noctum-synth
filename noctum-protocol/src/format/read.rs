use micropb::MessageDecode;
use noctum_core::sequencer::{BankEdit, PatternBank};

use crate::{
    format::{
        End, Error, FORMAT, Header, Layer, MAGIC, PROGRAM, PatternMessage, RECORD_BYTES, Row,
        crc::Crc32, kind,
    },
    pattern,
};

const PREFIX: usize = MAGIC.len() + 2;
/// The tag and the longest length of a record that fits.
const RECORD_HEAD: usize = 3;

/// What of a program a reader left out. It must not save over a program that it
/// did not read whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Omissions {
    pub layers: bool,
    pub patterns: bool,
    pub rows: bool,
    pub steps: bool,
    /// A setting that the instrument does not have, or a kind of record that
    /// this build does not know.
    pub settings: bool,
}

impl Omissions {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// What a program is read into. A layer counts from 0.
pub trait Target {
    fn header(&mut self, header: &Header) -> Result<(), Error>;

    /// Takes a layer. `false` leaves it and its patterns out.
    fn layer(
        &mut self,
        index: usize,
        layer: &Layer,
        omissions: &mut Omissions,
    ) -> Result<bool, Error>;

    /// The patterns of a layer that was taken.
    fn patterns(&mut self, index: usize) -> Option<&mut PatternBank>;
}

/// The id of the instrument whose program this is.
pub fn instrument(bytes: &[u8]) -> Result<u32, Error> {
    struct Id(u32);
    impl Target for Id {
        fn header(&mut self, header: &Header) -> Result<(), Error> {
            self.0 = header.r#instrument;
            Ok(())
        }

        fn layer(&mut self, _: usize, _: &Layer, _: &mut Omissions) -> Result<bool, Error> {
            Ok(false)
        }

        fn patterns(&mut self, _: usize) -> Option<&mut PatternBank> {
            None
        }
    }
    let mut id = Id(0);
    read(bytes, &mut id)?;
    Ok(id.0)
}

/// Reads a whole program. On an error, what `target` holds is not a program.
pub fn read(bytes: &[u8], target: &mut impl Target) -> Result<Omissions, Error> {
    let mut decoder = Decoder::new();
    decoder.push(bytes, target)?;
    decoder.finish()
}

/// Reads a program that arrives in pieces of any size.
pub struct Decoder {
    buffer: heapless::Vec<u8, { RECORD_BYTES + RECORD_HEAD }>,
    crc: Crc32,
    started: bool,
    header: bool,
    ended: bool,
    /// Layers seen so far.
    layers: usize,
    /// Whether the last layer was taken.
    taken: bool,
    /// The last pattern of that layer, if it has room for it.
    pattern: Option<u8>,
    /// Whether the last row has room, for the records that go on with it.
    row: bool,
    omissions: Omissions,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub const fn new() -> Self {
        Self {
            buffer: heapless::Vec::new(),
            crc: Crc32::new(),
            started: false,
            header: false,
            ended: false,
            layers: 0,
            taken: false,
            pattern: None,
            row: false,
            omissions: Omissions {
                layers: false,
                patterns: false,
                rows: false,
                steps: false,
                settings: false,
            },
        }
    }

    pub fn push(&mut self, mut bytes: &[u8], target: &mut impl Target) -> Result<(), Error> {
        while !bytes.is_empty() {
            if self.ended {
                return Err(Error::Damaged);
            }
            let wanted = self.wanted()?;
            let (head, rest) = bytes.split_at(bytes.len().min(wanted - self.buffer.len()));
            self.buffer
                .extend_from_slice(head)
                .map_err(|_| Error::Full)?;
            bytes = rest;
            // A longer length may show only now.
            if self.buffer.len() == self.wanted()? {
                self.take(target)?;
                self.buffer.clear();
            }
        }
        Ok(())
    }

    /// What was left out, once the program has ended as it should.
    pub fn finish(&self) -> Result<Omissions, Error> {
        if self.ended {
            Ok(self.omissions)
        } else {
            Err(Error::Truncated)
        }
    }

    /// Bytes the buffer must hold before the next step.
    fn wanted(&self) -> Result<usize, Error> {
        if !self.started {
            return Ok(PREFIX);
        }
        match self.buffer.get(1..) {
            Some([low, ..]) if *low < 0x80 => Ok(2 + usize::from(*low)),
            Some([low, high, ..]) => {
                let length = usize::from(low & 0x7F) | usize::from(*high) << 7;
                if *high >= 0x80 || length > RECORD_BYTES {
                    return Err(Error::Full);
                }
                Ok(RECORD_HEAD + length)
            }
            Some([_]) => Ok(RECORD_HEAD),
            Some([]) | None => Ok(2),
        }
    }

    fn take(&mut self, target: &mut impl Target) -> Result<(), Error> {
        if !self.started {
            if self.buffer[..MAGIC.len()] != MAGIC || self.buffer[5] != PROGRAM {
                return Err(Error::NotAProgram);
            }
            if self.buffer[4] != FORMAT {
                return Err(Error::Unsupported);
            }
            self.started = true;
            self.crc.update(&self.buffer);
            return Ok(());
        }
        let tag = self.buffer[0];
        if tag & 0x87 != 2 {
            return Err(Error::Damaged);
        }
        let head = if self.buffer[1] < 0x80 { 2 } else { 3 };
        let body = &self.buffer[head..];
        let kind = tag >> 3;
        if kind == kind::END {
            let end: End = decode(body)?;
            if end.r#crc != self.crc.value() {
                return Err(Error::Crc);
            }
            if !self.header {
                return Err(Error::Damaged);
            }
            self.ended = true;
            return Ok(());
        }
        self.crc.update(&self.buffer);
        if self.header == (kind == kind::HEADER) {
            return Err(Error::Damaged);
        }
        match kind {
            kind::HEADER => {
                target.header(&decode(body)?)?;
                self.header = true;
                Ok(())
            }
            kind::LAYER => self.layer(&decode(body)?, target),
            kind::PATTERN => self.pattern(&decode(body)?, target),
            kind::ROW => self.row(&decode(body)?, target),
            _ => {
                self.omissions.settings = true;
                Ok(())
            }
        }
    }

    fn layer(&mut self, layer: &Layer, target: &mut impl Target) -> Result<(), Error> {
        let index = self.layers;
        self.layers += 1;
        self.pattern = None;
        self.row = false;
        self.taken = target.layer(index, layer, &mut self.omissions)?;
        if !self.taken {
            self.omissions.layers = true;
            return Ok(());
        }
        let bank = target.patterns(index).ok_or(Error::Damaged)?;
        bank.clear();
        for place in 1..layer.r#pattern_count.min(u8::MAX.into()) as u8 {
            if !bank.apply(BankEdit::Insert { pattern: place }) {
                self.omissions.patterns = true;
                break;
            }
        }
        let selected = u8::try_from(layer.r#selected_pattern).map_err(|_| Error::Damaged)?;
        if !bank.apply(BankEdit::Select {
            pattern: selected,
            now: false,
        }) {
            self.omissions.patterns = true;
        }
        Ok(())
    }

    fn pattern(&mut self, message: &PatternMessage, target: &mut impl Target) -> Result<(), Error> {
        if self.layers == 0 || message.r#layer as usize != self.layers - 1 {
            return Err(Error::Damaged);
        }
        self.pattern = None;
        self.row = false;
        if !self.taken {
            return Ok(());
        }
        let bank = target.patterns(self.layers - 1).ok_or(Error::Damaged)?;
        let index = u8::try_from(message.r#index).map_err(|_| Error::Damaged)?;
        match bank.get_mut(index) {
            Some(into) => {
                pattern::read_pattern(message, into)?;
                self.pattern = Some(index);
            }
            None => self.omissions.patterns = true,
        }
        Ok(())
    }

    fn row(&mut self, message: &Row, target: &mut impl Target) -> Result<(), Error> {
        let Some(index) = self.pattern else {
            return Ok(());
        };
        let bank = target.patterns(self.layers - 1).ok_or(Error::Damaged)?;
        let into = bank.get_mut(index).ok_or(Error::Damaged)?;
        if message.r#first_step == 0 {
            self.row = pattern::read_row(message, into, &mut self.omissions)?;
        } else if self.row {
            let row = into.rows.last_mut().ok_or(Error::Damaged)?;
            pattern::read_steps(message, row, &mut self.omissions)?;
        }
        Ok(())
    }
}

fn decode<M: MessageDecode + Default>(body: &[u8]) -> Result<M, Error> {
    let mut message = M::default();
    message
        .decode_from_bytes(body)
        .map_err(|_| Error::Damaged)?;
    Ok(message)
}
