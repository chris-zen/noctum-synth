use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use thiserror::Error;

pub mod midir_input;
pub mod midir_output;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MidiError {
    #[error("midi port `{requested}` not found; available: {available}")]
    PortNotFound {
        requested: String,
        available: String,
    },
    #[error("ambiguous midi port name `{requested}` matched {count} ports")]
    AmbiguousPort { requested: String, count: usize },
    #[error("midi init failed: {0}")]
    Init(String),
    #[error("midi send failed: {0}")]
    Send(String),
    #[error("midi flush failed: {0}")]
    Flush(String),
}

pub trait MidiTransport {
    fn send(&mut self, bytes: &[u8]) -> Result<(), MidiError>;
    fn flush(&mut self) -> Result<(), MidiError>;
}

pub trait MidiReceiver {
    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, MidiError>;
}

pub fn receive_sysex_message(
    receiver: &mut dyn MidiReceiver,
    timeout: Duration,
) -> Result<Option<Vec<u8>>, MidiError> {
    let deadline = Instant::now() + timeout;
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        let Some(message) = receiver.receive(remaining)? else {
            return Ok(None);
        };
        if pending.is_empty() && message.first() != Some(&0xF0) {
            continue;
        }
        if message.first() == Some(&0xF0) {
            pending.clear();
        }
        pending.extend_from_slice(&message);
        if pending.last() == Some(&0xF7) {
            return Ok(Some(pending));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptEntry {
    pub offset_ms: u64,
    pub bytes: Vec<u8>,
}

pub struct TranscriptTransport<T> {
    inner: T,
    started: Instant,
    entries: Vec<TranscriptEntry>,
}

impl<T> TranscriptTransport<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            started: Instant::now(),
            entries: Vec::new(),
        }
    }

    pub fn entries(&self) -> &[TranscriptEntry] {
        &self.entries
    }

    pub fn clear_entries(&mut self) {
        self.entries.clear();
        self.started = Instant::now();
    }

    pub fn into_inner(self) -> (T, Vec<TranscriptEntry>) {
        (self.inner, self.entries)
    }

    pub fn fingerprint(&self) -> String {
        let mut material = String::new();
        for entry in &self.entries {
            material.push_str(&format!("{};", entry.offset_ms));
            for byte in &entry.bytes {
                material.push_str(&format!("{byte:02x}"));
            }
            material.push('\n');
        }
        crate::project::sha256_bytes(material.as_bytes())
    }
}

impl<T: MidiTransport> MidiTransport for TranscriptTransport<T> {
    fn send(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        self.inner.send(bytes)?;
        self.entries.push(TranscriptEntry {
            offset_ms: self.started.elapsed().as_millis() as u64,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }

    fn flush(&mut self) -> Result<(), MidiError> {
        self.inner.flush()
    }
}

#[derive(Default)]
pub struct FakeMidiTransport {
    pub sent: Vec<Vec<u8>>,
    pub flushed: u32,
    pub responses: VecDeque<Vec<u8>>,
}

impl MidiTransport for FakeMidiTransport {
    fn send(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        self.sent.push(bytes.to_vec());
        Ok(())
    }

    fn flush(&mut self) -> Result<(), MidiError> {
        self.flushed += 1;
        Ok(())
    }
}

impl MidiReceiver for FakeMidiTransport {
    fn receive(&mut self, _timeout: Duration) -> Result<Option<Vec<u8>>, MidiError> {
        Ok(self.responses.pop_front())
    }
}

pub fn list_midi_output_names() -> Result<Vec<String>, MidiError> {
    midir_output::list_output_names()
}

pub fn list_midi_input_names() -> Result<Vec<String>, MidiError> {
    midir_input::list_input_names()
}
