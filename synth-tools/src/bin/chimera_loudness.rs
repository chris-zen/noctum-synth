//! Loudness report of the Chimera instrument over a grid of engines, notes and
//! macro settings, and how much each part of a macro's travel changes.
//!
//! Loudness is that of the loudest 100 ms of a note, K-weighted as in ITU-R
//! BS.1770. With `--max-spread` it fails if all sounds with a resonator together
//! spread wider than that, so that a script can check it.

use std::{
    f64::consts::TAU,
    fmt::{self, Display, Write},
    process::ExitCode,
    thread,
};

use clap::Parser;
use num_complex::Complex64;
use rustfft::FftPlanner;

use synth_chimera::{
    ExciterEngine, ParamId, Patch, ResonatorEngine, SynthEngine, delay_memory_len,
};

/// The weighting filters are for this rate.
const SAMPLE_RATE: usize = 48_000;
const NOTES: [u8; 7] = [24, 36, 48, 60, 72, 84, 96];
const STEPS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
const VELOCITIES: [f32; 5] = [0.1, 0.25, 0.5, 0.75, 1.0];
/// A struck and a held setting of Contour.
const CONTOURS: [(&str, f32); 2] = [("struck", 0.1), ("held", 0.9)];
const HELD_SECONDS: f32 = 1.0;
const WINDOW: usize = SAMPLE_RATE / 10;
/// Bands this far below the loudest one count as silent.
const BAND_FLOOR_DB: f64 = -40.0;
const MACROS: [ParamId; 6] = [
    ParamId::ExciterColour,
    ParamId::ExciterShape,
    ParamId::ExciterContour,
    ParamId::ResonatorStructure,
    ParamId::ResonatorBrightness,
    ParamId::ResonatorDamping,
];

