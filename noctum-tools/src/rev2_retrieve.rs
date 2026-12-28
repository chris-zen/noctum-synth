//! Wait for Prophet Rev2 SysEx program dump responses.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use noctum_hesper::instrument::midi::{
    PROGRAM_DATA_SYSEX_LEN, PROGRAM_EDIT_BUFFER_SYSEX_LEN, REQUEST_PROGRAM_SYSEX_LEN, decode,
    program::{
        EDIT_BUFFER_COMMAND, PROGRAM_DATA_COMMAND, SYSEX_END, SYSEX_MANUFACTURER, SYSEX_MODEL,
        SYSEX_START,
    },
    request,
};
use thiserror::Error;

use crate::{midi_io::MidiError, rev2_banks::programs_per_bank, sysex::SysexAssembler};

#[derive(Debug, Clone, Copy)]
pub struct RetrieveOptions {
    pub bank: u8,
    pub program: u8,
    pub timeout: Duration,
    pub edit_buffer: bool,
    pub strict_bank_program: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RetrieveError {
    #[error("timed out waiting for Rev2 program data SysEx")]
    Timeout,
    #[error("midi input disconnected")]
    MidiDisconnected,
    #[error("midi input queue overflow; incoming data was dropped")]
    InputOverflow,
    #[error(
        "received bank {actual_bank} program {actual_program}, expected bank {expected_bank} program {expected_program}"
    )]
    BankProgramMismatch {
        expected_bank: u8,
        expected_program: u8,
        actual_bank: u8,
        actual_program: u8,
    },
    #[error("midi error: {0}")]
    Midi(#[from] MidiError),
}

