use std::env;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use synth_core::midi::rev2::{self, REQUEST_PROGRAM_SYSEX_LEN};
use synth_tools::{
    midi_io::{list_input_names, list_output_names, MidiInputHandle, MidiOutputHandle},
    patch_json,
    rev2_banks::{all_banks, parse_banks_spec},
    rev2_retrieve::{
        BankRetrieveOptions, RetrieveError, RetrieveOptions, retrieve_banks, wait_for_program_data,
    },
    rev2_syx_compare::{compare_rev2_syx, format_compare_report},
    sysex::SysexAssembler,
};

const DEFAULT_TIMEOUT_MS: u64 = 3_000;
const DEFAULT_DELAY_MS: u64 = 100;
const DEFAULT_COMPARE_MISMATCHES: usize = 32;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_usage();
        return Ok(ExitCode::SUCCESS);
    }
    if args == ["--list-ports"] {
        list_ports()?;
        return Ok(ExitCode::SUCCESS);
    }
    if args.first().map(String::as_str) == Some("--compare-only") {
        return compare_only(&args);
    }

    let mut out_port = None;
    let mut in_port = None;
    let mut bank = None;
    let mut program = None;
    let mut banks_spec = None;
    let mut all_banks_flag = false;
    let mut output = None;
    let mut json_output = None;
    let mut compare_path = None;
    let mut timeout_ms = DEFAULT_TIMEOUT_MS;
    let mut delay_ms = DEFAULT_DELAY_MS;
    let mut edit_buffer = false;
    let mut strict_flag = None;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--out-port" => {
                out_port = Some(required_value(&args, &mut index, "--out-port")?);
            }
            "--in-port" => {
                in_port = Some(required_value(&args, &mut index, "--in-port")?);
            }
            "--bank" => {
                bank = Some(parse_bank(&required_value(&args, &mut index, "--bank")?)?);
            }
            "--program" => {
                program = Some(parse_program(
                    &required_value(&args, &mut index, "--program")?,
                )?);
            }
            "--banks" => {
                banks_spec = Some(required_value(&args, &mut index, "--banks")?);
            }
            "--all-banks" => all_banks_flag = true,
            "--output" => {
                output = Some(required_value(&args, &mut index, "--output")?);
            }
            "--json" => {
                json_output = Some(required_value(&args, &mut index, "--json")?);
            }
            "--compare" => {
                compare_path = Some(required_value(&args, &mut index, "--compare")?);
            }
            "--timeout-ms" => {
                timeout_ms = parse_u64(
                    &required_value(&args, &mut index, "--timeout-ms")?,
                    "--timeout-ms",
                )?;
            }
            "--delay-ms" => {
                delay_ms = parse_u64(
                    &required_value(&args, &mut index, "--delay-ms")?,
                    "--delay-ms",
                )?;
            }
            "--edit-buffer" => edit_buffer = true,
            "--strict" => strict_flag = Some(true),
            "--no-strict" => strict_flag = Some(false),
            "--list-ports" => {
                return Err("--list-ports must be used alone".to_string());
            }
            "--compare-only" => {
                return Err("--compare-only must be used alone as: --compare-only <left.syx> <right.syx>".to_string());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        index += 1;
    }

    let out_port = out_port.ok_or_else(|| "missing required --out-port".to_string())?;
    let in_port = in_port.ok_or_else(|| "missing required --in-port".to_string())?;
    let output = output.ok_or_else(|| "missing required --output".to_string())?;

    let bulk_banks = resolve_bulk_banks(
        banks_spec.as_deref(),
        all_banks_flag,
        bank,
        program,
        edit_buffer,
        json_output.is_some(),
    )?;

    let mut midi_out = MidiOutputHandle::open_exact(&out_port)
        .map_err(|error| format!("failed to open output port `{out_port}`: {error}"))?;
    let midi_in = MidiInputHandle::open_exact(&in_port)
        .map_err(|error| format!("failed to open input port `{in_port}`: {error}"))?;

    if let Some(banks) = bulk_banks {
        let strict = strict_flag.unwrap_or(true);
        let mut options = BankRetrieveOptions::all_programs_in_banks(banks);
        options.per_program_timeout = Duration::from_millis(timeout_ms);
        options.inter_request_delay = Duration::from_millis(delay_ms);
        options.strict_bank_program = strict;
        retrieve_banks_to_file(&mut midi_out, &midi_in, &options, &output)?;
    } else {
        let bank = bank.unwrap_or(0);
        let program = program.unwrap_or(0);
        let strict = strict_flag.unwrap_or(false);
        retrieve_single(
            &mut midi_out,
            &midi_in,
            bank,
            program,
            edit_buffer,
            timeout_ms,
            strict,
            &output,
            json_output.as_deref(),
        )?;
    }

    if let Some(reference) = compare_path {
        return compare_files(&output, &reference);
    }

    Ok(ExitCode::SUCCESS)
}

