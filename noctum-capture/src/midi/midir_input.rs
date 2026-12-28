use std::{
    sync::mpsc::{self, RecvTimeoutError},
    time::Duration,
};

use midir::{MidiInput, MidiInputConnection};

use crate::midi::{MidiError, MidiReceiver, midir_output::select_exact_port_indices};

pub struct MidirInputTransport {
    _connection: MidiInputConnection<mpsc::Sender<Vec<u8>>>,
    receiver: mpsc::Receiver<Vec<u8>>,
    port_name: String,
}

impl MidirInputTransport {
    pub fn open_exact(port_name: &str) -> Result<Self, MidiError> {
        let (sender, receiver) = mpsc::channel::<Vec<u8>>();
        let midi_in =
            MidiInput::new("noctum-capture").map_err(|err| MidiError::Init(err.to_string()))?;
        let ports = midi_in.ports();
        let mut names = Vec::with_capacity(ports.len());
        for port in &ports {
            let name = midi_in
                .port_name(port)
                .map_err(|err| MidiError::Init(err.to_string()))?;
            names.push(name);
        }
        let index = select_exact_port_indices(&names, port_name)?;
        let connection = midi_in
            .connect(
                &ports[index],
                "noctum-capture-in",
                move |_timestamp, bytes, out: &mut mpsc::Sender<Vec<u8>>| {
                    let _ = out.send(bytes.to_vec());
                },
                sender,
            )
            .map_err(|err| MidiError::Init(err.to_string()))?;
        Ok(Self {
            _connection: connection,
            receiver,
            port_name: port_name.to_string(),
        })
    }

    pub fn port_name(&self) -> &str {
        &self.port_name
    }
}

impl MidiReceiver for MidirInputTransport {
    fn receive(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, MidiError> {
        match self.receiver.recv_timeout(timeout) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                Err(MidiError::Init("midi input disconnected".to_string()))
            }
        }
    }
}

pub fn list_input_names() -> Result<Vec<String>, MidiError> {
    let midi_in =
        MidiInput::new("noctum-capture-list").map_err(|err| MidiError::Init(err.to_string()))?;
    let mut names = Vec::new();
    for port in midi_in.ports() {
        let name = midi_in
            .port_name(&port)
            .map_err(|err| MidiError::Init(err.to_string()))?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}
