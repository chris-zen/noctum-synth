//! Render checksums kept in a file per build shape.
//!
//! A test renders named cases, hashes every output sample's bits and compares
//! the hashes with `tests/fixtures/render_golden/<build>.txt`. The file holds
//! one `name hash` line per case. Run with `NOCTUM_BLESS_RENDER_GOLDEN=1` to
//! write it from the engine as it is; do that only on an engine whose output
//! is known to be right, then refactor against the file.
//!
//! The checksums hold on every host: the engine and these tests take their
//! maths from `synth_core::math` and `libm`, never from the operating system.
//! x86 needs `RUSTFLAGS="-C target-feature=+fma"`, as CI sets, to round like
//! 64-bit ARM.

use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

pub const BLESS_VAR: &str = "NOCTUM_BLESS_RENDER_GOLDEN";

/// Features that change what the engine renders. The file name lists the
/// enabled ones, so each build shape has its own checksums.
const SHAPE_FEATURES: [(&str, bool); 40] = [
    ("wide-1", cfg!(feature = "wide-1")),
    ("wide-2", cfg!(feature = "wide-2")),
    ("wide-3", cfg!(feature = "wide-3")),
    ("wide-4", cfg!(feature = "wide-4")),
    ("wide-8", cfg!(feature = "wide-8")),
    ("voice-block-1", cfg!(feature = "voice-block-1")),
    ("voice-block-2", cfg!(feature = "voice-block-2")),
    ("voice-block-3", cfg!(feature = "voice-block-3")),
    // Also the default with `wide-4`, which has no feature of its own.
    ("voice-block-4", synth_core::VOICES_PER_BLOCK == 4),
    ("voice-packs-1", cfg!(feature = "voice-packs-1")),
    ("voice-packs-2", cfg!(feature = "voice-packs-2")),
    ("voice-packs-3", cfg!(feature = "voice-packs-3")),
    ("voice-packs-4", cfg!(feature = "voice-packs-4")),
    ("voice-packs-6", cfg!(feature = "voice-packs-6")),
    ("voice-packs-8", cfg!(feature = "voice-packs-8")),
    ("fast-math", cfg!(feature = "fast-math")),
    ("downsampling", cfg!(feature = "downsampling")),
    ("downsampling-3-2", cfg!(feature = "downsampling-3-2")),
    ("downsampling-4-3", cfg!(feature = "downsampling-4-3")),
    ("oscillator-polyblep", cfg!(feature = "oscillator-polyblep")),
    ("filter-all", cfg!(feature = "filter-all")),
    ("filter-ota-cascade", cfg!(feature = "filter-ota-cascade")),
    ("filter-ota-lite", cfg!(feature = "filter-ota-lite")),
    (
        "filter-transistor-ladder",
        cfg!(feature = "filter-transistor-ladder"),
    ),
    ("filter-cascaded-svf", cfg!(feature = "filter-cascaded-svf")),
    (
        "filter-state-variable",
        cfg!(feature = "filter-state-variable"),
    ),
    ("filter-pass-through", cfg!(feature = "filter-pass-through")),
    ("filter-oversampling", cfg!(feature = "filter-oversampling")),
    ("reverb-all", cfg!(feature = "reverb-all")),
    ("reverb-fdn4", cfg!(feature = "reverb-fdn4")),
    ("reverb-fdn8", cfg!(feature = "reverb-fdn8")),
    ("reverb-fdn16", cfg!(feature = "reverb-fdn16")),
    ("reverb-fdn", cfg!(feature = "reverb-fdn")),
    ("reverb-plate", cfg!(feature = "reverb-plate")),
    ("reverb-hall", cfg!(feature = "reverb-hall")),
    ("reverb-spring", cfg!(feature = "reverb-spring")),
    ("reverb-convolution", cfg!(feature = "reverb-convolution")),
    ("engine-analog-rev2", cfg!(feature = "engine-analog-rev2")),
    (
        "engine-measured-rev2",
        cfg!(feature = "engine-measured-rev2"),
    ),
    ("engine-analog-fast", cfg!(feature = "engine-analog-fast")),
];

/// Order-sensitive hash of the bits of every sample.
#[derive(Clone, Copy)]
pub struct RenderHash(u64);

impl RenderHash {
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn add(&mut self, samples: &[f32]) {
        for sample in samples {
            for byte in sample.to_bits().to_le_bytes() {
                self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Checksums of named cases, checked against (or blessed into) the file of
/// this build shape under `group`.
pub struct Golden {
    group: &'static str,
    label: String,
    cases: Vec<(String, u64)>,
}

impl Golden {
    pub const fn new(group: &'static str) -> Self {
        Self {
            group,
            label: String::new(),
            cases: Vec::new(),
        }
    }

    /// Names how the cases were rendered in a failure.
    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn record(&mut self, name: impl Into<String>, hash: RenderHash) {
        self.cases.push((name.into(), hash.value()));
    }

    /// Writes the file when blessing; otherwise fails on every case whose
    /// checksum differs or is missing.
    pub fn finish(self) {
        let path = golden_path(self.group);
        if std::env::var_os(BLESS_VAR).is_some() {
            let mut text = String::new();
            for (name, hash) in &self.cases {
                writeln!(text, "{name} {hash:016x}").unwrap();
            }
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            eprintln!("blessed {} cases into {}", self.cases.len(), path.display());
            return;
        }
        let stored = read_stored(&path);
        let mut failures = Vec::new();
        for (name, hash) in &self.cases {
            match stored.iter().find(|(stored_name, _)| stored_name == name) {
                Some((_, stored_hash)) if stored_hash == hash => {}
                Some((_, stored_hash)) => {
                    failures.push(format!("{name}: {hash:016x}, golden {stored_hash:016x}"))
                }
                None => failures.push(format!("{name}: not in the golden file")),
            }
        }
        assert!(
            failures.is_empty(),
            "{} of {} renders ({}) differ from {}:\n{}",
            failures.len(),
            self.cases.len(),
            self.label,
            path.display(),
            failures.join("\n")
        );
    }
}

fn golden_path(group: &str) -> PathBuf {
    let shape: Vec<&str> = SHAPE_FEATURES
        .iter()
        .filter(|(_, enabled)| *enabled)
        .map(|(name, _)| *name)
        .collect();
    let file = format!("{group}--{}.txt", shape.join("+"));
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/render_golden")
        .join(file)
}

fn read_stored(path: &Path) -> Vec<(String, u64)> {
    let text = fs::read_to_string(path).unwrap_or_else(|error| {
        panic!(
            "no golden checksums at {} ({error}); bless them from an engine known to be right with {BLESS_VAR}=1",
            path.display()
        )
    });
    text.lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(name, hash)| (name.to_owned(), u64::from_str_radix(hash, 16).unwrap()))
        .collect()
}
