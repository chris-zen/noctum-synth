//! The Noctum Mini's front panel: a 320x240 ILI9341 screen on SPI1 and five
//! encoders on the header, driving the UI of the instrument's panel crate
//! ([`any`]).
//!
//! What the screen shows and what the encoders change is that crate's. This
//! module is the board: it reads the encoder lines ([`inputs`]), sends the
//! pixels ([`display`]) and says where everything is wired ([`pins`]).
//!
//! Two threads, both below the audio's urgency: one samples the encoders every
//! millisecond, the other follows the synth's [`UiStatus`] and [`PatchMirror`]
//! and redraws what changed every 33 ms and whenever an input arrives. The
//! audio thread writes the status and the mirror and never waits for either.
//!
//! The panel starts when the screen's SPI device exists, or when
//! `NOCTUM_PANEL=on`; `NOCTUM_PANEL=off` keeps it off. A panel that cannot start
//! is reported and the synth plays on.

pub mod any;
pub mod display;
pub mod inputs;
pub mod pins;

use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

use noctum_hesper_panel::ui::nav::{Input, Instrument};

use crate::{
    devices::gpio::InputLines,
    panel::display::{Companion, Links, Screen},
    programs::PROGRAM_STACK_BYTES,
    screen::{DEFAULT_BGR, DEFAULT_ROTATION, DEFAULT_SPI, DEFAULT_SPI_HZ, ili9341::Rotation},
};

/// How the panel is wired and set up. `NOCTUM_PANEL_*` variables change it.
#[derive(Debug, PartialEq)]
pub struct Settings {
    /// `NOCTUM_PANEL_SPI`.
    pub spi: PathBuf,
    /// `NOCTUM_PANEL_CHIP`: the GPIO chip. The H618's pin controller if unset.
    pub chip: Option<PathBuf>,
    /// `NOCTUM_PANEL_HZ`.
    pub spi_hz: u32,
    /// `NOCTUM_PANEL_ROTATION`, in degrees.
    pub rotation: Rotation,
    /// `NOCTUM_PANEL_RGB=1` for a panel that takes red, green, blue.
    pub bgr: bool,
    /// `NOCTUM_PANEL_REVERSED=1` turns every encoder's direction round.
    pub reversed: bool,
    /// `NOCTUM_PANEL_SNAPSHOT`: a file that keeps a picture of what the screen
    /// shows, for looking at a board with nobody at its screen.
    pub snapshot: Option<PathBuf>,
}

impl Settings {
    /// The settings in the environment, or `None` when the panel is off or has
    /// no screen to start.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::parse(|name| std::env::var(name).ok(), Path::exists)
    }

    fn parse(
        get: impl Fn(&str) -> Option<String>,
        exists: impl Fn(&Path) -> bool,
    ) -> Result<Option<Self>, String> {
        let spi = PathBuf::from(get("NOCTUM_PANEL_SPI").unwrap_or_else(|| DEFAULT_SPI.into()));
        let wanted = match get("NOCTUM_PANEL").as_deref() {
            Some("off" | "0") => return Ok(None),
            Some("on" | "1") => true,
            Some(other) => return Err(format!("NOCTUM_PANEL is `{other}`, expected on or off")),
            None => exists(&spi),
        };
        if !wanted {
            return Ok(None);
        }
        let spi_hz = match get("NOCTUM_PANEL_HZ") {
            Some(text) => text
                .parse()
                .map_err(|_| format!("NOCTUM_PANEL_HZ is `{text}`, expected a number"))?,
            None => DEFAULT_SPI_HZ,
        };
        let rotation = match get("NOCTUM_PANEL_ROTATION") {
            Some(text) => text
                .parse()
                .ok()
                .and_then(Rotation::from_degrees)
                .ok_or_else(|| {
                    format!("NOCTUM_PANEL_ROTATION is `{text}`, expected 0, 90, 180 or 270")
                })?,
            None => DEFAULT_ROTATION,
        };
        let flag = |name| matches!(get(name).as_deref(), Some("1" | "on"));
        Ok(Some(Self {
            spi,
            chip: get("NOCTUM_PANEL_CHIP").map(PathBuf::from),
            spi_hz,
            rotation,
            bgr: DEFAULT_BGR && !flag("NOCTUM_PANEL_RGB"),
            reversed: flag("NOCTUM_PANEL_REVERSED"),
            snapshot: get("NOCTUM_PANEL_SNAPSHOT")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
        }))
    }
}