#[derive(Parser)]
#[command(about = "Report the loudness of the Chimera synth over notes and macros")]
struct Args {
    /// Fail if the sounds with a resonator, of all engines together, spread wider
    /// than this, in dB.
    #[arg(long)]
    max_spread: Option<f64>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let mut combinations = Vec::new();
    for exciter in ExciterEngine::ALL {
        for resonator in ResonatorEngine::ALL {
            for (name, contour) in CONTOURS {
                let mut patch = Patch::default();
                patch.exciter.engine = exciter;
                patch.exciter.contour = contour;
                patch.resonator.engine = resonator;
                let title = format!("{} into {}, {name}", exciter.name(), resonator.name());
                combinations.push((title, patch));
            }
        }
    }
    let reports: Vec<_> = thread::scope(|scope| {
        let running: Vec<_> = combinations
            .iter()
            .map(|(_, patch)| scope.spawn(|| report(patch)))
            .collect();
        let results = running.into_iter().map(|report| report.join());
        results.map(|report| report.expect("no panic")).collect()
    });
    let mut widest = 0.0_f64;
    let mut with_resonator = Range::EMPTY;
    for ((title, patch), (text, range)) in combinations.iter().zip(reports) {
        println!("\n## {title}\n\n{text}");
        if patch.resonator.engine != ResonatorEngine::Dry {
            widest = widest.max(range.spread());
            with_resonator = with_resonator.with(range.low).with(range.high);
        }
    }
    println!("\nWidest spread of one combination with a resonator: {widest:.1} dB");
    println!("All with a resonator: {with_resonator}");
    match args.max_spread {
        Some(limit) if with_resonator.spread() > limit => {
            eprintln!("wider than {limit} dB");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

/// The lowest and the highest of some levels.
#[derive(Clone, Copy)]
struct Range {
    low: f64,
    high: f64,
}

impl Range {
    const EMPTY: Self = Self {
        low: f64::MAX,
        high: f64::MIN,
    };

    fn with(self, level: f64) -> Self {
        Self {
            low: self.low.min(level),
            high: self.high.max(level),
        }
    }

    fn spread(self) -> f64 {
        self.high - self.low
    }
}

impl Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { low, high } = self;
        write!(f, "{low:.1} to {high:.1}, spread {:.1} dB", self.spread())
    }
}

/// The report of one combination, and the range of its grid.
fn report(centre: &Patch) -> (String, Range) {
    let mut text = String::new();
    let _ = write!(text, "{:<18}", "LUFS at note");
    for note in NOTES {
        let _ = write!(text, "{note:>7}");
    }
    let _ = writeln!(text, "   change per quarter turn, dB");

    let mut all = Vec::new();
    for id in MACROS {
        // How much the sound changes from each step to the next, over notes.
        let mut changes = [0.0; STEPS.len() - 1];
        let mut rows = [[0.0; NOTES.len()]; STEPS.len()];
        for (column, note) in NOTES.into_iter().enumerate() {
            let sounds = STEPS.map(|step| {
                let mut patch = *centre;
                patch.set_param(id, step);
                play(&patch, note, 0.8)
            });
            for (row, sound) in sounds.iter().enumerate() {
                rows[row][column] = loudness(sound);
            }
            let bands = sounds.each_ref().map(|sound| spectrum(sound));
            for (change, pair) in changes.iter_mut().zip(bands.windows(2)) {
                *change += distance(&pair[0], &pair[1]) / NOTES.len() as f64;
            }
        }
        for (step, row) in STEPS.into_iter().zip(rows) {
            let _ = write!(text, "{:<10} {step:>5.2}  ", id.spec().label);
            for level in row {
                let _ = write!(text, "{level:>7.1}");
            }
            text.push('\n');
            all.extend(row);
        }
        let changes = changes.map(|change| format!("{change:5.1}")).join(" ");
        let _ = writeln!(text, "{:>69}{changes}", "");
    }

    let _ = write!(text, "{:<18}", "Velocity (60)");
    for velocity in VELOCITIES {
        let level = loudness(&play(centre, 60, velocity));
        let _ = write!(text, "  {velocity:.2}: {level:.1}");
    }
    text.push('\n');

    let range = all.into_iter().fold(Range::EMPTY, Range::with);
    let _ = writeln!(text, "Range {range}");
    (text, range)
}

/// A note held for [`HELD_SECONDS`].
fn play(patch: &Patch, note: u8, velocity: f32) -> Vec<f64> {
    let rate = SAMPLE_RATE as f32;
    let memory = vec![0.0; delay_memory_len(rate)];
    let mut engine = SynthEngine::new(rate, memory).expect("the memory is long enough");
    engine.apply_patch(patch);
    engine.note_on(note, velocity);
    let mut samples = vec![0.0; (HELD_SECONDS * rate) as usize];
    engine.process_interleaved(&mut samples, 1);
    samples.into_iter().map(f64::from).collect()
}

/// The loudest window in LUFS, or -100 for silence.
fn loudness(samples: &[f64]) -> f64 {
    let shelf = biquad(
        samples,
        [
            1.535_124_859_586_97,
            -2.691_696_189_406_38,
            1.198_392_810_852_85,
        ],
        [-1.690_659_293_182_41, 0.732_480_774_215_85],
    );
    let weighted = biquad(
        &shelf,
        [1.0, -2.0, 1.0],
        [-1.990_047_454_833_98, 0.990_072_250_366_21],
    );
    let loudest = weighted
        .windows(WINDOW)
        .step_by(WINDOW / 10)
        .map(|window| window.iter().map(|x| x * x).sum::<f64>() / WINDOW as f64)
        .fold(0.0, f64::max);
    (-0.691 + 10.0 * loudest.max(1e-12).log10()).max(-100.0)
}

fn biquad(samples: &[f64], b: [f64; 3], a: [f64; 2]) -> Vec<f64> {
    let (mut first, mut second) = (0.0, 0.0);
    samples
        .iter()
        .map(|&x| {
            let y = b[0] * x + first;
            first = b[1] * x - a[0] * y + second;
            second = b[2] * x - a[1] * y;
            y
        })
        .collect()
}

/// Levels in dB in bands of 50 cents, of the start of the note and of what
/// follows, so that a stretched partial shows and so does a change of the decay.
fn spectrum(samples: &[f64]) -> Vec<f64> {
    let quarter = samples.len() / 4;
    [
        &samples[..quarter],
        &samples[quarter..2 * quarter],
        &samples[3 * quarter..],
    ]
    .into_iter()
    .flat_map(band_levels)
    .collect()
}

fn band_levels(samples: &[f64]) -> Vec<f64> {
    let len = samples.len();
    let mut bins: Vec<_> = samples
        .iter()
        .enumerate()
        .map(|(index, x)| {
            let window = 0.5 - 0.5 * (TAU * index as f64 / len as f64).cos();
            Complex64::new(x * window / len as f64, 0.0)
        })
        .collect();
    FftPlanner::new().plan_fft_forward(len).process(&mut bins);
    let hertz_per_bin = SAMPLE_RATE as f64 / len as f64;
    (0..160)
        .map(|band| {
            let centre = 160.0 * (f64::from(band) / 24.0).exp2() / hertz_per_bin;
            // Half of 50 cents, or as far as the window smears a partial.
            let reach = (0.0145 * centre).max(1.5);
            let (first, last) = ((centre - reach) as usize, (centre + reach) as usize);
            let power: f64 = bins[first..=last].iter().map(|bin| bin.norm_sqr()).sum();
            10.0 * power.max(1e-14).log10()
        })
        .collect()
}

/// Mean difference of two spectra over the bands that either one sounds in.
fn distance(a: &[f64], b: &[f64]) -> f64 {
    let loudest = a.iter().chain(b).copied().fold(f64::MIN, f64::max);
    let floor = loudest + BAND_FLOOR_DB;
    let differences: Vec<f64> = a
        .iter()
        .zip(b)
        .filter(|(a, b)| a.max(**b) > floor)
        .map(|(a, b)| (a.max(floor) - b.max(floor)).abs())
        .collect();
    differences.iter().sum::<f64>() / differences.len().max(1) as f64
}
