//! ILI9341 controller: start-up and whole-frame writes, over any [`Bus`].

use std::{io, thread, time::Duration};

const SOFTWARE_RESET: u8 = 0x01;
const SLEEP_OUT: u8 = 0x11;
const DISPLAY_ON: u8 = 0x29;
const COLUMN_ADDRESS: u8 = 0x2A;
const PAGE_ADDRESS: u8 = 0x2B;
const MEMORY_WRITE: u8 = 0x2C;
const MEMORY_ACCESS_CONTROL: u8 = 0x36;
const PIXEL_FORMAT: u8 = 0x3A;

/// 16 bits per pixel on both the controller and the SPI side.
const PIXEL_FORMAT_RGB565: u8 = 0x55;
const BGR_ORDER: u8 = 0x08;
const NATIVE_WIDTH: u16 = 240;
const NATIVE_HEIGHT: u16 = 320;
const RESET_SETTLE_MS: u64 = 150;
const SLEEP_OUT_MS: u64 = 120;

/// Vendor register settings, as in the Adafruit and Arduino ILI9341 libraries.
const POWER_AND_TIMING: &[(u8, &[u8])] = &[
    (0xEF, &[0x03, 0x80, 0x02]),
    (0xCF, &[0x00, 0xC1, 0x30]),
    (0xED, &[0x64, 0x03, 0x12, 0x81]),
    (0xE8, &[0x85, 0x00, 0x78]),
    (0xCB, &[0x39, 0x2C, 0x00, 0x34, 0x02]),
    (0xF7, &[0x20]),
    (0xEA, &[0x00, 0x00]),
    (0xC0, &[0x23]),
    (0xC1, &[0x10]),
    (0xC5, &[0x3E, 0x28]),
    (0xC7, &[0x86]),
];
const FRAME_AND_GAMMA: &[(u8, &[u8])] = &[
    (0x37, &[0x00]),
    (0xB1, &[0x00, 0x18]),
    (0xB6, &[0x08, 0x82, 0x27]),
    (0xF2, &[0x00]),
    (0x26, &[0x01]),
    (
        0xE0,
        &[
            0x0F, 0x31, 0x2B, 0x0C, 0x0E, 0x08, 0x4E, 0xF1, 0x37, 0x07, 0x10, 0x03, 0x0E, 0x09,
            0x00,
        ],
    ),
    (
        0xE1,
        &[
            0x00, 0x0E, 0x14, 0x03, 0x11, 0x07, 0x31, 0xC1, 0x48, 0x08, 0x0F, 0x0C, 0x31, 0x36,
            0x0F,
        ],
    ),
];

/// What the panel is wired to: command and data writes, and reset.
pub trait Bus {
    /// Pulses the RESET line.
    fn reset(&mut self) -> io::Result<()>;
    /// Sends a command byte (DC low).
    fn command(&mut self, command: u8) -> io::Result<()>;
    /// Sends parameter or pixel bytes (DC high).
    fn data(&mut self, bytes: &[u8]) -> io::Result<()>;

    fn delay_ms(&mut self, milliseconds: u64) {
        thread::sleep(Duration::from_millis(milliseconds));
    }
}

/// How the controller's 240×320 memory is read out. `Deg90` is landscape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub fn from_degrees(degrees: u32) -> Option<Self> {
        match degrees {
            0 => Some(Self::Deg0),
            90 => Some(Self::Deg90),
            180 => Some(Self::Deg180),
            270 => Some(Self::Deg270),
            _ => None,
        }
    }

    /// Visible width and height in pixels.
    pub fn size(self) -> (u16, u16) {
        match self {
            Self::Deg0 | Self::Deg180 => (NATIVE_WIDTH, NATIVE_HEIGHT),
            Self::Deg90 | Self::Deg270 => (NATIVE_HEIGHT, NATIVE_WIDTH),
        }
    }

    /// Memory access control bits without the colour order: row and column
    /// order (MY, MX) and the row/column exchange (MV).
    fn memory_access(self) -> u8 {
        match self {
            Self::Deg0 => 0x40,
            Self::Deg90 => 0x20,
            Self::Deg180 => 0x80,
            Self::Deg270 => 0xE0,
        }
    }
}

