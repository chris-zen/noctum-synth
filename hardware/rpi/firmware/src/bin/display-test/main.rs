//! Front-panel screen check for the Orange Pi Noctum Mini: an ILI9341 on SPI1
//! (`/dev/spidev1.0`) with DC on PH4 and RESET on PI6.
//!
//! Resets and starts the controller, then shows a test card, solid colours and
//! a sweeping bar, and reports how long a frame takes. The screen's MISO is not
//! wired, so nothing is read back: the check is what you see.
//!
//! Wiring: `hardware/orange-pi/kicad/docs/prototype-wiring.md`.

mod card;

use std::{
    env,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use embedded_graphics::pixelcolor::{Rgb565, RgbColor};

use noctum::{
    devices::{
        gpio::{OutputPair, parse_line},
        spi::SpiDevice,
    },
    screen::{
        DEFAULT_BGR, DEFAULT_DC, DEFAULT_RESET, DEFAULT_ROTATION, DEFAULT_SPI, DEFAULT_SPI_HZ,
        bus::SpiBus,
        canvas::Canvas,
        ili9341::{Panel, Rotation},
    },
};

use crate::card::{solid, sweep, test_card};

const CARD_SECONDS: u64 = 5;
const FILL_SECONDS: u64 = 1;
const SWEEP_SECONDS: u64 = 3;
const SWEEP_STEP_PIXELS: u32 = 6;

const USAGE_HEAD: &str = "\
usage: display-test [options]

  --spi PATH       SPI device (default /dev/spidev1.0)
  --chip PATH      GPIO chip (default: the H618 pin controller)
  --dc LINE        data/command line, e.g. PH4 or 228 (default PH4)
  --reset LINE     reset line, e.g. PI6 or 262 (default PI6)
  --hz N           SPI clock in Hz (default: see below)
  --rotation DEG   0, 90, 180 or 270 (default 270: 320x240 landscape, as the screen is mounted)
  --rgb            panel takes RGB order (default BGR, as most modules do)
  --hold           stop on the test card
  -h, --help       this text
";

fn usage() -> String {
    format!("{USAGE_HEAD}\nThe default SPI clock is {DEFAULT_SPI_HZ} Hz.\n")
}

fn main() -> ExitCode {
    let options = match Options::parse(env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            print!("{}", usage());
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("display-test: {message}\n\n{}", usage());
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("display-test: {error}");
            eprintln!(
                "Check that the image has the SPI1 device tree (`ls /dev/spidev1.0`) and that no \
                 other program holds the screen's GPIO lines."
            );
            ExitCode::FAILURE
        }
    }
}

struct Options {
    spi: PathBuf,
    chip: Option<PathBuf>,
    dc: u32,
    reset: u32,
    hz: u32,
    rotation: Rotation,
    bgr: bool,
    hold: bool,
}

impl Options {
    /// `Ok(None)` means help was asked for.
    fn parse(arguments: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let mut options = Self {
            spi: PathBuf::from(DEFAULT_SPI),
            chip: None,
            dc: parse_line(DEFAULT_DC)?,
            reset: parse_line(DEFAULT_RESET)?,
            hz: DEFAULT_SPI_HZ,
            rotation: DEFAULT_ROTATION,
            bgr: DEFAULT_BGR,
            hold: false,
        };
        let mut arguments = arguments;
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "-h" | "--help" => return Ok(None),
                "--spi" => options.spi = PathBuf::from(value(&mut arguments, &argument)?),
                "--chip" => options.chip = Some(PathBuf::from(value(&mut arguments, &argument)?)),
                "--dc" => options.dc = parse_line(&value(&mut arguments, &argument)?)?,
                "--reset" => options.reset = parse_line(&value(&mut arguments, &argument)?)?,
                "--hz" => {
                    options.hz = value(&mut arguments, &argument)?
                        .parse()
                        .map_err(|_| "--hz needs a number".to_string())?;
                }
                "--rotation" => {
                    options.rotation = value(&mut arguments, &argument)?
                        .parse()
                        .ok()
                        .and_then(Rotation::from_degrees)
                        .ok_or_else(|| "--rotation must be 0, 90, 180 or 270".to_string())?;
                }
                "--rgb" => options.bgr = false,
                "--hold" => options.hold = true,
                other => return Err(format!("unknown option {other}")),
            }
        }
        Ok(Some(options))
    }
}

fn value(arguments: &mut impl Iterator<Item = String>, name: &str) -> Result<String, String> {
    arguments
        .next()
        .ok_or_else(|| format!("{name} needs a value"))
}

