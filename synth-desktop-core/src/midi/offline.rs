//! MIDI ports without devices, for tests of a whole app: the test plugs devices
//! in and out, plays them, and reads what the app did with their ports.
//!
//! [`OfflinePorts::install`] puts them in the place of the computer's ports for
//! the thread that calls it, which has to be the one that runs the app: ports are
//! listed and opened on the UI thread alone. An open input calls its handler on a
//! thread of its own, as a real one does.

use std::{
    cell::RefCell,
    fmt,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use midir::SendError;
use parking_lot::Mutex;

/// A handler that takes longer waits for something that does not come.
const HANDLER_TIMEOUT: Duration = Duration::from_secs(5);

thread_local! {
    static INSTALLED: RefCell<Option<OfflinePorts>> = const { RefCell::new(None) };
}

/// What the app did with a port, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortEvent {
    InputOpened(String),
    InputClosed(String),
    OutputOpened(String),
    OutputClosed(String),
    Sent(String, Vec<u8>),
}

impl fmt::Display for PortEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputOpened(port) => write!(f, "open input {port}"),
            Self::InputClosed(port) => write!(f, "close input {port}"),
            Self::OutputOpened(port) => write!(f, "open output {port}"),
            Self::OutputClosed(port) => write!(f, "close output {port}"),
            Self::Sent(port, message) => write!(f, "{port} gets {message:02x?}"),
        }
    }
}

#[derive(Clone, Default)]
pub struct OfflinePorts(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    /// Each has an input and an output of its name.
    devices: Vec<Device>,
    /// The inputs the app has open.
    inputs: Vec<(String, Sender<Message>)>,
    open_outputs: usize,
    events: Vec<PortEvent>,
}

struct Device {
    port: String,
    greeting: Vec<Vec<u8>>,
}

struct Message {
    timestamp_micros: u64,
    bytes: Vec<u8>,
    handled: Sender<()>,
}

impl OfflinePorts {
    /// Replaces the ports of this thread, with no device plugged in.
    pub fn install() -> Self {
        let ports = Self::default();
        INSTALLED.set(Some(ports.clone()));
        ports
    }

    pub(super) fn installed() -> Option<Self> {
        INSTALLED.with_borrow(Clone::clone)
    }

    pub fn plug(&self, port: &str) {
        self.plug_talking(port, &[]);
    }

    /// Plugs in a device that sends `greeting` as soon as its input is open,
    /// before the app goes on.
    pub fn plug_talking(&self, port: &str, greeting: &[&[u8]]) {
        self.0.lock().devices.push(Device {
            port: port.to_owned(),
            greeting: greeting.iter().map(|bytes| bytes.to_vec()).collect(),
        });
    }

    pub fn unplug(&self, port: &str) {
        let mut state = self.0.lock();
        state.devices.retain(|device| device.port != port);
    }

    /// Has the device send `bytes`, and waits until the app took them. Returns
    /// whether the app listens to it.
    pub fn play(&self, port: &str, timestamp_micros: u64, bytes: &[u8]) -> bool {
        // The handler sends too, so the lock is free by then.
        let input = {
            let state = self.0.lock();
            let plugged = state.devices.iter().any(|device| device.port == port);
            let input = state.inputs.iter().find(|(open, _)| open == port);
            input
                .filter(|_| plugged)
                .map(|(_, messages)| messages.clone())
        };
        let Some(input) = input else {
            return false;
        };
        deliver(&input, timestamp_micros, bytes.to_vec());
        true
    }

    pub fn take_events(&self) -> Vec<PortEvent> {
        std::mem::take(&mut self.0.lock().events)
    }

    pub fn has_open_outputs(&self) -> bool {
        self.0.lock().open_outputs > 0
    }

    pub(super) fn names(&self) -> Vec<String> {
        let state = self.0.lock();
        state
            .devices
            .iter()
            .map(|device| device.port.clone())
            .collect()
    }

    /// Opens the input whose name has `filter` in it.
    pub(super) fn open_input<H>(
        &self,
        filter: &str,
        handler: impl FnOnce() -> H,
    ) -> Option<OfflineInput>
    where
        H: FnMut(u64, &[u8]) + Send + 'static,
    {
        let port = self.find(filter)?;
        let mut handler = handler();
        let (sender, messages): (Sender<Message>, Receiver<Message>) = mpsc::channel();
        let thread = thread::spawn(move || {
            for message in messages {
                handler(message.timestamp_micros, &message.bytes);
                let _ = message.handled.send(());
            }
        });
        let greeting = {
            let mut state = self.0.lock();
            state.events.push(PortEvent::InputOpened(port.clone()));
            state.inputs.push((port.clone(), sender.clone()));
            let device = state.devices.iter().find(|device| device.port == port);
            device.map_or_else(Vec::new, |device| device.greeting.clone())
        };
        for bytes in greeting {
            deliver(&sender, 0, bytes);
        }
        Some(OfflineInput {
            port,
            ports: self.clone(),
            thread: Some(thread),
        })
    }

    pub(super) fn open_output(&self, filter: &str) -> Option<OfflineOutput> {
        let port = self.find(filter)?;
        let mut state = self.0.lock();
        state.open_outputs += 1;
        state.events.push(PortEvent::OutputOpened(port.clone()));
        drop(state);
        Some(OfflineOutput {
            port,
            ports: self.clone(),
        })
    }

    fn find(&self, filter: &str) -> Option<String> {
        let filter = filter.to_lowercase();
        self.names()
            .into_iter()
            .find(|name| name.to_lowercase().contains(&filter))
    }
}

fn deliver(input: &Sender<Message>, timestamp_micros: u64, bytes: Vec<u8>) {
    let (handled, done) = mpsc::channel();
    let message = Message {
        timestamp_micros,
        bytes,
        handled,
    };
    input.send(message).expect("the input is open");
    done.recv_timeout(HANDLER_TIMEOUT)
        .expect("the handler of a MIDI input returns");
}

pub(super) struct OfflineInput {
    port: String,
    ports: OfflinePorts,
    thread: Option<JoinHandle<()>>,
}

impl Drop for OfflineInput {
    fn drop(&mut self) {
        // The thread ends with the last sender.
        let mut state = self.ports.0.lock();
        state.inputs.retain(|(port, _)| *port != self.port);
        drop(state);
        let _ = self.thread.take().map(JoinHandle::join);
        let closed = PortEvent::InputClosed(self.port.clone());
        self.ports.0.lock().events.push(closed);
    }
}

pub struct OfflineOutput {
    port: String,
    ports: OfflinePorts,
}

impl OfflineOutput {
    pub(super) fn send(&mut self, message: &[u8]) -> Result<(), SendError> {
        let mut state = self.ports.0.lock();
        if !state.devices.iter().any(|device| device.port == self.port) {
            return Err(SendError::Other("the device is unplugged"));
        }
        let sent = PortEvent::Sent(self.port.clone(), message.to_vec());
        state.events.push(sent);
        Ok(())
    }
}

impl Drop for OfflineOutput {
    fn drop(&mut self) {
        let mut state = self.ports.0.lock();
        state.open_outputs -= 1;
        let closed = PortEvent::OutputClosed(self.port.clone());
        state.events.push(closed);
    }
}
