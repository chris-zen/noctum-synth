//! Every screen of the panel, drawn as a player reaches it, saved as PNG under
//! `target/chimera-screens/` and pinned by a hash of its pixels.
//!
//! After a change that is meant to be seen, look at the pictures, then run with
//! `UPDATE_GOLDEN=1` to write `golden/screens.txt` again.

use std::{fmt::Write as _, fs, path::PathBuf};

use embedded_graphics::{
    pixelcolor::{Rgb565, Rgb888},
    prelude::*,
};

use synth_chimera::{FACTORY_PATCHES, ParamId, Patch};
use synth_chimera_panel::{Buffers, Feed, Host, Input, Panel, PatchMirror, UiStatus};
use synth_core::{ControlMessage, midi::clock::MidiClockMode};
use synth_panel::{
    SCREEN_HEIGHT, SCREEN_WIDTH,
    testing::{Band, UNTOUCHED, pixels},
};

const WIDTH: usize = SCREEN_WIDTH as usize;
const HEIGHT: usize = SCREEN_HEIGHT as usize;
const HASHES: &str = "tests/golden/screens.txt";
const PICTURES: &str = "../target/chimera-screens";
/// Screens of a contact sheet, and the room between them.
const SHEET_COLUMNS: usize = 4;
const SHEET_ROWS: usize = 4;
const GAP: usize = 6;
const TABS: [&str; 12] = [
    "exciter",
    "resonator",
    "play",
    "env",
    "lfo",
    "env2",
    "lfo2",
    "arp",
    "clock",
    "delay",
    "reverb",
    "misc",
];
const EXCITERS: [&str; 6] = ["saw", "noise", "mallet", "fm", "wavetable", "additive"];
const RESONATORS: [&str; 6] = ["dry", "string", "modal", "filter", "comb", "tube"];

#[test]
fn every_screen_is_as_approved() {
    let mut shots = Vec::new();
    pages(&mut shots);
    models(&mut shots);
    states(&mut shots);
    extremes(&mut shots);
    matrix(&mut shots);
    patches(&mut shots);
    save_pictures(&shots);
    check_hashes(&shots);
}

/// A panel with the synth behind it.
struct Stage {
    panel: Panel,
    status: UiStatus,
    mirror: PatchMirror,
    feed: Feed,
    patch: Patch,
    clock: MidiClockMode,
    running: bool,
}

impl Stage {
    fn new(patch: Patch) -> Self {
        let mut stage = Self {
            panel: Panel::new("CHIMERA").with_program_actions(),
            status: UiStatus::new(),
            mirror: PatchMirror::new(),
            feed: Feed::default(),
            patch,
            clock: MidiClockMode::Off,
            running: false,
        };
        stage.status.set_audio_streaming(true);
        stage.status.set_midi_connected(true);
        stage.status.set_voices(1);
        stage.status.set_voice_mask(1);
        stage.show();
        stage
    }

    /// The synth plays `patch` now.
    fn show(&mut self) {
        self.feed.program_changed();
        self.feed.publish(
            &self.mirror,
            &self.status,
            &self.patch,
            self.clock,
            self.running,
        );
        self.panel.sync(&self.mirror, &self.status);
    }

    fn input(&mut self, input: Input) {
        self.panel.handle(input, &mut Deaf);
        self.answer_names();
    }

    fn answer_names(&mut self) {
        while let Some((bank, program)) = self.panel.missing_name() {
            let name = match (bank, program) {
                (0, n) => FACTORY_PATCHES.get(usize::from(n)).map(|it| it.name()),
                (_, 0) => Some("Round Bass 2"),
                (_, 2) => Some("A patch name of 24 chars"),
                _ => None,
            };
            self.panel.set_name(bank, program, name.unwrap_or("Empty"));
        }
    }

    fn push(&mut self, column: usize) {
        self.input(Input::ValuePress(column));
        self.input(Input::ValueRelease(column));
    }

    fn click(&mut self) {
        self.input(Input::Press);
        self.input(Input::Release);
    }

    /// Shift and a push of a value encoder.
    fn jump(&mut self, column: usize) {
        self.input(Input::Shift(true));
        self.input(Input::ValuePress(column));
        self.input(Input::Shift(false));
    }

