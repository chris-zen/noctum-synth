//! MIDI program storage, bank selection, and boot bring-up.

pub mod selection;
pub mod store;

#[cfg(target_arch = "arm")]
pub mod task;

use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use synth_prophet::rev2::{PatchName, StoredProgram};

pub const STORAGE_QUEUE_CAPACITY: usize = 2;

#[derive(Clone, Debug)]
pub enum ProgramStorageRequest {
    Load {
        bank: u8,
        program: u8,
    },
    Save {
        bank: u8,
        program: u8,
        stored: StoredProgram,
    },
}

/// The screen's way to read the names of stored programs, one at a time.
pub struct ProgramNames {
    /// Bank and program wanted.
    pub request: Channel<CriticalSectionRawMutex, (u8, u8), 1>,
    /// Bank, program and name of the last one read.
    pub reply: Signal<CriticalSectionRawMutex, (u8, u8, PatchName)>,
}

impl ProgramNames {
    pub const fn new() -> Self {
        Self {
            request: Channel::new(),
            reply: Signal::new(),
        }
    }
}

impl Default for ProgramNames {
    fn default() -> Self {
        Self::new()
    }
}

pub type ProgramStorageQueue =
    Channel<CriticalSectionRawMutex, ProgramStorageRequest, STORAGE_QUEUE_CAPACITY>;

#[cfg(target_arch = "arm")]
use embassy_daisy::qspi::QspiFlash;
#[cfg(target_arch = "arm")]
use store::{InitStatus, ProgramStore};
#[cfg(target_arch = "arm")]
use synth_prophet::rev2::ProgramPatterns;

/// Opens the storage, loads the program played last into `engine`, and returns
/// the store and that program's bank.
///
/// Its two steps are not inline, so that the large values each of them has on
/// the stack are never there together.
#[cfg(target_arch = "arm")]
pub fn init(
    qspi: QspiFlash,
    engine: &mut crate::audio::HardwareSynth,
    patterns: &'static mut ProgramPatterns,
) -> (ProgramStore<QspiFlash>, u8) {
    let mut program_store = open_store(qspi);
    let last_bank = load_boot_program(&mut program_store, engine, patterns);
    (program_store, last_bank)
}

#[cfg(target_arch = "arm")]
#[inline(never)]
fn open_store(mut qspi: QspiFlash) -> ProgramStore<QspiFlash> {
    let jedec_id = qspi.jedec_id();
    defmt::info!(
        "initialized QSPI JEDEC={:02x}:{:02x}:{:02x}",
        jedec_id[0],
        jedec_id[1],
        jedec_id[2]
    );
    if jedec_id != embassy_daisy::qspi::JEDEC_ID {
        crate::fatal("unexpected QSPI JEDEC identity");
    }
    let status = qspi.prepare_storage();
    defmt::debug!("QSPI status register {:02x}", status);
    let (program_store, init_status) = match ProgramStore::open(qspi) {
        Ok(store) => store,
        Err(store::ProgramStoreError::Flash(_)) => {
            crate::fatal("program storage flash operation failed");
        }
        Err(store::ProgramStoreError::VerifyFailed) => {
            crate::fatal("program storage verify failed");
        }
        Err(_) => crate::fatal("program storage initialization failed"),
    };
    match init_status {
        InitStatus::Opened => defmt::info!("opened existing MIDI program catalog"),
        InitStatus::Recovered => {
            defmt::warn!("rebuilt MIDI program index from committed patch blocks")
        }
        InitStatus::Formatted => {
            defmt::warn!("formatted MIDI program catalog with default slots")
        }
    }
    program_store
}

/// Loads the program played last and returns its bank.
#[cfg(target_arch = "arm")]
#[inline(never)]
fn load_boot_program(
    program_store: &mut ProgramStore<QspiFlash>,
    engine: &mut crate::audio::HardwareSynth,
    patterns: &'static mut ProgramPatterns,
) -> u8 {
    let (last_bank, last_program) = program_store.last_load();
    let stored = match program_store.load(last_bank, last_program) {
        Ok(stored) => stored,
        Err(_) => {
            defmt::error!(
                "stored boot program invalid bank={} program={}; using default",
                last_bank,
                last_program
            );
            StoredProgram::default()
        }
    };
    stored.write_patterns(patterns);
    engine.apply_patch_with_patterns(stored.patch, patterns);
    last_bank
}