pub struct Panel<B> {
    bus: B,
    rotation: Rotation,
    bgr: bool,
}

impl<B: Bus> Panel<B> {
    pub fn new(bus: B, rotation: Rotation, bgr: bool) -> Self {
        Self { bus, rotation, bgr }
    }

    pub fn size(&self) -> (u16, u16) {
        self.rotation.size()
    }

    /// Resets the controller, loads its settings and switches the picture on.
    pub fn init(&mut self) -> io::Result<()> {
        self.bus.reset()?;
        self.command(SOFTWARE_RESET, &[])?;
        self.bus.delay_ms(RESET_SETTLE_MS);
        for &(command, data) in POWER_AND_TIMING {
            self.command(command, data)?;
        }
        self.command(MEMORY_ACCESS_CONTROL, &[self.memory_access_control()])?;
        self.command(PIXEL_FORMAT, &[PIXEL_FORMAT_RGB565])?;
        for &(command, data) in FRAME_AND_GAMMA {
            self.command(command, data)?;
        }
        self.command(SLEEP_OUT, &[])?;
        self.bus.delay_ms(SLEEP_OUT_MS);
        self.command(DISPLAY_ON, &[])
    }

    /// Sends one whole picture, 16 bits per pixel, high byte first, row by row.
    pub fn draw_frame(&mut self, pixels: &[u8]) -> io::Result<()> {
        self.draw_rows(0, pixels)
    }

    /// Sends whole rows, starting at row `top`, in the same format as
    /// [`Panel::draw_frame`]. As many rows as `pixels` holds.
    pub fn draw_rows(&mut self, top: u16, pixels: &[u8]) -> io::Result<()> {
        let (width, height) = self.size();
        let row_bytes = usize::from(width) * 2;
        let rows = pixels.len() / row_bytes;
        if pixels.is_empty() || !pixels.len().is_multiple_of(row_bytes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "{} bytes is not a whole number of {row_bytes}-byte rows",
                    pixels.len()
                ),
            ));
        }
        if usize::from(top) + rows > usize::from(height) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{rows} rows from row {top} do not fit in {height}"),
            ));
        }
        self.command(COLUMN_ADDRESS, &window(0, width))?;
        self.command(PAGE_ADDRESS, &window(top, top + rows as u16))?;
        self.command(MEMORY_WRITE, &[])?;
        self.bus.data(pixels)
    }

    fn memory_access_control(&self) -> u8 {
        self.rotation.memory_access() | if self.bgr { BGR_ORDER } else { 0 }
    }

    fn command(&mut self, command: u8, data: &[u8]) -> io::Result<()> {
        self.bus.command(command)?;
        if data.is_empty() {
            return Ok(());
        }
        self.bus.data(data)
    }
}

/// First and last (exclusive end `end`) as big-endian 16-bit numbers.
fn window(start: u16, end: u16) -> [u8; 4] {
    let (start, last) = (start.to_be_bytes(), (end - 1).to_be_bytes());
    [start[0], start[1], last[0], last[1]]
}

#[cfg(test)]
mod tests {
    use std::io;

    use crate::screen::ili9341::{Bus, Panel, Rotation};

    #[test]
    fn init_resets_then_sets_format_and_turns_the_picture_on() {
        let mut panel = Panel::new(RecordingBus::default(), Rotation::Deg90, true);
        panel.init().unwrap();
        let events = &panel.bus.events;

        assert_eq!(events.first(), Some(&Event::Reset));
        assert_eq!(events.get(1), Some(&Event::Command(0x01)));
        assert!(events.contains(&Event::Command(0x3A)));
        let format = position(events, Event::Command(0x3A));
        assert_eq!(events[format + 1], Event::Data(vec![0x55]));
        assert_eq!(events.last(), Some(&Event::Command(0x29)));
    }

    #[test]
    fn init_sets_the_memory_access_byte_for_the_rotation() {
        assert_eq!(madctl(Rotation::Deg0, true), 0x48);
        assert_eq!(madctl(Rotation::Deg90, true), 0x28);
        assert_eq!(madctl(Rotation::Deg180, true), 0x88);
        assert_eq!(madctl(Rotation::Deg270, true), 0xE8);
        assert_eq!(madctl(Rotation::Deg90, false), 0x20);
    }