/// Opens the screen and the encoders and starts the two threads. `host` carries
/// out what the panel asks of the synth, from the screen thread.
///
/// A screen that does not open is an error and nothing starts. Encoders that do
/// not open are reported and the screen runs without them. Returns where more
/// inputs can be sent from, for a controller that stands in for the encoders.
pub fn spawn(
    settings: &Settings,
    title: &'static str,
    instrument: Instrument,
    links: Links,
    host: impl Companion + Send + 'static,
) -> io::Result<mpsc::Sender<Input>> {
    let screen = Screen::open(settings)?;
    let (sender, inputs) = mpsc::channel();

    match InputLines::open(settings.chip.as_deref(), &pins::encoder_lines()) {
        Ok(lines) => {
            if !lines.pulled_up {
                eprintln!(
                    "noctum: the pin controller refused pull-ups on the encoder lines; they \
					 need external 10 kΩ pull-ups"
                );
            }
            let reversed = settings.reversed;
            let sender = sender.clone();
            thread::Builder::new()
                .name("noctum-panel-inputs".into())
                .spawn(move || inputs::run(lines, reversed, sender))?;
        }
        Err(error) => eprintln!("noctum: panel encoders unavailable: {error}"),
    }

    let remote = sender.clone();
    thread::Builder::new()
        .name("noctum-panel-screen".into())
        .stack_size(PROGRAM_STACK_BYTES)
        .spawn(move || {
            // Kept so that a panel without encoders still refreshes.
            let _sender = sender;
            display::run(screen, title, instrument, links, inputs, host);
        })?;
    Ok(remote)
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, path::Path};

    use crate::{
        panel::Settings,
        screen::{DEFAULT_SPI_HZ, ili9341::Rotation},
    };

    fn parse(variables: &[(&str, &str)], has_spi: bool) -> Result<Option<Settings>, String> {
        let variables: HashMap<_, _> = variables.iter().copied().collect();
        Settings::parse(
            |name| variables.get(name).map(|value| value.to_string()),
            |_: &Path| has_spi,
        )
    }

    #[test]
    fn it_starts_by_itself_when_the_spi_device_exists() {
        let settings = parse(&[], true).unwrap().unwrap();
        assert_eq!(settings.spi.to_str(), Some("/dev/spidev1.0"));
        assert_eq!(settings.spi_hz, DEFAULT_SPI_HZ);
        assert_eq!(settings.rotation, Rotation::Deg270);
        assert!(settings.bgr && !settings.reversed && settings.chip.is_none());
        assert_eq!(parse(&[], false), Ok(None));
    }

    #[test]
    fn it_can_be_forced_on_or_off() {
        assert_eq!(parse(&[("NOCTUM_PANEL", "off")], true), Ok(None));
        assert_eq!(parse(&[("NOCTUM_PANEL", "0")], true), Ok(None));
        assert!(parse(&[("NOCTUM_PANEL", "on")], false).unwrap().is_some());
        assert!(parse(&[("NOCTUM_PANEL", "maybe")], true).is_err());
    }

    #[test]
    fn the_variables_override_the_defaults() {
        let settings = parse(
            &[
                ("NOCTUM_PANEL_HZ", "24000000"),
                ("NOCTUM_PANEL_ROTATION", "90"),
                ("NOCTUM_PANEL_RGB", "1"),
                ("NOCTUM_PANEL_REVERSED", "1"),
                ("NOCTUM_PANEL_SPI", "/dev/spidev0.0"),
                ("NOCTUM_PANEL_CHIP", "/dev/gpiochip1"),
            ],
            true,
        )
        .unwrap()
        .unwrap();
        assert_eq!(settings.spi_hz, 24_000_000);
        assert_eq!(settings.rotation, Rotation::Deg90);
        assert!(!settings.bgr && settings.reversed);
        assert_eq!(settings.spi.to_str(), Some("/dev/spidev0.0"));
        assert_eq!(
            settings.chip.as_deref().and_then(Path::to_str),
            Some("/dev/gpiochip1")
        );
    }

    #[test]
    fn bad_numbers_are_named() {
        let error = parse(&[("NOCTUM_PANEL_HZ", "fast")], true).unwrap_err();
        assert!(error.contains("NOCTUM_PANEL_HZ"));
        let error = parse(&[("NOCTUM_PANEL_ROTATION", "45")], true).unwrap_err();
        assert!(error.contains("NOCTUM_PANEL_ROTATION"));
    }
}