    fn tab(&mut self, tab: &str) {
        let at = TABS.iter().position(|&it| it == tab).unwrap();
        self.jump(1);
        self.input(Input::Turn(-20));
        self.input(Input::Turn(at as i8));
    }

    /// The whole screen, which bands of the Micro's height draw the same.
    fn picture(&mut self) -> Vec<Rgb565> {
        let mut bar = self.panel.tick(&self.status);
        // The load on show is that of a window of ticks.
        for _ in 0..16 {
            self.status.add_load(31, 100);
            self.status.add_output(&[(0.2, 0.17)]);
            bar = self.panel.tick(&self.status).or(bar);
        }
        let bar = bar.expect("a new panel has a status bar");
        // Any change of a setting that shows redraws.
        self.panel.set_autoload(true);
        self.panel.set_autoload(false);
        let mut buffers = Buffers::default();
        let frame = self.panel.frame(&mut buffers).expect("it changed");
        let whole = pixels(|screen| {
            bar.draw(screen)?;
            frame.draw(screen)
        });
        assert!(!whole.contains(&UNTOUCHED), "a pixel was left out");
        let mut rows = Vec::new();
        for top in (0..SCREEN_HEIGHT).step_by(20) {
            let mut band = Band::new(top as i32, 20);
            if top == 0 {
                bar.draw(&mut band).unwrap();
            }
            frame.draw(&mut band).unwrap();
            rows.extend(band.pixels);
        }
        assert!(rows == whole, "bands draw another picture");
        whole
    }
}

/// A host that takes all it is asked and does nothing.
struct Deaf;

impl Host for Deaf {
    fn control(&mut self, _: ControlMessage) -> bool {
        true
    }

    fn load_program(&mut self, _: u8, _: u8) -> bool {
        true
    }
}

type Shots = Vec<(String, Vec<Rgb565>)>;

fn take(shots: &mut Shots, stage: &mut Stage, name: impl Into<String>) {
    let name = name.into();
    assert!(!shots.iter().any(|(it, _)| *it == name), "{name} twice");
    let picture = stage.picture();
    shots.push((name, picture));
}

fn patch(values: &[(ParamId, f32)]) -> Patch {
    let mut patch = Patch::DEFAULT;
    for &(id, value) in values {
        patch.set_param(id, value);
    }
    patch
}

/// The sound of the mockup, with two routes.
fn shown() -> Patch {
    patch(&[
        (ParamId::Mod1Source, 3.0),
        (ParamId::Mod1Destination, 4.0),
        (ParamId::Mod1Amount, 0.2),
        (ParamId::Mod2Source, 1.0),
        (ParamId::Mod2Destination, 3.0),
        (ParamId::Mod2Amount, 0.3),
        (ParamId::EnvelopeAttack, 0.1),
        (ParamId::EnvelopeDecay, 0.5),
        (ParamId::EnvelopeSustain, 0.7),
        (ParamId::EnvelopeRelease, 0.4),
    ])
}

/// Every tab with the sound of the mockup, and the view menu.
fn pages(shots: &mut Shots) {
    let mut stage = Stage::new(shown());
    for tab in TABS {
        stage.tab(tab);
        take(shots, &mut stage, format!("tab-{tab}"));
    }
    stage.tab("play");
    stage.input(Input::Press);
    stage.input(Input::Hold);
    stage.input(Input::Release);
    take(shots, &mut stage, "menu");
}

