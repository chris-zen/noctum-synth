//! The screen thread: follows the synth, acts on the inputs and sends the
//! bands of the screen that changed.

use std::{
    io,
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use embedded_graphics::{
    draw_target::Translated,
    prelude::{DrawTargetExt, Point},
};

use noctum_hesper_panel::{
    Host, PatchMirror, SCREEN_HEIGHT, SCREEN_WIDTH, UiStatus,
    ui::{
        nav::{Buffers, Input, Instrument},
        panel::REFRESH_MILLIS,
        settings::PageSpec,
        views::status_bar::{STATUS_BAR_HEIGHT, StatusBar},
    },
};
use noctum_selkie_panel::{Buffers as SelkieBuffers, PatchMirror as SelkieMirror};

use crate::{
    devices::{
        gpio::{OutputPair, parse_line},
        spi::SpiDevice,
    },
    instrument::InstrumentKind,
    panel::{Settings, any::AnyPanel},
    screen::{
        DEFAULT_DC, DEFAULT_RESET,
        bus::SpiBus,
        canvas::Canvas,
        ili9341::{Bus, Panel as Controller},
        mirror,
    },
};

const REFRESH: Duration = Duration::from_millis(REFRESH_MILLIS);
/// Rows of the screen that are drawn and sent together: the status bar's.
const BAND_ROWS: u32 = STATUS_BAR_HEIGHT;
const BANDS: usize = (SCREEN_HEIGHT / BAND_ROWS) as usize;
/// Failed refreshes in a row before the thread gives up.
const MAX_FAILURES: u32 = 20;

/// What a board adds to the panel's [`Host`]: settings pages of its own.
pub trait Companion: Host {
    /// The pages of the settings view while `kind` plays, none for a board
    /// without settings.
    fn pages(&self, _kind: InstrumentKind) -> &'static [PageSpec] {
        &[]
    }

    /// The panel is a new one, of `kind`: what it asks from now on is that
    /// instrument's.
    fn show(&mut self, _kind: InstrumentKind) {}

    /// Whether programs are stored, which the patches view offers to save and
    /// start again from the init patch for.
    fn program_actions(&self) -> bool {
        false
    }

    /// Tells the panel what the pages hold: called every refresh, so that it
    /// decides itself how often it looks.
    fn refresh(&mut self, _panel: &mut AnyPanel) {}
}

/// What the screen thread follows and acts for.
pub struct Links {
    pub status: &'static UiStatus,
    pub mirror: &'static PatchMirror,
    pub selkie_mirror: &'static SelkieMirror,
    /// Which instrument plays.
    pub active: fn() -> InstrumentKind,
}

/// Runs the screen until too many sends fail in a row.
pub fn run(
    mut screen: Screen<impl Bus>,
    title: &'static str,
    instrument: Instrument,
    links: Links,
    inputs: Receiver<Input>,
    mut host: impl Companion,
) {
    let mut panel = build(title, instrument, (links.active)(), &mut host);
    let mut next = Instant::now();
    let mut failures = 0;
    loop {
        // Every refresh, and at once when an input arrives.
        let first = match inputs.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(input) => Some(input),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Another instrument plays: its own panel, from the start.
        let kind = (links.active)();
        if kind != panel.kind() {
            panel = build(title, instrument, kind, &mut host);
            next = Instant::now();
        }
        let now = Instant::now();
        let tick = now >= next;
        if tick {
            next = (next + REFRESH).max(now);
        }

        let mut sent = Ok(());
        if tick && let Some(bar) = panel.tick(&links) {
            sent = screen.draw_bar(&bar);
        }
        // The synth's state first, so that the inputs act on the latest.
        panel.sync(&links);
        host.refresh(&mut panel);
        for input in first.into_iter().chain(inputs.try_iter()) {
            panel.handle(input, &mut host);
        }
        if sent.is_ok() {
            sent = screen.draw_panel(&mut panel);
        }

        if let Some(snapshot) = &mut screen.snapshot {
            snapshot.write();
        }
        match sent {
            Ok(()) => failures = 0,
            Err(error) => {
                failures += 1;
                if failures == 1 {
                    eprintln!("noctum: screen send failed: {error}");
                }
                if failures >= MAX_FAILURES {
                    eprintln!("noctum: screen stopped after {failures} failures");
                    return;
                }
            }
        }
    }
}

/// A panel for `kind`, which `host` acts for from now on.
fn build(
    title: &'static str,
    instrument: Instrument,
    kind: InstrumentKind,
    host: &mut impl Companion,
) -> AnyPanel {
    host.show(kind);
    AnyPanel::new(
        kind,
        title,
        instrument,
        host.pages(kind),
        host.program_actions(),
    )
}