fn run(options: &Options) -> io::Result<()> {
    let spi = SpiDevice::open(&options.spi, options.hz)?;
    let lines = OutputPair::open(
        options.chip.as_deref(),
        options.dc,
        false,
        options.reset,
        true,
    )?;
    println!(
        "SPI {} at {} Hz; DC line {} and RESET line {} on {}",
        options.spi.display(),
        options.hz,
        options.dc,
        options.reset,
        lines.chip.display()
    );

    let mut panel = Panel::new(SpiBus { spi, lines }, options.rotation, options.bgr);
    panel.init()?;
    let (width, height) = panel.size();
    let mut frame = Canvas::new(width, height);
    println!("Controller started, {width}x{height}.");

    show_test_card(&mut panel, &mut frame, options.hold)?;
    if options.hold {
        return Ok(());
    }
    show_fills(&mut panel, &mut frame)?;
    show_sweep(&mut panel, &mut frame, width)?;
    test_card(&mut frame);
    panel.draw_frame(frame.bytes())?;
    println!("Done. The test card is left on the screen.");
    Ok(())
}

fn show_test_card(panel: &mut Panel<SpiBus>, frame: &mut Canvas, hold: bool) -> io::Result<()> {
    test_card(frame);
    let started = Instant::now();
    panel.draw_frame(frame.bytes())?;
    println!("Test card sent in {} ms.", started.elapsed().as_millis());
    println!(
        "Expect: eight bars white, yellow, cyan, green, magenta, red, blue, black; a grey ramp \
         below; corners red (top left), green, blue, white; a 1-pixel white border; the F in \
         \"not mirrored\" reading normally."
    );
    if !hold {
        thread::sleep(Duration::from_secs(CARD_SECONDS));
    }
    Ok(())
}

fn show_fills(panel: &mut Panel<SpiBus>, frame: &mut Canvas) -> io::Result<()> {
    let fills = [
        ("red", Rgb565::RED),
        ("green", Rgb565::GREEN),
        ("blue", Rgb565::BLUE),
        ("white", Rgb565::WHITE),
        ("black", Rgb565::BLACK),
    ];
    for (name, color) in fills {
        println!("Solid {name}.");
        solid(frame, color);
        panel.draw_frame(frame.bytes())?;
        thread::sleep(Duration::from_secs(FILL_SECONDS));
    }
    Ok(())
}

fn show_sweep(panel: &mut Panel<SpiBus>, frame: &mut Canvas, width: u16) -> io::Result<()> {
    let width = u32::from(width);
    let started = Instant::now();
    let mut frames = 0u32;
    let mut x = 0;
    while started.elapsed() < Duration::from_secs(SWEEP_SECONDS) {
        sweep(frame, x);
        panel.draw_frame(frame.bytes())?;
        x = (x + SWEEP_STEP_PIXELS) % width;
        frames += 1;
    }
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "Sweep: {frames} frames in {seconds:.1} s, {:.1} fps ({:.0} ms a frame).",
        f64::from(frames) / seconds,
        seconds * 1000.0 / f64::from(frames)
    );
    io::stdout().flush()
}

/// The screen as wired: SPI for bytes, DC (line `a`) and RESET (line `b`) as GPIO.
#[cfg(test)]
mod tests {
    use noctum::screen::ili9341::Rotation;

    use crate::Options;

    #[test]
    fn defaults_match_the_prototype_wiring() {
        let options = parse(&[]).unwrap();

        assert_eq!(options.spi.to_str(), Some("/dev/spidev1.0"));
        assert_eq!(options.dc, 228);
        assert_eq!(options.reset, 262);
        assert_eq!(options.rotation, Rotation::Deg270);
        assert!(options.bgr);
    }

    #[test]
    fn options_override_the_defaults() {
        let options = parse(&[
            "--hz",
            "24000000",
            "--rotation",
            "90",
            "--rgb",
            "--dc",
            "PA3",
        ])
        .unwrap();

        assert_eq!(options.hz, 24_000_000);
        assert_eq!(options.rotation, Rotation::Deg90);
        assert!(!options.bgr);
        assert_eq!(options.dc, 3);
    }

    #[test]
    fn rejects_unknown_options_and_missing_values() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["--hz"]).is_err());
        assert!(parse(&["--rotation", "45"]).is_err());
    }

    #[test]
    fn help_is_not_an_error() {
        assert!(matches!(
            Options::parse(["--help".to_string()].into_iter()),
            Ok(None)
        ));
    }

    fn parse(arguments: &[&str]) -> Result<Options, String> {
        Options::parse(arguments.iter().map(|text| text.to_string()))
            .map(|options| options.expect("not help"))
    }
}
