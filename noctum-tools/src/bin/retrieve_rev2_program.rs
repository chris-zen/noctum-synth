use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use noctum_hesper::{
    instrument::midi::{self as rev2, REQUEST_PROGRAM_SYSEX_LEN},
    instrument::preset::json as preset_json,
};
use noctum_tools::{
    midi_io::{MidiInputHandle, MidiOutputHandle, list_input_names, list_output_names},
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

#[derive(Debug, Parser)]
#[command(
    about = "Retrieve and compare Sequential Prophet Rev2 program dumps",
    arg_required_else_help = true
)]
struct Cli {
    /// List MIDI input and output ports, then exit.
    #[arg(long, exclusive = true)]
    list_ports: bool,

    /// Compare two Rev2 SysEx files without opening MIDI ports.
    #[arg(
        long,
        num_args = 2,
        value_names = ["LEFT", "RIGHT"],
        exclusive = true
    )]
    compare_only: Option<Vec<String>>,

    /// Exact MIDI output port name.
    #[arg(long)]
    out_port: Option<String>,

    /// Exact MIDI input port name.
    #[arg(long)]
    in_port: Option<String>,

    /// Stored-program bank (0-7).
    #[arg(long, value_parser = parse_bank)]
    bank: Option<u8>,

    /// Stored-program number (0-127).
    #[arg(long, value_parser = parse_program)]
    program: Option<u8>,

    /// Bulk bank selection, for example 0-3 or 0,2,4.
    #[arg(long, conflicts_with = "all_banks")]
    banks: Option<String>,

    /// Retrieve all banks.
    #[arg(long, conflicts_with = "banks")]
    all_banks: bool,

    /// Output SysEx file.
    #[arg(long)]
    output: Option<String>,

    /// Also write decoded patch JSON (single-program mode only).
    #[arg(long)]
    json: Option<String>,

    /// Compare the retrieved output against this SysEx file.
    #[arg(long)]
    compare: Option<String>,

    /// Per-program response timeout in milliseconds.
    #[arg(long, default_value_t = DEFAULT_TIMEOUT_MS)]
    timeout_ms: u64,

    /// Delay between bulk requests in milliseconds.
    #[arg(long, default_value_t = DEFAULT_DELAY_MS)]
    delay_ms: u64,

    /// Request the current edit buffer instead of a stored program.
    #[arg(long)]
    edit_buffer: bool,

    /// Fail on an unexpected bank/program response.
    #[arg(long, conflicts_with = "no_strict")]
    strict: bool,

    /// Skip unexpected bank/program responses.
    #[arg(long, conflicts_with = "strict")]
    no_strict: bool,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    if cli.list_ports {
        list_ports()?;
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(paths) = cli.compare_only.as_deref() {
        return compare_files(&paths[0], &paths[1]);
    }

    let out_port = cli
        .out_port
        .ok_or_else(|| "missing required --out-port".to_string())?;
    let in_port = cli
        .in_port
        .ok_or_else(|| "missing required --in-port".to_string())?;
    let output = cli
        .output
        .ok_or_else(|| "missing required --output".to_string())?;
    let strict_flag = if cli.strict {
        Some(true)
    } else if cli.no_strict {
        Some(false)
    } else {
        None
    };

    let bulk_banks = resolve_bulk_banks(
        cli.banks.as_deref(),
        cli.all_banks,
        cli.bank,
        cli.program,
        cli.edit_buffer,
        cli.json.is_some(),
    )?;

    let mut midi_out = MidiOutputHandle::open_exact(&out_port)
        .map_err(|error| format!("failed to open output port `{out_port}`: {error}"))?;
    let midi_in = MidiInputHandle::open_exact(&in_port)
        .map_err(|error| format!("failed to open input port `{in_port}`: {error}"))?;

    if let Some(banks) = bulk_banks {
        let strict = strict_flag.unwrap_or(true);
        let mut options = BankRetrieveOptions::all_programs_in_banks(banks);
        options.per_program_timeout = Duration::from_millis(cli.timeout_ms);
        options.inter_request_delay = Duration::from_millis(cli.delay_ms);
        options.strict_bank_program = strict;
        retrieve_banks_to_file(&mut midi_out, &midi_in, &options, &output)?;
    } else {
        let bank = cli.bank.unwrap_or(0);
        let program = cli.program.unwrap_or(0);
        let strict = strict_flag.unwrap_or(false);
        retrieve_single(
            &mut midi_out,
            &midi_in,
            bank,
            program,
            cli.edit_buffer,
            cli.timeout_ms,
            strict,
            &output,
            cli.json.as_deref(),
        )?;
    }

    if let Some(reference) = cli.compare {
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

#[allow(clippy::too_many_arguments)]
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
        let stored = if edit_buffer {
            rev2::decode::program_edit_buffer(&message)
                .map_err(|error| format!("failed to decode edit buffer: {error:?}"))?
        } else {
            rev2::decode::program_data(&message)
                .map_err(|error| format!("failed to decode program data: {error:?}"))?
                .stored
        };
        let json = serde_json::to_string_pretty(&preset_json::to_file(&stored.into_program()))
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
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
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
        format!("failed to finalize {}: {error}", output_path.display())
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

fn compare_files(left_path: &str, right_path: &str) -> Result<ExitCode, String> {
    let left =
        fs::read(left_path).map_err(|error| format!("failed to read {left_path}: {error}"))?;
    let right =
        fs::read(right_path).map_err(|error| format!("failed to read {right_path}: {error}"))?;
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
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("failed to create {}: {error}", parent.display()))?;
    }
    fs::write(path, bytes)
        .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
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

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::Cli;

    #[test]
    fn clap_parses_the_documented_single_program_command() {
        let cli = Cli::try_parse_from([
            "retrieve_rev2_program",
            "--out-port",
            "Rev2 Out",
            "--in-port",
            "Rev2 In",
            "--bank",
            "3",
            "--program",
            "127",
            "--output",
            "patch.syx",
            "--strict",
        ])
        .unwrap();

        assert_eq!(cli.bank, Some(3));
        assert_eq!(cli.program, Some(127));
        assert!(cli.strict);
    }

    #[test]
    fn clap_rejects_conflicting_modes_and_flags() {
        assert!(
            Cli::try_parse_from([
                "retrieve_rev2_program",
                "--compare-only",
                "left.syx",
                "right.syx",
                "--strict",
            ])
            .is_err()
        );
        assert!(
            Cli::try_parse_from(["retrieve_rev2_program", "--banks", "0-3", "--all-banks"])
                .is_err()
        );
        assert!(Cli::try_parse_from(["retrieve_rev2_program", "--strict", "--no-strict"]).is_err());
    }
}
