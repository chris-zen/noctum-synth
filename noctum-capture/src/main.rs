use std::process::ExitCode;

use clap::Parser;

use noctum_capture::cli::{Cli, run};

fn main() -> ExitCode {
    run(Cli::parse())
}