/// A picture of the screen in a file, written at most twice a second.
struct Snapshot {
    path: PathBuf,
    /// The screen as sent, in the panel's bytes.
    bytes: Vec<u8>,
    changed: bool,
    written: Instant,
}

impl Snapshot {
    const EVERY: Duration = Duration::from_millis(500);

    fn new(path: PathBuf, size: usize) -> Self {
        Self {
            path,
            bytes: vec![0; size],
            changed: true,
            written: Instant::now() - Self::EVERY,
        }
    }

    /// Writes the picture as a PPM, through a temporary file.
    fn write(&mut self) {
        if !self.changed || self.written.elapsed() < Self::EVERY {
            return;
        }
        self.changed = false;
        self.written = Instant::now();
        let mut ppm = format!("P6\n{SCREEN_WIDTH} {SCREEN_HEIGHT}\n255\n").into_bytes();
        for pixel in self.bytes.chunks_exact(2) {
            let raw = u16::from_be_bytes([pixel[0], pixel[1]]);
            ppm.push(((raw >> 11) as u8 & 0x1f) << 3);
            ppm.push(((raw >> 5) as u8 & 0x3f) << 2);
            ppm.push((raw as u8 & 0x1f) << 3);
        }
        let temporary = self.path.with_extension("tmp");
        if std::fs::write(&temporary, ppm).is_ok() {
            let _ = std::fs::rename(temporary, &self.path);
        }
    }
}

/// The controller, and what it is known to show.
pub struct Screen<B = SpiBus> {
    controller: Controller<B>,
    snapshot: Option<Snapshot>,
    /// The rows being drawn, [`BAND_ROWS`] of them.
    band: Canvas,
    /// What each band of the screen shows, as a hash of its pixels.
    sent: [Option<u64>; BANDS],
}

impl Screen {
    /// Opens the screen on its SPI device, starts the controller and blanks it.
    pub fn open(settings: &Settings) -> io::Result<Self> {
        let spi = SpiDevice::open(&settings.spi, settings.spi_hz)?;
        let lines = OutputPair::open(
            settings.chip.as_deref(),
            parse_line(DEFAULT_DC).map_err(io::Error::other)?,
            false,
            parse_line(DEFAULT_RESET).map_err(io::Error::other)?,
            true,
        )?;
        let controller = Controller::new(SpiBus { spi, lines }, settings.rotation, settings.bgr);
        let mut screen = Self::start(controller)?;
        screen.snapshot = settings
            .snapshot
            .clone()
            .map(|path| Snapshot::new(path, SCREEN_WIDTH as usize * SCREEN_HEIGHT as usize * 2));
        Ok(screen)
    }
}

impl<B: Bus> Screen<B> {
    /// Starts the controller and blanks the screen.
    pub fn start(mut controller: Controller<B>) -> io::Result<Self> {
        controller.init()?;
        let (width, height) = controller.size();
        if (u32::from(width), u32::from(height)) != (SCREEN_WIDTH, SCREEN_HEIGHT) {
            return Err(io::Error::other(format!(
                "the panel needs a {SCREEN_WIDTH}x{SCREEN_HEIGHT} screen, not {width}x{height}: \
				 use a landscape rotation"
            )));
        }
        let mut screen = Self {
            controller,
            snapshot: None,
            band: Canvas::new(width, BAND_ROWS as u16),
            sent: [None; BANDS],
        };
        // The controller powers up showing noise: blank every band.
        for index in 0..BANDS {
            screen.send(index)?;
        }
        Ok(screen)
    }

    fn draw_bar(&mut self, bar: &StatusBar) -> io::Result<()> {
        let Ok(()) = bar.draw(&mut self.band);
        self.send(0)
    }

    /// Draws what changed below the status bar, if the panel says anything did.
    fn draw_panel(&mut self, panel: &mut AnyPanel) -> io::Result<()> {
        match panel {
            AnyPanel::Hesper(panel) => {
                let mut buffers = Buffers::default();
                match panel.frame(&mut buffers) {
                    Some(frame) => self.draw_bands(|band| {
                        let Ok(()) = frame.draw(band);
                    }),
                    None => Ok(()),
                }
            }
            AnyPanel::Selkie(panel) => {
                let mut buffers = SelkieBuffers::default();
                match panel.frame(&mut buffers) {
                    Some(frame) => self.draw_bands(|band| {
                        let Ok(()) = frame.draw(band);
                    }),
                    None => Ok(()),
                }
            }
        }
    }