/// Each model's page, its settings under More, and the list of models.
fn models(shots: &mut Shots) {
    let settings = [
        (ParamId::SawScrape, 0.3),
        (ParamId::SawWidth, 0.6),
        (ParamId::NoiseDensity, 0.4),
        (ParamId::MalletWeight, -0.5),
        (ParamId::FmFine, 0.35),
        (ParamId::FmFeedback, 0.2),
        (ParamId::WavetableBank, 2.0),
        (ParamId::WavetableDetune, 0.4),
        (ParamId::AdditivePartials, 0.75),
        (ParamId::AdditiveOddEven, -1.0),
        (ParamId::StringStrike, 0.5),
        (ParamId::StringPickup, 0.25),
        (ParamId::ModalStrike, -0.4),
        (ParamId::ModalPickup, 0.8),
        (ParamId::FilterMode, 1.0),
        (ParamId::FilterDrive, 0.3),
        (ParamId::CombPolarity, 1.0),
        (ParamId::CombTuning, 0.44),
        (ParamId::TubeBreath, 1.0),
        (ParamId::TubeReed, -0.25),
    ];
    for (tab, engine, names) in [
        ("exciter", ParamId::ExciterEngine, EXCITERS),
        ("resonator", ParamId::ResonatorEngine, RESONATORS),
    ] {
        let mut stage = Stage::new(patch(&settings));
        stage.tab(tab);
        for (at, name) in names.into_iter().enumerate() {
            stage.patch.set_param(engine, at as f32);
            stage.show();
            take(shots, &mut stage, format!("{tab}-{name}"));
            if name == "dry" {
                continue;
            }
            stage.push(1);
            take(shots, &mut stage, format!("{tab}-{name}-more"));
            stage.push(1);
        }
        stage.patch.set_param(engine, 2.0);
        stage.show();
        stage.click();
        take(shots, &mut stage, format!("{tab}-list"));
    }
}

/// What the switches and the choices change on their pages.
fn states(shots: &mut Shots) {
    let mut stage = Stage::new(patch(&[
        (ParamId::LfoClockSync, 1.0),
        (ParamId::LfoSyncDivision, 7.0),
        (ParamId::LfoWave, 2.0),
        (ParamId::DelaySync, 7.0),
        (ParamId::ArpEnabled, 1.0),
        (ParamId::ArpHold, 1.0),
        (ParamId::ArpRelatch, 1.0),
        (ParamId::ArpMode, 2.0),
        (ParamId::ArpRange, 2.0),
        (ParamId::ArpRepeats, 1.0),
        (ParamId::ClockDivide, 8.0),
        (ParamId::PlayLegato, 1.0),
    ]));
    for tab in ["lfo", "delay", "arp", "play"] {
        stage.tab(tab);
        take(shots, &mut stage, format!("on-{tab}"));
    }
    stage.clock = MidiClockMode::Slave;
    stage.show();
    stage.tab("clock");
    take(shots, &mut stage, "on-clock-midi");
    for (name, wave) in [("square", 3.0), ("random", 4.0), ("saw", 1.0)] {
        stage.patch.set_param(ParamId::LfoWave, wave);
        stage.patch.set_param(ParamId::LfoClockSync, 0.0);
        stage.show();
        stage.tab("lfo");
        take(shots, &mut stage, format!("lfo-{name}"));
    }
    stage.panel.set_midi_channel(16);
    stage.status.set_master_volume(0.03);
    stage.show();
    stage.tab("misc");
    take(shots, &mut stage, "misc-quiet");
}

/// Every knob at both of its ends, and arcs that reach past them.
fn extremes(shots: &mut Shots) {
    for (end, top) in [("lowest", false), ("highest", true)] {
        let mut patch = Patch::DEFAULT;
        for id in ParamId::ALL {
            let spec = id.spec();
            patch.set_param(id, if top { spec.max } else { spec.min });
        }
        // Routes to the knobs with arcs, as far as they go.
        for (slot, destination) in [0, 1, 2, 3, 4, 5, 7].into_iter().enumerate() {
            let [source, to, amount] = synth_chimera::MOD_SLOT_PARAMS[slot];
            patch.set_param(source, 1.0);
            patch.set_param(to, destination as f32);
            patch.set_param(amount, 1.0);
        }
        patch.set_param(ParamId::LfoClockSync, 0.0);
        patch.set_param(ParamId::DelaySync, 0.0);
        patch.set_param(ParamId::ExciterLevel, f32::from(u8::from(top)));
        let mut stage = Stage::new(patch);
        for tab in TABS {
            stage.tab(tab);
            take(shots, &mut stage, format!("{end}-{tab}"));
        }
    }
}