pub fn wait_for_program_data(
    assembler: &mut SysexAssembler,
    inbox: &Receiver<Vec<u8>>,
    input_fault: &AtomicBool,
    options: &RetrieveOptions,
) -> Result<Vec<u8>, RetrieveError> {
    let deadline = Instant::now() + options.timeout;
    let expected_len = if options.edit_buffer {
        PROGRAM_EDIT_BUFFER_SYSEX_LEN
    } else {
        PROGRAM_DATA_SYSEX_LEN
    };
    let expected_command = if options.edit_buffer {
        EDIT_BUFFER_COMMAND
    } else {
        PROGRAM_DATA_COMMAND
    };

    loop {
        if input_fault.load(Ordering::Relaxed) {
            return Err(RetrieveError::InputOverflow);
        }

        let now = Instant::now();
        if now >= deadline {
            return Err(RetrieveError::Timeout);
        }
        let wait_for = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(50));
        match inbox.recv_timeout(wait_for) {
            Ok(chunk) => {
                for message in assembler.push(&chunk) {
                    if !is_rev2_program_response(&message, expected_len, expected_command) {
                        continue;
                    }

                    if options.edit_buffer {
                        if decode::program_edit_buffer(&message).is_err() {
                            continue;
                        }
                        return Ok(message);
                    }

                    if message[4] != options.bank || message[5] != options.program {
                        if options.strict_bank_program {
                            return Err(RetrieveError::BankProgramMismatch {
                                expected_bank: options.bank,
                                expected_program: options.program,
                                actual_bank: message[4],
                                actual_program: message[5],
                            });
                        }
                        continue;
                    }

                    if decode::program_data(&message).is_err() {
                        continue;
                    }
                    return Ok(message);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(RetrieveError::MidiDisconnected),
        }
    }
}

fn is_rev2_program_response(message: &[u8], expected_len: usize, expected_command: u8) -> bool {
    message.len() == expected_len
        && message[0] == SYSEX_START
        && message[1] == SYSEX_MANUFACTURER
        && message[2] == SYSEX_MODEL
        && message[3] == expected_command
        && message[message.len() - 1] == SYSEX_END
}

#[derive(Debug, Clone)]
pub struct BankRetrieveOptions {
    pub banks: Vec<u8>,
    pub programs: Vec<u8>,
    pub per_program_timeout: Duration,
    pub inter_request_delay: Duration,
    pub strict_bank_program: bool,
}

impl BankRetrieveOptions {
    pub fn all_programs_in_banks(banks: Vec<u8>) -> Self {
        Self {
            banks,
            programs: (0..programs_per_bank()).collect(),
            per_program_timeout: Duration::from_secs(3),
            inter_request_delay: Duration::from_millis(100),
            strict_bank_program: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankRetrieveProgress {
    pub bank: u8,
    pub program: u8,
    pub index: usize,
    pub total: usize,
}

#[derive(Debug, Error)]
pub enum BankRetrieveError {
    #[error("no banks selected for retrieve")]
    EmptyBanks,
    #[error("failed to build request for bank {bank} program {program}: {error:?}")]
    Request {
        bank: u8,
        program: u8,
        error: noctum_hesper::instrument::midi::SysexError,
    },
    #[error("midi send failed: {0}")]
    Send(#[from] MidiError),
    #[error("retrieve bank {bank} program {program}: {source}")]
    Wait {
        bank: u8,
        program: u8,
        #[source]
        source: RetrieveError,
    },
    #[error("failed to write SysEx output: {0}")]
    Write(String),
}

pub fn retrieve_banks<W, S, P>(
    mut send: S,
    inbox: &Receiver<Vec<u8>>,
    input_fault: &AtomicBool,
    options: &BankRetrieveOptions,
    mut on_progress: P,
    writer: &mut W,
) -> Result<(), BankRetrieveError>
where
    W: Write,
    S: FnMut(&[u8]) -> Result<(), MidiError>,
    P: FnMut(BankRetrieveProgress),
{
    if options.banks.is_empty() {
        return Err(BankRetrieveError::EmptyBanks);
    }
    if options.programs.is_empty() {
        return Err(BankRetrieveError::EmptyBanks);
    }

    let total = options.banks.len() * options.programs.len();
    let mut assembler = SysexAssembler::new();
    let mut index = 0usize;

    for &bank in &options.banks {
        for &program in &options.programs {
            let mut request = [0_u8; REQUEST_PROGRAM_SYSEX_LEN];
            let request_len =
                request::program_dump(bank, program, &mut request).map_err(|error| {
                    BankRetrieveError::Request {
                        bank,
                        program,
                        error,
                    }
                })?;
            send(&request[..request_len])?;

            let message = wait_for_program_data(
                &mut assembler,
                inbox,
                input_fault,
                &RetrieveOptions {
                    bank,
                    program,
                    timeout: options.per_program_timeout,
                    edit_buffer: false,
                    strict_bank_program: options.strict_bank_program,
                },
            )
            .map_err(|source| BankRetrieveError::Wait {
                bank,
                program,
                source,
            })?;

            writer
                .write_all(&message)
                .map_err(|error| BankRetrieveError::Write(error.to_string()))?;

            on_progress(BankRetrieveProgress {
                bank,
                program,
                index,
                total,
            });
            index += 1;

            let is_last = index == total;
            if !is_last && !options.inter_request_delay.is_zero() {
                thread::sleep(options.inter_request_delay);
            }
        }
    }

    writer
        .flush()
        .map_err(|error| BankRetrieveError::Write(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use noctum_hesper::instrument::{StoredProgram, midi::encode};

    use super::{
        BankRetrieveOptions, RetrieveError, RetrieveOptions, retrieve_banks, wait_for_program_data,
    };
    use crate::sysex::SysexAssembler;

    fn options(bank: u8, program: u8, edit_buffer: bool, strict: bool) -> RetrieveOptions {
        RetrieveOptions {
            bank,
            program,
            timeout: Duration::from_millis(200),
            edit_buffer,
            strict_bank_program: strict,
        }
    }

    #[test]
    fn wait_accepts_matching_program_data_response() {
        let stored = StoredProgram::default();
        let mut response = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(2, 17, &stored, &mut response).unwrap();

        let (sender, receiver) = mpsc::channel();
        let expected = response.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            sender.send(response).unwrap();
        });

        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(false);
        let message = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(2, 17, false, false),
        )
        .unwrap();
        assert_eq!(message, expected);
    }

    #[test]
    fn wait_accepts_matching_edit_buffer_response() {
        let stored = StoredProgram::default();
        let mut response =
            vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        encode::program_edit_buffer(&stored, &mut response).unwrap();

        let (sender, receiver) = mpsc::channel();
        sender.send(response.clone()).unwrap();

        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(false);
        let message = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(0, 0, true, false),
        )
        .unwrap();
        assert_eq!(message, response);
    }

    #[test]
    fn wait_skips_bank_program_mismatch_unless_strict() {
        let stored = StoredProgram::default();
        let mut wrong = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(0, 0, &stored, &mut wrong).unwrap();
        let mut right = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(1, 0, &stored, &mut right).unwrap();

        let (sender, receiver) = mpsc::channel();
        sender.send(wrong).unwrap();
        sender.send(right.clone()).unwrap();

        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(false);
        let message = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(1, 0, false, false),
        )
        .unwrap();
        assert_eq!(message, right);
    }

    #[test]
    fn wait_rejects_bank_program_mismatch_in_strict_mode() {
        let stored = StoredProgram::default();
        let mut response = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(0, 0, &stored, &mut response).unwrap();

        let (sender, receiver) = mpsc::channel();
        sender.send(response).unwrap();

        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(false);
        let error = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(1, 0, false, true),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            RetrieveError::BankProgramMismatch {
                expected_bank: 1,
                expected_program: 0,
                actual_bank: 0,
                actual_program: 0,
            }
        ));
    }

    #[test]
    fn wait_skips_corrupt_frames_until_timeout() {
        let stored = StoredProgram::default();
        let mut response = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
        encode::program_data(0, 0, &stored, &mut response).unwrap();
        response[10] = 0x80;

        let (sender, receiver) = mpsc::channel();
        sender.send(response).unwrap();

        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(false);
        let error = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(0, 0, false, false),
        )
        .unwrap_err();
        assert_eq!(error, RetrieveError::Timeout);
    }

    #[test]
    fn wait_times_out_without_response() {
        let (_sender, receiver) = mpsc::channel::<Vec<u8>>();
        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(false);
        let error = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(0, 0, false, false),
        )
        .unwrap_err();
        assert_eq!(error, RetrieveError::Timeout);
    }

    #[test]
    fn wait_reports_input_fault() {
        let (_sender, receiver) = mpsc::channel::<Vec<u8>>();
        let mut assembler = SysexAssembler::new();
        let fault = AtomicBool::new(true);
        let error = wait_for_program_data(
            &mut assembler,
            &receiver,
            &fault,
            &options(0, 0, false, false),
        )
        .unwrap_err();
        assert_eq!(error, RetrieveError::InputOverflow);
    }

    #[test]
    fn retrieve_banks_writes_requested_slots_in_order() {
        let stored = StoredProgram::default();
        let slots = [(0_u8, 0_u8), (1_u8, 0_u8)];
        let mut responses = Vec::new();
        for &(bank, program) in &slots {
            let mut message = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
            encode::program_data(bank, program, &stored, &mut message).unwrap();
            responses.push(message);
        }

        let (sender, receiver) = mpsc::channel();
        let expected: Vec<u8> = responses.iter().flatten().copied().collect();
        thread::spawn(move || {
            for response in responses {
                sender.send(response).unwrap();
            }
        });

        let mut output = Vec::new();
        let mut progress = Vec::new();
        let fault = AtomicBool::new(false);
        retrieve_banks(
            |_| Ok(()),
            &receiver,
            &fault,
            &BankRetrieveOptions {
                banks: vec![0, 1],
                programs: vec![0],
                per_program_timeout: Duration::from_millis(200),
                inter_request_delay: Duration::ZERO,
                strict_bank_program: true,
            },
            |item| progress.push((item.bank, item.program, item.index, item.total)),
            &mut output,
        )
        .unwrap();

        assert_eq!(output, expected);
        assert_eq!(progress, vec![(0, 0, 0, 2), (1, 0, 1, 2)]);
    }

    #[test]
    fn retrieve_banks_covers_multiple_programs_in_one_bank() {
        let stored = StoredProgram::default();
        let mut responses = Vec::new();
        for program in [0_u8, 1, 2] {
            let mut message = vec![0_u8; noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN];
            encode::program_data(0, program, &stored, &mut message).unwrap();
            responses.push(message);
        }

        let (sender, receiver) = mpsc::channel();
        let expected: Vec<u8> = responses.iter().flatten().copied().collect();
        thread::spawn(move || {
            for response in responses {
                sender.send(response).unwrap();
            }
        });

        let mut output = Vec::new();
        let fault = AtomicBool::new(false);
        retrieve_banks(
            |_| Ok(()),
            &receiver,
            &fault,
            &BankRetrieveOptions {
                banks: vec![0],
                programs: vec![0, 1, 2],
                per_program_timeout: Duration::from_millis(200),
                inter_request_delay: Duration::ZERO,
                strict_bank_program: true,
            },
            |_| {},
            &mut output,
        )
        .unwrap();

        assert_eq!(output, expected);
    }
}
