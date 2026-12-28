//! Host MIDI port helpers for noctum-tools.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use thiserror::Error;

const INPUT_QUEUE_DEPTH: usize = 256;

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
    #[error("midi input queue overflow; incoming data was dropped")]
    InputOverflow,
}

pub struct MidiOutputHandle {
    connection: MidiOutputConnection,
    port_name: String,
}

impl MidiOutputHandle {
    pub fn open_exact(port_name: &str) -> Result<Self, MidiError> {
        let midi_out =
            MidiOutput::new("noctum-tools-out").map_err(|err| MidiError::Init(err.to_string()))?;
        let ports = midi_out.ports();
        let mut names = Vec::with_capacity(ports.len());
        for port in &ports {
            let name = midi_out
                .port_name(port)
                .map_err(|err| MidiError::Init(err.to_string()))?;
            names.push(name);
        }
        let index = select_exact_port_index(&names, port_name)?;
        let connection = midi_out
            .connect(&ports[index], "noctum-tools-out")
            .map_err(|err| MidiError::Init(err.to_string()))?;
        Ok(Self {
            connection,
            port_name: port_name.to_string(),
        })
    }

    pub fn port_name(&self) -> &str {
        &self.port_name
    }

    pub fn send(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        self.connection
            .send(bytes)
            .map_err(|err| MidiError::Send(err.to_string()))
    }
}

pub struct MidiInputHandle {
    _connection: MidiInputConnection<()>,
    receiver: Receiver<Vec<u8>>,
    input_fault: Arc<AtomicBool>,
}

impl MidiInputHandle {
    pub fn open_exact(port_name: &str) -> Result<Self, MidiError> {
        let (sender, receiver) = mpsc::sync_channel(INPUT_QUEUE_DEPTH);
        let input_fault = Arc::new(AtomicBool::new(false));
        let fault_flag = Arc::clone(&input_fault);
        let mut midi_in =
            MidiInput::new("noctum-tools-in").map_err(|err| MidiError::Init(err.to_string()))?;
        midi_in.ignore(Ignore::None);
        let ports = midi_in.ports();
        let mut names = Vec::with_capacity(ports.len());
        for port in &ports {
            let name = midi_in
                .port_name(port)
                .map_err(|err| MidiError::Init(err.to_string()))?;
            names.push(name);
        }
        let index = select_exact_port_index(&names, port_name)?;
        let connection = midi_in
            .connect(
                &ports[index],
                "noctum-tools-in",
                move |_timestamp, message, _| {
                    let _ = enqueue_input_chunk(&sender, message, &fault_flag);
                },
                (),
            )
            .map_err(|err| MidiError::Init(err.to_string()))?;
        Ok(Self {
            _connection: connection,
            receiver,
            input_fault,
        })
    }

    pub fn receiver(&self) -> &Receiver<Vec<u8>> {
        &self.receiver
    }

    pub fn input_fault(&self) -> &AtomicBool {
        &self.input_fault
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Vec<u8>, RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}

fn enqueue_input_chunk(
    sender: &SyncSender<Vec<u8>>,
    message: &[u8],
    fault_flag: &AtomicBool,
) -> bool {
    if sender.try_send(message.to_vec()).is_ok() {
        return false;
    }
    fault_flag.store(true, Ordering::Relaxed);
    true
}

pub fn list_input_names() -> Result<Vec<String>, MidiError> {
    let midi_in =
        MidiInput::new("noctum-tools-in-list").map_err(|err| MidiError::Init(err.to_string()))?;
    let ports = midi_in.ports();
    let mut names = Vec::with_capacity(ports.len());
    for port in &ports {
        let name = midi_in
            .port_name(port)
            .map_err(|err| MidiError::Init(err.to_string()))?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

pub fn list_output_names() -> Result<Vec<String>, MidiError> {
    let midi_out =
        MidiOutput::new("noctum-tools-out-list").map_err(|err| MidiError::Init(err.to_string()))?;
    let ports = midi_out.ports();
    let mut names = Vec::with_capacity(ports.len());
    for port in &ports {
        let name = midi_out
            .port_name(port)
            .map_err(|err| MidiError::Init(err.to_string()))?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

fn select_exact_port_index(port_names: &[String], requested: &str) -> Result<usize, MidiError> {
    let matches: Vec<usize> = port_names
        .iter()
        .enumerate()
        .filter(|(_, name)| name.as_str() == requested)
        .map(|(index, _)| index)
        .collect();
    match matches.len() {
        0 => Err(MidiError::PortNotFound {
            requested: requested.to_string(),
            available: port_names.join(", "),
        }),
        1 => Ok(matches[0]),
        count => Err(MidiError::AmbiguousPort {
            requested: requested.to_string(),
            count,
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;

    use super::{enqueue_input_chunk, select_exact_port_index};
    use crate::midi_io::MidiError;

    #[test]
    fn exact_port_match_rejects_substring() {
        let ports = vec![
            "Noctum Capture In".to_string(),
            "Noctum Capture".to_string(),
        ];
        assert_eq!(
            select_exact_port_index(&ports, "Noctum Capture").unwrap(),
            1
        );
        assert!(matches!(
            select_exact_port_index(&ports, "Noctum"),
            Err(MidiError::PortNotFound { .. })
        ));
    }

    #[test]
    fn enqueue_reports_overflow_on_full_queue() {
        let (sender, _receiver) = mpsc::sync_channel(1);
        let fault = AtomicBool::new(false);
        assert!(!enqueue_input_chunk(&sender, &[0x90, 60, 100], &fault));
        assert!(enqueue_input_chunk(&sender, &[0x90, 61, 100], &fault));
    }
}
