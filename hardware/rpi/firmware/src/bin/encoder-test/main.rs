//! Front-panel encoder check for the Orange Pi Noctum Mini: reads the 15
//! encoder lines the way `noctum` does and prints what the panel would be told.
//!
//! Stop `noctum` first (`/etc/init.d/S99noctum stop`): it holds the lines.
//! Wiring: `hardware/orange-pi/kicad/docs/prototype-wiring.md`.

use std::{
    env,
    path::PathBuf,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use noctum::{
    devices::gpio::InputLines,
    panel::{
        inputs::levels,
        pins::{ENCODER_PINS, encoder_lines},
    },
};
use noctum_hesper_panel::encoders::{Decoder, PINS, SAMPLE_PERIOD_MILLIS};

const DEFAULT_SECONDS: u64 = 30;
const NAMES: [&str; 5] = ["value 1", "value 2", "value 3", "value 4", "control"];
const CONTACTS: [&str; 3] = ["A", "B", "push"];

const USAGE: &str = "\
usage: encoder-test [options]

  --chip PATH      GPIO chip (default: the H618 pin controller)
  --seconds N      how long to watch (default 30)
  --reversed       swap A and B of every encoder
  -h, --help       this text

Turn each encoder both ways and press each one. Every turn should print one
line, clockwise as +1 and anticlockwise as -1.
";

fn main() -> ExitCode {
    let options = match Options::parse(env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("encoder-test: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("encoder-test: {error}");
            eprintln!("Is `noctum` running? It holds these lines; stop it first.");
            ExitCode::FAILURE
        }
    }
}

struct Options {
    chip: Option<PathBuf>,
    seconds: u64,
    reversed: bool,
}

impl Options {
    /// `Ok(None)` means help was asked for.
    fn parse(arguments: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let mut options = Self {
            chip: None,
            seconds: DEFAULT_SECONDS,
            reversed: false,
        };
        let mut arguments = arguments;
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "-h" | "--help" => return Ok(None),
                "--chip" => {
                    options.chip = Some(PathBuf::from(
                        arguments.next().ok_or("--chip needs a value")?,
                    ));
                }
                "--seconds" => {
                    options.seconds = arguments
                        .next()
                        .and_then(|text| text.parse().ok())
                        .ok_or("--seconds needs a number")?;
                }
                "--reversed" => options.reversed = true,
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(Some(options))
    }
}

fn run(options: &Options) -> std::io::Result<()> {
    let lines = InputLines::open(options.chip.as_deref(), &encoder_lines())?;
    println!(
        "Pull-ups: {}.",
        if lines.pulled_up {
            "on"
        } else {
            "refused by the pin controller (fit the 10 kΩ resistors)"
        }
    );

    let first = levels(lines.read(PINS)?, options.reversed);
    println!("Levels at rest (every line should read high):");
    for (encoder, name) in NAMES.iter().enumerate() {
        let row: Vec<String> = (0..3)
            .map(|contact| {
                let line = 3 * encoder + contact;
                let state = if first[line] { "high" } else { "LOW" };
                format!("{} {} {state}", CONTACTS[contact], ENCODER_PINS[line])
            })
            .collect();
        println!("  {name:<8} {}", row.join(", "));
    }
    if first.iter().any(|&high| !high) {
        println!("A line that reads LOW at rest is shorted, pressed or wired to the wrong pin.");
    }

    println!(
        "Watching for {} s. Turn and press the encoders.",
        options.seconds
    );
    let mut decoder = Decoder::default();
    let period = Duration::from_millis(SAMPLE_PERIOD_MILLIS);
    let end = Instant::now() + Duration::from_secs(options.seconds);
    let mut next = Instant::now();
    let mut events = 0u32;
    while Instant::now() < end {
        decoder.sample(levels(lines.read(PINS)?, options.reversed), |input| {
            events += 1;
            println!("{input:?}");
        });
        next += period;
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
    }
    println!("{events} events.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::Options;

    fn parse(arguments: &[&str]) -> Result<Option<Options>, String> {
        Options::parse(arguments.iter().map(|argument| argument.to_string()))
    }

    #[test]
    fn the_defaults_watch_for_half_a_minute() {
        let options = parse(&[]).unwrap().unwrap();
        assert_eq!(options.seconds, 30);
        assert!(!options.reversed && options.chip.is_none());
    }

    #[test]
    fn options_override_the_defaults() {
        let options = parse(&["--seconds", "5", "--reversed", "--chip", "/dev/gpiochip1"])
            .unwrap()
            .unwrap();
        assert_eq!(options.seconds, 5);
        assert!(options.reversed);
        assert_eq!(options.chip.unwrap().to_str(), Some("/dev/gpiochip1"));
    }

    #[test]
    fn bad_options_are_refused() {
        assert!(parse(&["--seconds", "soon"]).is_err());
        assert!(parse(&["--nonsense"]).is_err());
        assert!(parse(&["--chip"]).is_err());
        assert!(parse(&["--help"]).unwrap().is_none());
    }
}
