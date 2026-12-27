//! A panel with a synth that plays what the test says, and its screen in memory.

use std::convert::Infallible;

use embedded_graphics::{Pixel, pixelcolor::Rgb565, prelude::*, primitives::Rectangle};

use synth_core::sequencer::PatternBank;
use synth_prophet::rev2::{ControlMessage, LayerId, LayerMode, LayerPatch, PatchName};
use synth_prophet_rev2_panel::{
    Host, Panel, PatchMirror, SCREEN_HEIGHT, SCREEN_WIDTH, UiStatus,
    ui::{
        mirror::Feed,
        nav::{Buffers, Input, Instrument},
        views::{
            frame::Frame,
            status_bar::{STATUS_BAR_HEIGHT, StatusBar},
        },
    },
};

pub const WIDTH: usize = SCREEN_WIDTH as usize;
pub const BAR_PIXELS: usize = WIDTH * STATUS_BAR_HEIGHT as usize;
/// A colour no view uses.
const UNTOUCHED: Rgb565 = Rgb565::new(1, 0, 1);

pub const ONE_LAYER: Instrument = Instrument {
    voices: 4,
    layers: 1,
};
pub const TWO_LAYERS: Instrument = Instrument {
    voices: 6,
    layers: 2,
};

/// The views, for [`Stage::open`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Place {
    Patches,
    Layers,
    Parameters,
    Matrix,
    Sequencer,
    #[cfg(feature = "settings")]
    Settings,
}

pub struct Stage {
    pub panel: Panel,
    pub status: UiStatus,
    pub mirror: PatchMirror,
    pub feed: Feed,
    pub host: Recorder,
    /// What the synth plays; [`Stage::publish`] shows it.
    pub layer: LayerPatch,
    pub patterns: Option<PatternBank>,
    pub mode: LayerMode,
    pub split: u8,
    pub edit: LayerId,
    layers: usize,
}

impl Stage {
    pub fn new(instrument: Instrument) -> Self {
        Self::with(Panel::new("TEST", instrument), instrument)
    }

    pub fn with(panel: Panel, instrument: Instrument) -> Self {
        Self {
            panel,
            status: UiStatus::new(),
            mirror: PatchMirror::new(),
            feed: Feed::default(),
            host: Recorder::default(),
            layer: LayerPatch::default(),
            patterns: None,
            mode: LayerMode::Normal,
            split: 60,
            edit: LayerId::A,
            layers: instrument.layers,
        }
    }

    /// The panel takes what the synth plays.
    pub fn publish(&mut self) {
        self.feed.program_changed();
        self.feed.publish(
            &self.mirror,
            &self.layer,
            self.patterns.as_ref(),
            self.mode,
            self.split,
            self.edit,
        );
        self.sync();
    }

    pub fn sync(&mut self) {
        self.panel.sync(&self.mirror, &self.status);
    }

    pub fn input(&mut self, inputs: impl IntoIterator<Item = Input>) {
        for input in inputs {
            self.panel.handle(input, &mut self.host);
        }
    }

    pub fn push(&mut self, column: usize) {
        self.input([Input::ValuePress(column), Input::ValueRelease(column)]);
    }

    /// Goes to a view through the menu.
    pub fn open(&mut self, place: Place) {
        let row = self.row_of(place);
        self.open_menu();
        self.input([
            Input::Turn(-20),
            Input::Turn(row as i8),
            Input::Press,
            Input::Release,
        ]);
    }

    pub fn open_menu(&mut self) {
        self.input([Input::Press, Input::Hold, Input::Release]);
    }

    /// Goes to a tab of the view that is open.
    pub fn tab(&mut self, tab: usize) {
        self.input([Input::Turn(-40), Input::Turn(tab as i8)]);
    }

    /// Answers every name the panel asks for.
    pub fn give_names(&mut self) {
        while let Some((bank, program)) = self.panel.missing_name() {
            let name = name_of(bank, program);
            self.panel.set_name(bank, program, &name);
        }
    }

    /// The screen below the status bar as it is now.
    pub fn picture(&mut self) -> Vec<Rgb565> {
        // Makes the panel give a frame, whether it has changed or not.
        self.panel.forget_name(7, 127);
        self.give_names();
        self.picture_as_it_is()
    }

    /// The same, without names for the programs that miss one.
    pub fn picture_as_it_is(&mut self) -> Vec<Rgb565> {
        let mut buffers = Buffers::default();
        let frame = self.panel.frame(&mut buffers).expect("the frame changed");
        draw(&frame)
    }

    /// The status bar after one tick, if it changed.
    pub fn bar(&mut self) -> Option<Vec<Rgb565>> {
        self.panel.tick(&self.status).map(|bar| draw_bar(&bar))
    }