    /// Draws everything below the status bar, a band at a time, and sends the
    /// bands that differ from what the screen has.
    fn draw_bands(&mut self, mut draw: impl FnMut(&mut Translated<'_, Canvas>)) -> io::Result<()> {
        for index in 1..BANDS {
            let top = index as i32 * BAND_ROWS as i32;
            draw(&mut self.band.translated(Point::new(0, -top)));
            self.send(index)?;
        }
        Ok(())
    }

    /// Sends what is in the band as band `index`, unless the screen has it.
    fn send(&mut self, index: usize) -> io::Result<()> {
        let drawn = hash(self.band.bytes());
        if self.sent[index] == Some(drawn) {
            return Ok(());
        }
        // A failed send leaves the band unknown, so that it is sent again.
        self.sent[index] = None;
        let top = index as u32 * BAND_ROWS;
        self.controller.draw_rows(top as u16, self.band.bytes())?;
        self.sent[index] = Some(drawn);
        mirror::PICTURE.put(top as usize, self.band.bytes());
        if let Some(snapshot) = &mut self.snapshot {
            let bytes = self.band.bytes();
            let from = top as usize * SCREEN_WIDTH as usize * 2;
            snapshot.bytes[from..from + bytes.len()].copy_from_slice(bytes);
            snapshot.changed = true;
        }
        Ok(())
    }
}

/// FNV-1a, over 8 bytes at a time.
fn hash(bytes: &[u8]) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let (words, rest) = bytes.as_chunks::<8>();
    let hash = words.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &word| {
        (hash ^ u64::from_le_bytes(word)).wrapping_mul(PRIME)
    });
    rest.iter().fold(hash, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };

    use noctum_hesper::instrument::ControlMessage;
    use noctum_hesper_panel::{
        Host, Panel, PatchMirror, UiStatus,
        ui::nav::{Buffers, Input, Instrument},
    };

    use noctum_selkie_panel::PatchMirror as SelkieMirror;

    use crate::{
        instrument::InstrumentKind,
        panel::display::{BANDS, Companion, Links, Screen, hash, run},
        screen::ili9341::{Bus, Panel as Controller, Rotation},
    };

    const MEMORY_WRITE: u8 = 0x2C;

    /// A screen that counts the bands sent to it, and where.
    #[derive(Clone, Default)]
    struct Wire {
        last_command: Arc<Mutex<u8>>,
        writes: Arc<Mutex<usize>>,
    }

    impl Wire {
        fn writes(&self) -> usize {
            *self.writes.lock().unwrap()
        }
    }

    impl Bus for Wire {
        fn reset(&mut self) -> io::Result<()> {
            Ok(())
        }

        fn command(&mut self, command: u8) -> io::Result<()> {
            *self.last_command.lock().unwrap() = command;
            Ok(())
        }

        fn data(&mut self, _: &[u8]) -> io::Result<()> {
            if *self.last_command.lock().unwrap() == MEMORY_WRITE {
                *self.writes.lock().unwrap() += 1;
            }
            Ok(())
        }

        fn delay_ms(&mut self, _: u64) {}
    }

    fn screen(wire: &Wire) -> Screen<Wire> {
        Screen::start(Controller::new(wire.clone(), Rotation::Deg270, true)).unwrap()
    }

    fn instrument() -> Instrument {
        Instrument {
            voices: 6,
            layers: 2,
        }
    }

    #[test]
    fn starting_blanks_every_band_once() {
        let wire = Wire::default();
        screen(&wire);
        assert_eq!(wire.writes(), BANDS);
    }

    #[test]
    fn a_portrait_screen_is_refused() {
        let controller = Controller::new(Wire::default(), Rotation::Deg0, true);
        assert!(Screen::start(controller).is_err());
    }

    #[test]
    fn a_frame_is_sent_once_and_only_the_changed_bands_after() {
        let wire = Wire::default();
        let mut screen = screen(&wire);
        let mut panel = Panel::new("TEST", instrument());
        let blank = wire.writes();

        let mut buffers = Buffers::default();
        let frame = panel.frame(&mut buffers).unwrap();
        let mut draw = || {
            screen
                .draw_bands(|band| {
                    let Ok(()) = frame.draw(band);
                })
                .unwrap();
        };
        draw();
        let first = wire.writes() - blank;
        assert!(
            first >= BANDS / 2,
            "a whole screen of content sent {first} bands"
        );

        draw();
        assert_eq!(
            wire.writes() - blank,
            first,
            "nothing changed, nothing sent"
        );
    }

    #[test]
    fn the_status_bar_is_sent_when_it_changes() {
        let wire = Wire::default();
        let mut screen = screen(&wire);
        let status = UiStatus::new();
        let mut panel = Panel::new("TEST", instrument());
        let blank = wire.writes();

        let bar = panel.tick(&status).unwrap();
        screen.draw_bar(&bar).unwrap();
        assert_eq!(wire.writes(), blank + 1);
        screen.draw_bar(&bar).unwrap();
        assert_eq!(wire.writes(), blank + 1);
    }

    #[test]
    fn a_turn_reaches_the_host_and_the_screen_follows() {
        struct Recording(Arc<Mutex<Vec<ControlMessage>>>);

        impl Companion for Recording {}

        impl Host for Recording {
            fn control(&mut self, command: ControlMessage) -> bool {
                self.0.lock().unwrap().push(command);
                true
            }

            fn load_program(&mut self, _: u8, _: u8) -> bool {
                false
            }
        }

        let wire = Wire::default();
        let screen = screen(&wire);
        let blank = wire.writes();
        let links = Links {
            status: Box::leak(Box::new(UiStatus::new())),
            mirror: Box::leak(Box::new(PatchMirror::new())),
            selkie_mirror: Box::leak(Box::new(SelkieMirror::new())),
            active: || InstrumentKind::Hesper,
        };
        let controls = Arc::new(Mutex::new(Vec::new()));
        let (sender, inputs) = mpsc::channel();
        let host = Recording(controls.clone());
        let thread = thread::spawn(move || run(screen, "TEST", instrument(), links, inputs, host));

        sender.send(Input::ValueTurn(0, 1)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while (controls.lock().unwrap().is_empty() || wire.writes() == blank)
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(5));
        }
        drop(sender);
        thread.join().unwrap();

        assert_eq!(controls.lock().unwrap().len(), 1);
        assert!(wire.writes() > blank, "the screen was not redrawn");
    }

    #[test]
    fn the_screen_takes_the_panel_of_the_instrument_that_plays() {
        static KIND: AtomicBool = AtomicBool::new(false);
        struct Shown(Arc<Mutex<Vec<InstrumentKind>>>, Arc<Mutex<usize>>);

        impl Companion for Shown {
            fn show(&mut self, kind: InstrumentKind) {
                self.0.lock().unwrap().push(kind);
            }
        }

        impl Host for Shown {
            fn control(&mut self, _: ControlMessage) -> bool {
                *self.1.lock().unwrap() += 1;
                true
            }

            fn load_program(&mut self, _: u8, _: u8) -> bool {
                false
            }
        }

        let wire = Wire::default();
        let screen = screen(&wire);
        let links = Links {
            status: Box::leak(Box::new(UiStatus::new())),
            mirror: Box::leak(Box::new(PatchMirror::new())),
            selkie_mirror: Box::leak(Box::new(SelkieMirror::new())),
            active: || {
                if KIND.load(Ordering::Relaxed) {
                    InstrumentKind::Selkie
                } else {
                    InstrumentKind::Hesper
                }
            },
        };
        let (kinds, controls) = (Arc::default(), Arc::default());
        let host = Shown(Arc::clone(&kinds), Arc::clone(&controls));
        let (sender, inputs) = mpsc::channel();
        let thread = thread::spawn(move || run(screen, "TEST", instrument(), links, inputs, host));

        let wait = |done: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !done() {
                assert!(Instant::now() < deadline, "the screen did not follow");
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&|| kinds.lock().unwrap().len() == 1);
        let before = wire.writes();
        KIND.store(true, Ordering::Relaxed);
        wait(&|| kinds.lock().unwrap().len() == 2 && wire.writes() > before);
        sender.send(Input::ValueTurn(0, 1)).unwrap();
        wait(&|| *controls.lock().unwrap() == 1);
        drop(sender);
        thread.join().unwrap();

        assert_eq!(
            *kinds.lock().unwrap(),
            [InstrumentKind::Hesper, InstrumentKind::Selkie]
        );
    }

    #[test]
    fn a_changed_pixel_changes_the_hash() {
        let mut bytes = vec![0u8; 320 * 20 * 2];
        let blank = hash(&bytes);
        assert_eq!(hash(&bytes), blank);
        for position in [0, 1, 7, 8, bytes.len() - 1] {
            bytes[position] = 1;
            assert_ne!(hash(&bytes), blank, "byte {position}");
            bytes[position] = 0;
        }
    }

    #[test]
    fn a_length_that_is_not_a_multiple_of_eight_is_hashed_in_full() {
        assert_ne!(hash(&[0; 9]), hash(&[0; 8]));
        assert_ne!(hash(&[0, 0, 0, 0, 0, 0, 0, 0, 1]), hash(&[0; 9]));
    }
}
