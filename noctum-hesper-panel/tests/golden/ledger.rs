//! A file of hashes, checked line by line as the pictures are made.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::PathBuf};

use embedded_graphics::{
    pixelcolor::{Rgb565, Rgb888},
    prelude::*,
};
use noctum_panel::views::status_bar::STATUS_BAR_HEIGHT;

use crate::stage::WIDTH;

/// Writes the files instead of checking them.
const UPDATE: &str = "UPDATE_GOLDEN";
/// Saves every picture as PNG under `target/hesper-screens/`, for the user guide.
const SAVE: &str = "SAVE_SCREENS";
const PICTURES: &str = "../target/hesper-screens";

pub struct Ledger {
    file: &'static str,
    expected: BTreeMap<String, u64>,
    found: Vec<(String, u64)>,
    wrong: Vec<String>,
    update: bool,
}

impl Ledger {
    pub fn open(file: &'static str) -> Self {
        let update = std::env::var_os(UPDATE).is_some();
        let expected = if update {
            BTreeMap::new()
        } else {
            let path = path_of(file);
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            text.lines().map(parse).collect()
        };
        Self {
            file,
            expected,
            found: Vec::new(),
            wrong: Vec::new(),
            update,
        }
    }

    /// Checks `hash` against the line `name`. If it differs, the picture goes to
    /// a file that a person can look at.
    pub fn check(&mut self, name: String, hash: u64, picture: &[Rgb565]) {
        assert!(
            !self.found.iter().any(|(found, _)| *found == name),
            "{name} is used twice"
        );
        if std::env::var_os(SAVE).is_some() {
            save_png(&name, picture);
        }
        if !self.update && self.expected.get(&name) != Some(&hash) {
            let path = write_picture(self.file, &name, picture);
            self.wrong.push(format!("{name}, see {}", path.display()));
        }
        self.found.push((name, hash));
    }

    /// Fails if a line differed, was missing or is no longer made.
    pub fn close(self) {
        if self.update {
            let mut text = String::new();
            for (name, hash) in &self.found {
                writeln!(text, "{name}\t{hash:016x}").unwrap();
            }
            fs::write(path_of(self.file), text).unwrap();
            return;
        }
        assert!(
            self.wrong.is_empty(),
            "{} of {} lines of {} differ:\n{}",
            self.wrong.len(),
            self.found.len(),
            self.file,
            self.wrong.join("\n")
        );
        for name in self.expected.keys() {
            assert!(
                self.found.iter().any(|(found, _)| found == name),
                "{name} of {} is no longer made",
                self.file
            );
        }
    }
}

/// 64-bit FNV-1a.
#[derive(Clone, Copy)]
pub struct Hasher(u64);

impl Hasher {
    pub fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn picture(&mut self, pixels: &[Rgb565]) {
        for pixel in pixels {
            self.write(&pixel.into_storage().to_le_bytes());
        }
    }

    pub fn finish(self) -> u64 {
        self.0
    }
}

pub fn hash_of(pixels: &[Rgb565]) -> u64 {
    let mut hasher = Hasher::new();
    hasher.picture(pixels);
    hasher.finish()
}

fn path_of(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(file)
}

/// `name<TAB>hash`
fn parse(line: &str) -> (String, u64) {
    let (name, hash) = line.split_once('\t').expect("a name, a tab and a hash");
    (name.into(), u64::from_str_radix(hash, 16).unwrap())
}

fn save_png(name: &str, pixels: &[Rgb565]) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(PICTURES);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{}.png", name.replace(['/', ' '], "-")));
    // A screen's frame leaves the status bar's rows empty: cut them off.
    let bar = STATUS_BAR_HEIGHT as usize * WIDTH;
    let empty = pixels.len() > bar && pixels[..bar].iter().all(|&it| it == pixels[0]);
    let pixels = if empty { &pixels[bar..] } else { pixels };
    let file = std::io::BufWriter::new(fs::File::create(path).unwrap());
    let height = (pixels.len() / WIDTH) as u32;
    let mut encoder = png::Encoder::new(file, WIDTH as u32, height);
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

fn write_picture(file: &str, name: &str, pixels: &[Rgb565]) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("golden")
        .join(file.trim_end_matches(".txt"));
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(format!("{}.ppm", name.replace(['/', ' '], "-")));
    let mut bytes = format!("P6 {WIDTH} {} 255\n", pixels.len() / WIDTH).into_bytes();
    for pixel in pixels {
        let wide = |value: u8, max: u8| (u16::from(value) * 255 / u16::from(max)) as u8;
        bytes.extend([
            wide(pixel.r(), Rgb565::MAX_R),
            wide(pixel.g(), Rgb565::MAX_G),
            wide(pixel.b(), Rgb565::MAX_B),
        ]);
    }
    fs::write(&path, bytes).unwrap();
    path
}