fn resolve_bulk_banks(
    banks_spec: Option<&str>,
    all_banks_flag: bool,
    bank: Option<u8>,
    program: Option<u8>,
    edit_buffer: bool,
    has_json: bool,
) -> Result<Option<Vec<u8>>, String> {
    let bulk = banks_spec.is_some() || all_banks_flag;
    if bulk && edit_buffer {
        return Err("--edit-buffer cannot be combined with --banks / --all-banks".to_string());
    }
    if bulk && program.is_some() {
        return Err("--program cannot be combined with --banks / --all-banks".to_string());
    }
    if bulk && has_json {
        return Err("--json is only supported for single-program retrieve".to_string());
    }
    if banks_spec.is_some() && all_banks_flag {
        return Err("use either --banks or --all-banks, not both".to_string());
    }
    if bulk && bank.is_some() {
        eprintln!("warning: --bank is ignored when using --banks / --all-banks");
    }

    if all_banks_flag {
        return Ok(Some(all_banks()));
    }
    if let Some(spec) = banks_spec {
        return Ok(Some(parse_banks_spec(spec)?));
    }

    if !edit_buffer && (bank.is_none() || program.is_none()) {
        return Err(
            "stored program retrieve requires --bank and --program, or --banks / --all-banks"
                .to_string(),
        );
    }
    Ok(None)
}

fn retrieve_single(
    midi_out: &mut MidiOutputHandle,
    midi_in: &MidiInputHandle,
    bank: u8,
    program: u8,
    edit_buffer: bool,
    timeout_ms: u64,
    strict: bool,
    output: &str,
    json_output: Option<&str>,
) -> Result<(), String> {
    let mut request = [0_u8; REQUEST_PROGRAM_SYSEX_LEN];
    let request_len = if edit_buffer {
        rev2::request::program_edit_buffer(&mut request)
    } else {
        rev2::request::program_dump(bank, program, &mut request)
    }
    .map_err(|error| format!("failed to build request: {error:?}"))?;
    let request = &request[..request_len];

    midi_out
        .send(request)
        .map_err(|error| format!("failed to send request: {error}"))?;

    let mut assembler = SysexAssembler::new();
    let message = wait_for_program_data(
        &mut assembler,
        midi_in.receiver(),
        midi_in.input_fault(),
        &RetrieveOptions {
            bank,
            program,
            timeout: Duration::from_millis(timeout_ms),
            edit_buffer,
            strict_bank_program: strict,
        },
    )
    .map_err(map_retrieve_error)?;

    write_output_file(output, &message)?;

    if let Some(json_path) = json_output {
        let patch = if edit_buffer {
            rev2::decode::program_edit_buffer(&message)
                .map_err(|error| format!("failed to decode edit buffer: {error:?}"))?
        } else {
            rev2::decode::program_data(&message)
                .map_err(|error| format!("failed to decode program data: {error:?}"))?
                .patch
        };
        let json = patch_json::to_pretty_json(&patch)
            .map_err(|error| format!("failed to serialize json: {error}"))?;
        write_output_file(json_path, json.as_bytes())?;
    }

    Ok(())
}

fn retrieve_banks_to_file(
    midi_out: &mut MidiOutputHandle,
    midi_in: &MidiInputHandle,
    options: &BankRetrieveOptions,
    output: &str,
) -> Result<(), String> {
    let output_path = Path::new(output);
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
        }
    }

    let temp_path = temp_output_path(output_path);
    let file = File::create(&temp_path)
        .map_err(|error| format!("failed to create {}: {error}", temp_path.display()))?;
    let mut writer = BufWriter::new(file);

    let total = options.banks.len() * options.programs.len();
    let last_program = options.programs.last().copied();
    eprintln!(
        "retrieving {} bank(s) × {} programs = {} messages (strict={})",
        options.banks.len(),
        options.programs.len(),
        total,
        options.strict_bank_program
    );

    let result = retrieve_banks(
        |bytes| midi_out.send(bytes),
        midi_in.receiver(),
        midi_in.input_fault(),
        options,
        |progress| {
            let at_last_program = last_program == Some(progress.program);
            if progress.index == 0
                || progress.program == options.programs[0]
                || at_last_program
                || (progress.index + 1) % 16 == 0
                || progress.index + 1 == progress.total
            {
                eprintln!(
                    "  [{}/{}] bank {} program {}",
                    progress.index + 1,
                    progress.total,
                    progress.bank,
                    progress.program
                );
            }
        },
        &mut writer,
    );

    drop(writer);
    if let Err(error) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(error.to_string());
    }

    fs::rename(&temp_path, output_path).map_err(|error| {
        let _ = fs::remove_file(&temp_path);
        format!(
            "failed to finalize {}: {error}",
            output_path.display()
        )
    })?;

    let bytes = fs::metadata(output_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    println!("wrote {} ({bytes} bytes)", output_path.display());
    Ok(())
}

