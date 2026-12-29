// A message has private fields, so it cannot be written as a literal.
#![allow(clippy::field_reassign_with_default)]

use micropb::{MessageEncode, PbEncoder};
use noctum_core::sequencer::{Pattern, PatternBank};

use crate::{
    format::{
        End, Error, FORMAT, Header, Layer, MAGIC, PROGRAM, RECORD_BYTES, Sink, crc::Crc32, kind,
    },
    pattern,
};

/// Writes a program: the header, each layer in turn, then [`Self::finish`].
pub struct Writer<'a, S: Sink> {
    sink: &'a mut S,
    crc: Crc32,
    layers: u32,
}

impl<'a, S: Sink> Writer<'a, S> {
    pub fn new(sink: &'a mut S, header: &Header) -> Result<Self, Error> {
        let mut writer = Self {
            sink,
            crc: Crc32::new(),
            layers: 0,
        };
        writer.bytes(&MAGIC)?;
        writer.bytes(&[FORMAT, PROGRAM])?;
        writer.record(kind::HEADER, header)?;
        Ok(writer)
    }

    /// Writes a layer and its patterns. The layer's own fields for them are set
    /// here.
    pub fn layer(&mut self, layer: &mut Layer, patterns: &PatternBank) -> Result<(), Error> {
        layer.r#selected_pattern = patterns.selected_index().into();
        layer.r#pattern_count = patterns.patterns().len() as u32;
        self.record(kind::LAYER, layer)?;
        for (index, pattern) in patterns.patterns().iter().enumerate() {
            if *pattern != Pattern::default() {
                self.pattern(index as u32, pattern)?;
            }
        }
        self.layers += 1;
        Ok(())
    }

    fn pattern(&mut self, index: u32, pattern: &Pattern) -> Result<(), Error> {
        let message = pattern::pattern_message(self.layers, index, pattern);
        self.record(kind::PATTERN, &message)?;
        for row in &pattern.rows {
            for row in pattern::row_messages(row) {
                self.record(kind::ROW, &row?)?;
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), Error> {
        let mut end = End::default();
        end.r#crc = self.crc.value();
        self.record(kind::END, &end)
    }

    fn record(&mut self, kind: u8, message: &impl MessageEncode) -> Result<(), Error> {
        let mut body = heapless::Vec::<u8, RECORD_BYTES>::new();
        message
            .encode(&mut PbEncoder::new(&mut body))
            .map_err(|_| Error::Full)?;
        self.bytes(&[kind << 3 | 2])?;
        let mut length = body.len();
        while length >= 0x80 {
            self.bytes(&[length as u8 | 0x80])?;
            length >>= 7;
        }
        self.bytes(&[length as u8])?;
        self.bytes(&body)
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.crc.update(bytes);
        self.sink.write(bytes)
    }
}
