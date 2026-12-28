//! What the threads of the server know about the instruments, and which one each
//! client believes it works on.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use parking_lot::{Mutex, RwLock};
use rmcp::service::{RequestContext, RoleServer};

use noctum_desktop_core::mcp::references::ReferenceStore;

use crate::{instrument::InstrumentKind, mcp::Snapshot};

/// The place of one instrument. It stays as it is while another one is selected.
pub struct Desk {
    kind: InstrumentKind,
    folder: PathBuf,
    /// References and the attempts at them, kept while the app runs.
    pub store: Mutex<ReferenceStore<Snapshot>>,
}

impl Desk {
    /// Where references are read and comparisons written.
    pub fn references(&self) -> PathBuf {
        self.folder.join("references")
    }

    /// Where the WAV files of renders go.
    pub fn captures(&self) -> PathBuf {
        self.folder.join("captures")
    }
}

/// The desk of each instrument, and which of them is selected. That may change while
/// the server runs.
#[derive(Clone)]
pub struct Desks(Arc<Shared>);

struct Shared {
    desks: [Desk; InstrumentKind::ALL.len()],
    selected: RwLock<InstrumentKind>,
    /// By name, those clients of an MCP version that has no sessions.
    without_session: Mutex<HashMap<String, Heard>>,
}

impl Desks {
    /// `folder` is where an instrument has its files.
    pub fn new(selected: InstrumentKind, folder: impl Fn(InstrumentKind) -> PathBuf) -> Self {
        Self(Arc::new(Shared {
            desks: InstrumentKind::ALL.map(|kind| Desk {
                kind,
                folder: folder(kind),
                store: Mutex::default(),
            }),
            selected: RwLock::new(selected),
            without_session: Mutex::default(),
        }))
    }

    pub fn of(&self, kind: InstrumentKind) -> &Desk {
        let mut desks = self.0.desks.iter();
        desks
            .find(|desk| desk.kind == kind)
            .expect("there is one of each kind")
    }

    pub fn selected(&self) -> InstrumentKind {
        *self.0.selected.read()
    }

    pub fn select(&self, kind: InstrumentKind) {
        *self.0.selected.write() = kind;
    }

    /// The memory of a client that connects now.
    pub fn new_client(&self) -> Heard {
        Heard(Arc::new(Mutex::new(self.selected())))
    }

    /// The memory of the client that asks: `connection`, unless each of its requests is
    /// a connection of its own. Such clients are told apart by their name.
    pub fn memory_of(&self, connection: &Heard, context: &RequestContext<RoleServer>) -> Heard {
        let version = context.protocol_version();
        if version.is_none_or(|version| version.has_initialize()) {
            return connection.clone();
        }
        let name = context.client_info().map(|client| client.name);
        let mut known = self.0.without_session.lock();
        known
            .entry(name.unwrap_or_default())
            .or_insert_with(|| self.new_client())
            .clone()
    }
}

/// The instrument that a client last heard of. It names parameters of that one.
#[derive(Clone)]
pub struct Heard(Arc<Mutex<InstrumentKind>>);

impl Heard {
    /// The client was told that `kind` is selected.
    pub fn set(&self, kind: InstrumentKind) {
        *self.0.lock() = kind;
    }

    /// The instrument that a call is for, or the refusal if another one was selected
    /// since the client last heard. The next call goes to that one.
    pub fn call_for(&self, selected: InstrumentKind) -> Result<InstrumentKind, String> {
        let before = std::mem::replace(&mut *self.0.lock(), selected);
        if before == selected {
            Ok(selected)
        } else {
            Err(other_selected(selected))
        }
    }
}

/// Tells a client why nothing was done.
pub fn other_selected(kind: InstrumentKind) -> String {
    format!(
        "The user selected {}. Call describe_synth: it has other parameters. Nothing was done.",
        kind.info().name
    )
}

/// The folder of an instrument whose files are nowhere.
#[cfg(test)]
pub fn nowhere(_: InstrumentKind) -> PathBuf {
    PathBuf::new()
}