fn temp_output_path(output: &Path) -> PathBuf {
    let mut temp = output.as_os_str().to_owned();
    temp.push(".tmp");
    PathBuf::from(temp)
}

fn compare_only(args: &[String]) -> Result<ExitCode, String> {
    if args.len() != 3 {
        return Err("usage: retrieve_rev2_program --compare-only <left.syx> <right.syx>".to_string());
    }
    compare_files(&args[1], &args[2])
}

fn compare_files(left_path: &str, right_path: &str) -> Result<ExitCode, String> {
    let left = fs::read(left_path)
        .map_err(|error| format!("failed to read {left_path}: {error}"))?;
    let right = fs::read(right_path)
        .map_err(|error| format!("failed to read {right_path}: {error}"))?;
    let report = compare_rev2_syx(&left, &right, DEFAULT_COMPARE_MISMATCHES)
        .map_err(|error| error.to_string())?;
    println!("{}", format_compare_report(left_path, right_path, &report));
    if report.is_identical() {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}

fn write_output_file(path: &str, bytes: &[u8]) -> Result<(), String> {
    let path = Path::new(path);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
        }
    }
    fs::write(path, bytes).map_err(|error| format!("failed to write {}: {error}", path.display()))?;
    println!("wrote {} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn map_retrieve_error(error: RetrieveError) -> String {
    match error {
        RetrieveError::Timeout => {
            "timed out waiting for Rev2 program data; check MIDI routing and Rev2 MIDI Sysex Cable setting".to_string()
        }
        other => other.to_string(),
    }
}

fn list_ports() -> Result<(), String> {
    let inputs = list_input_names().map_err(|error| error.to_string())?;
    let outputs = list_output_names().map_err(|error| error.to_string())?;
    println!("MIDI inputs:");
    if inputs.is_empty() {
        println!("  (none)");
    } else {
        for name in inputs {
            println!("  {name}");
        }
    }
    println!("MIDI outputs:");
    if outputs.is_empty() {
        println!("  (none)");
    } else {
        for name in outputs {
            println!("  {name}");
        }
    }
    Ok(())
}

fn required_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn parse_bank(value: &str) -> Result<u8, String> {
    parse_u8_in_range(value, "--bank", 0, rev2::program::MAX_BANK)
}

fn parse_program(value: &str) -> Result<u8, String> {
    parse_u8_in_range(value, "--program", 0, 127)
}

fn parse_u8_in_range(value: &str, flag: &str, min: u8, max: u8) -> Result<u8, String> {
    value
        .parse::<u16>()
        .ok()
        .and_then(|candidate| u8::try_from(candidate).ok())
        .filter(|candidate| *candidate >= min && *candidate <= max)
        .ok_or_else(|| format!("{flag} must be an integer from {min} to {max}"))
}

fn parse_u64(value: &str, flag: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("{flag} must be a positive integer"))
}

fn print_usage() {
    println!(
        "usage:
  retrieve_rev2_program --out-port <name> --in-port <name> \\
    --bank <0-7> --program <0-127> --output <file.syx> [--json <file.json>] \\
    [--timeout-ms <ms>] [--strict]

  retrieve_rev2_program --out-port <name> --in-port <name> \\
    --banks <spec>|--all-banks --output <file.syx> \\
    [--delay-ms <ms>] [--timeout-ms <ms>] [--no-strict] [--compare <ref.syx>]

  retrieve_rev2_program --compare-only <left.syx> <right.syx>
  retrieve_rev2_program --list-ports

  Single-program mode requests one stored dump (or --edit-buffer).
  Bulk mode loops Request Program Dump for every program in the selected banks
  and concatenates Program Data messages into one .syx file.
  --banks accepts forms like 0, 0,2,4, 0-3, or 0-3,6.
  Bulk mode defaults to --strict; pass --no-strict to skip unexpected dumps.
  --compare byte-compares --output against a reference after retrieve.
  Default inter-request delay is {DEFAULT_DELAY_MS} ms."
    );
}