fn matrix(shots: &mut Shots) {
    let mut stage = Stage::new(Patch::DEFAULT);
    stage.jump(2);
    take(shots, &mut stage, "matrix-empty");
    for (slot, params) in synth_chimera::MOD_SLOT_PARAMS.into_iter().enumerate() {
        let [source, destination, amount] = params;
        stage.patch.set_param(source, ((slot % 5) + 1) as f32);
        stage.patch.set_param(destination, ((slot + 3) % 8) as f32);
        let share = 1.0 - slot as f32 * 0.3;
        stage.patch.set_param(amount, share.max(-1.0));
    }
    stage.patch.set_param(ParamId::Mod6Source, 0.0);
    stage.show();
    take(shots, &mut stage, "matrix-full");
    stage.input(Input::Turn(20));
    take(shots, &mut stage, "matrix-last");
}

fn patches(shots: &mut Shots) {
    let mut stage = Stage::new(shown());
    stage.status.set_program(0, 0);
    stage.show();
    stage.jump(0);
    stage.answer_names();
    take(shots, &mut stage, "patches-factory-loaded");
    stage.running = true;
    stage.show();
    take(shots, &mut stage, "patches-sequence-running");
    stage.running = false;
    stage.show();
    stage.input(Input::Turn(21));
    stage.input(Input::Turn(2));
    take(shots, &mut stage, "patches-across-banks");
    stage.status.set_program(1, 0);
    stage.status.mark_edited();
    stage.show();
    stage.input(Input::ValueTurn(0, 2));
    take(shots, &mut stage, "patches-user-edited");
    stage.input(Input::Turn(2));
    stage.push(1);
    take(shots, &mut stage, "patches-save-question");
    stage.input(Input::Turn(1));
    stage.input(Input::ValueTurn(0, -1));
    take(shots, &mut stage, "patches-factory-only");
    stage.input(Input::Turn(127));
    take(shots, &mut stage, "patches-factory-end");
    stage.input(Input::ValueTurn(0, 1));
    stage.input(Input::Turn(127));
    take(shots, &mut stage, "patches-user-end");
}

fn save_pictures(shots: &Shots) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(PICTURES);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    for (name, picture) in shots {
        write_png(&folder.join(format!("{name}.png")), picture, WIDTH, HEIGHT);
    }
    let width = SHEET_COLUMNS * (WIDTH + GAP) + GAP;
    let height = SHEET_ROWS * (HEIGHT + GAP) + GAP;
    let between = Rgb565::new(20, 10, 20);
    for (sheet, screens) in shots.chunks(SHEET_COLUMNS * SHEET_ROWS).enumerate() {
        let mut pixels = vec![between; width * height];
        for (at, (_, picture)) in screens.iter().enumerate() {
            let left = GAP + (at % SHEET_COLUMNS) * (WIDTH + GAP);
            let top = GAP + (at / SHEET_COLUMNS) * (HEIGHT + GAP);
            for (row, line) in picture.chunks(WIDTH).enumerate() {
                let start = (top + row) * width + left;
                pixels[start..start + WIDTH].copy_from_slice(line);
            }
        }
        let path = folder.join(format!("sheet-{:02}.png", sheet + 1));
        write_png(&path, &pixels, width, height);
    }
}

fn write_png(path: &std::path::Path, pixels: &[Rgb565], width: usize, height: usize) {
    let file = fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = pixels
        .iter()
        .flat_map(|&pixel| {
            let color = Rgb888::from(pixel);
            [color.r(), color.g(), color.b()]
        })
        .collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&bytes).unwrap();
}

fn check_hashes(shots: &Shots) {
    let mut found = String::new();
    for (name, picture) in shots {
        writeln!(found, "{name}\t{:016x}", hash(picture)).unwrap();
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(HASHES);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(path, found).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap();
    let differ: Vec<&str> = found
        .lines()
        .filter(|line| !expected.lines().any(|it| it == *line))
        .collect();
    assert!(
        differ.is_empty(),
        "{} screens differ, see target/chimera-screens/: {differ:?}",
        differ.len()
    );
    assert_eq!(found.lines().count(), expected.lines().count());
}

/// 64-bit FNV-1a over all pixels.
fn hash(pixels: &[Rgb565]) -> u64 {
    pixels
        .iter()
        .flat_map(|&pixel| pixel.into_storage().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}