    fn row_of(&self, place: Place) -> usize {
        let places: &[Place] = if self.layers > 1 {
            &[
                Place::Patches,
                Place::Layers,
                Place::Parameters,
                Place::Matrix,
                Place::Sequencer,
                #[cfg(feature = "settings")]
                Place::Settings,
            ]
        } else {
            &[
                Place::Patches,
                Place::Parameters,
                Place::Matrix,
                Place::Sequencer,
                #[cfg(feature = "settings")]
                Place::Settings,
            ]
        };
        places.iter().position(|&at| at == place).unwrap()
    }
}

/// A host that writes down what it is asked.
#[derive(Default)]
pub struct Recorder {
    /// Refuses everything.
    pub refuse: bool,
    pub calls: Vec<Call>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call {
    Control(ControlMessage),
    Load(u8, u8),
    MidiChannel(u8),
    Save(u8, u8),
    Init,
    #[cfg(feature = "settings")]
    Setting(synth_prophet_rev2_panel::ui::settings::SettingChange),
}

impl Recorder {
    fn take(&mut self, call: Call) -> bool {
        self.calls.push(call);
        !self.refuse
    }
}

impl Host for Recorder {
    fn control(&mut self, command: ControlMessage) -> bool {
        self.take(Call::Control(command))
    }

    fn load_program(&mut self, bank: u8, program: u8) -> bool {
        self.take(Call::Load(bank, program))
    }

    fn set_midi_channel(&mut self, channel: u8) -> bool {
        self.take(Call::MidiChannel(channel))
    }

    fn save_program(&mut self, bank: u8, program: u8) -> bool {
        self.take(Call::Save(bank, program))
    }

    fn init_patch(&mut self) -> bool {
        self.take(Call::Init)
    }

    #[cfg(feature = "settings")]
    fn setting(&mut self, change: synth_prophet_rev2_panel::ui::settings::SettingChange) -> bool {
        self.take(Call::Setting(change))
    }
}

/// Draws the frame at once and in the bands of the Micro, which must give the
/// same pixels and leave none out.
pub fn draw(frame: &Frame<'_>) -> Vec<Rgb565> {
    let mut whole = Band::new(0, SCREEN_HEIGHT);
    frame.draw(&mut whole).unwrap();
    let (bar, body) = whole.pixels.split_at(BAR_PIXELS);
    assert!(bar.iter().all(|&pixel| pixel == UNTOUCHED), "over the bar");
    assert!(!body.contains(&UNTOUCHED), "a pixel is left out");

    for top in (STATUS_BAR_HEIGHT..SCREEN_HEIGHT).step_by(STATUS_BAR_HEIGHT as usize) {
        let mut band = Band::new(top as i32, STATUS_BAR_HEIGHT);
        frame.draw(&mut band).unwrap();
        let first = top as usize * WIDTH;
        assert!(
            band.pixels == whole.pixels[first..first + BAR_PIXELS],
            "the band at row {top} differs"
        );
    }
    whole.pixels
}

fn draw_bar(bar: &StatusBar) -> Vec<Rgb565> {
    let mut band = Band::new(0, STATUS_BAR_HEIGHT);
    bar.draw(&mut band).unwrap();
    band.pixels
}

/// A name for every program: long, short and none among them.
pub fn name_of(bank: u8, program: u8) -> PatchName {
    const NAMES: [&str; 9] = [
        "LosVangelis2041",
        "Warm Pad",
        "WWWWWWWWWWWWWWWWWWWW",
        "",
        "Soft Keys (2nd) #4",
        "Sub Bass",
        "i",
        "Glass & Bells ~ 100%",
        "Slow Strings",
    ];
    let mut name = PatchName::new();
    let index = usize::from(bank) * 5 + usize::from(program);
    name.push_str(NAMES[index % NAMES.len()]).unwrap();
    name
}

/// Some rows of the screen.
struct Band {
    area: Rectangle,
    pixels: Vec<Rgb565>,
}

impl Band {
    fn new(top: i32, height: u32) -> Self {
        Self {
            area: Rectangle::new(Point::new(0, top), Size::new(SCREEN_WIDTH, height)),
            pixels: vec![UNTOUCHED; WIDTH * height as usize],
        }
    }
}

impl Dimensions for Band {
    fn bounding_box(&self) -> Rectangle {
        self.area
    }
}

impl DrawTarget for Band {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Rgb565>>,
    {
        for Pixel(point, color) in pixels {
            if self.area.contains(point) {
                let row = (point.y - self.area.top_left.y) as usize;
                self.pixels[row * WIDTH + point.x as usize] = color;
            }
        }
        Ok(())
    }

    // Most pixels are drawn this way.
    fn fill_solid(&mut self, area: &Rectangle, color: Rgb565) -> Result<(), Self::Error> {
        let shown = area.intersection(&self.area);
        let first = shown.top_left - self.area.top_left;
        for row in 0..shown.size.height as usize {
            let start = (first.y as usize + row) * WIDTH + first.x as usize;
            self.pixels[start..start + shown.size.width as usize].fill(color);
        }
        Ok(())
    }
}
