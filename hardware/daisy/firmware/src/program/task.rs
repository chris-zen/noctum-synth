//! Thread-mode owner for all runtime QSPI program operations.

use embassy_daisy::qspi::{FlashError, QspiFlash};
use embassy_futures::select::{Either, select};

use synth_prophet_rev2_panel::UiStatus;

use crate::{
    diagnostics::{self, StorageFailureReason, StorageOperation},
    program::{
        ProgramNames, ProgramStorageQueue, ProgramStorageRequest,
        store::{ProgramStore, ProgramStoreError},
    },
    program_queue::ProgramQueue,
};

#[embassy_executor::task]
pub async fn run_task(
    mut store: ProgramStore<QspiFlash>,
    requests: &'static ProgramStorageQueue,
    programs: &'static ProgramQueue,
    names: &'static ProgramNames,
    ui: &'static UiStatus,
) -> ! {
    let (bank, program) = store.last_load();
    ui.set_program(bank, program);
    loop {
        let request = match select(requests.receive(), names.request.receive()).await {
            Either::First(request) => request,
            Either::Second((bank, program)) => {
                // A program that cannot be read has no name.
                let name = store
                    .load(bank, program)
                    .map(|stored| stored.patch.layer_a.name)
                    .unwrap_or_default();
                names.reply.signal((bank, program, name));
                continue;
            }
        };
        crate::audio::QUEUE_SPACE.signal(());
        match &request {
            ProgramStorageRequest::Load { bank, program } => {
                let started = embassy_time::Instant::now().as_micros();
                let bank = *bank;
                let program = *program;
                match store.load(bank, program) {
                    Ok(stored) => {
                        if !programs.send_stored(stored) {
                            diagnostics::emit(diagnostics::Event::PatchQueueFull);
                        } else {
                            ui.set_program(bank, program);
                            diagnostics::emit(diagnostics::Event::ProgramLoaded {
                                bank,
                                program,
                                elapsed_micros: embassy_time::Instant::now()
                                    .as_micros()
                                    .saturating_sub(started),
                            });
                            if let Err(error) = store.persist_last_load(bank, program) {
                                emit_failure(
                                    StorageOperation::PersistSelection,
                                    bank,
                                    program,
                                    error,
                                );
                            }
                        }
                    }
                    Err(error) => emit_failure(StorageOperation::Load, bank, program, error),
                }
            }
            ProgramStorageRequest::Save {
                bank,
                program,
                stored,
            } => {
                let bank = *bank;
                let program = *program;
                diagnostics::emit(diagnostics::Event::ProgramDataReceived { bank, program });
                match store.save(bank, program, stored) {
                    Ok(()) => {
                        ui.stored_over(bank, program);
                        diagnostics::emit(diagnostics::Event::ProgramSaved { bank, program });
                    }
                    Err(error) => emit_failure(StorageOperation::Save, bank, program, error),
                }
            }
        }
    }
}

fn emit_failure(
    operation: StorageOperation,
    bank: u8,
    program: u8,
    error: ProgramStoreError<FlashError>,
) {
    let reason = match error {
        ProgramStoreError::Flash(_) => StorageFailureReason::Flash,
        ProgramStoreError::InvalidAddress => StorageFailureReason::InvalidAddress,
        ProgramStoreError::Record(_) => StorageFailureReason::InvalidRecord,
        ProgramStoreError::NoSpareBlock | ProgramStoreError::CorruptIndex => {
            StorageFailureReason::CorruptStore
        }
        ProgramStoreError::VerifyFailed => StorageFailureReason::VerifyFailed,
    };
    diagnostics::emit(diagnostics::Event::ProgramStorageFailed {
        operation,
        reason,
        bank,
        program,
    });
}