    #[test]
    fn landscape_frame_sets_a_320_by_240_window_then_sends_pixels() {
        let mut panel = Panel::new(RecordingBus::default(), Rotation::Deg90, true);
        panel.draw_frame(&vec![0xAB; 320 * 240 * 2]).unwrap();
        let events = &panel.bus.events;

        assert_eq!(events[0], Event::Command(0x2A));
        assert_eq!(events[1], Event::Data(vec![0, 0, 0x01, 0x3F]));
        assert_eq!(events[2], Event::Command(0x2B));
        assert_eq!(events[3], Event::Data(vec![0, 0, 0x00, 0xEF]));
        assert_eq!(events[4], Event::Command(0x2C));
        assert_eq!(events[5], Event::Data(vec![0xAB; 320 * 240 * 2]));
    }

    #[test]
    fn rows_set_a_window_from_the_given_row() {
        let mut panel = Panel::new(RecordingBus::default(), Rotation::Deg90, true);
        panel.draw_rows(20, &vec![0x11; 320 * 2 * 20]).unwrap();
        let events = &panel.bus.events;

        assert_eq!(events[1], Event::Data(vec![0, 0, 0x01, 0x3F]));
        assert_eq!(events[3], Event::Data(vec![0, 20, 0, 39]));
        assert_eq!(events[5], Event::Data(vec![0x11; 320 * 2 * 20]));
    }

    #[test]
    fn rows_outside_the_screen_or_cut_short_are_refused() {
        let mut panel = Panel::new(RecordingBus::default(), Rotation::Deg90, true);
        assert!(panel.draw_rows(230, &vec![0; 320 * 2 * 20]).is_err());
        assert!(panel.draw_rows(0, &vec![0; 320 * 2 + 1]).is_err());
        assert!(panel.draw_rows(0, &[]).is_err());
        assert!(panel.bus.events.is_empty());
    }

    #[test]
    fn portrait_frame_has_the_other_window() {
        let mut panel = Panel::new(RecordingBus::default(), Rotation::Deg0, true);
        panel.draw_frame(&vec![0; 240 * 320 * 2]).unwrap();

        assert_eq!(panel.bus.events[1], Event::Data(vec![0, 0, 0x00, 0xEF]));
        assert_eq!(panel.bus.events[3], Event::Data(vec![0, 0, 0x01, 0x3F]));
    }

    #[test]
    fn rejects_a_frame_of_the_wrong_size() {
        let mut panel = Panel::new(RecordingBus::default(), Rotation::Deg90, true);

        let error = panel.draw_frame(&[0; 10]).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(panel.bus.events.is_empty());
    }

    #[test]
    fn rotation_from_degrees_accepts_quarter_turns_only() {
        assert_eq!(Rotation::from_degrees(270), Some(Rotation::Deg270));
        assert_eq!(Rotation::from_degrees(45), None);
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Event {
        Reset,
        Command(u8),
        Data(Vec<u8>),
    }

    #[derive(Default)]
    struct RecordingBus {
        events: Vec<Event>,
    }

    impl Bus for RecordingBus {
        fn reset(&mut self) -> io::Result<()> {
            self.events.push(Event::Reset);
            Ok(())
        }

        fn command(&mut self, command: u8) -> io::Result<()> {
            self.events.push(Event::Command(command));
            Ok(())
        }

        fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.events.push(Event::Data(bytes.to_vec()));
            Ok(())
        }

        fn delay_ms(&mut self, _milliseconds: u64) {}
    }

    fn madctl(rotation: Rotation, bgr: bool) -> u8 {
        let mut panel = Panel::new(RecordingBus::default(), rotation, bgr);
        panel.init().unwrap();
        let events = &panel.bus.events;
        let index = position(events, Event::Command(0x36));
        match &events[index + 1] {
            Event::Data(bytes) => bytes[0],
            other => panic!("expected data after MADCTL, got {other:?}"),
        }
    }

    fn position(events: &[Event], wanted: Event) -> usize {
        events.iter().position(|event| *event == wanted).unwrap()
    }
}
