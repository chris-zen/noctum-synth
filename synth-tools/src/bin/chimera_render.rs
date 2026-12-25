//! Renders the Chimera exciter/body prototype to WAV files.
//!
//! Without `--exciter` or `--body` it writes the demo set; with either it
//! writes one phrase with the macros given.

use std::{error::Error, fs, path::PathBuf, time::Instant};

use clap::{Parser, ValueEnum};

use synth_research::chimera::{BodyKind, CONTROL_PERIOD, ExciterKind, Patch, Voice};

const SAMPLE_RATE: u32 = 48_000;

/// MIDI note, seconds until the key is released, seconds until the next note.
const PHRASE: [(u8, f32, f32); 8] = [
    (36, 0.22, 0.25),
    (48, 0.22, 0.25),
    (43, 0.22, 0.25),
    (51, 0.22, 0.25),
    (55, 0.45, 0.5),
    (60, 0.22, 0.25),
    (67, 0.22, 0.25),
    (48, 1.2, 1.8),
];

#[derive(Parser)]
#[command(about = "Render the Chimera exciter/body prototype")]
struct Args {
    /// Where the WAV files go.
    #[arg(long, default_value = "target/chimera")]
    out: PathBuf,
    #[arg(long)]
    exciter: Option<Exciter>,
    #[arg(long)]
    body: Option<Body>,
    #[arg(long, default_value_t = 0.7)]
    colour: f32,
    /// Defaults to 0 for a saw and 1 for noise.
    #[arg(long)]
    shape: Option<f32>,
    #[arg(long, default_value_t = 0.1)]
    contour: f32,
    #[arg(long, default_value_t = 0.0)]
    structure: f32,
    #[arg(long, default_value_t = 0.6)]
    brightness: f32,
    #[arg(long, default_value_t = 0.35)]
    damping: f32,
}

#[derive(Clone, Copy, ValueEnum)]
enum Exciter {
    Saw,
    Noise,
}

#[derive(Clone, Copy, ValueEnum)]
enum Body {
    Dry,
    String,
    Modal,
}

/// A macro that moves from one end of its range to the other.
#[derive(Clone, Copy)]
enum Sweep {
    Structure,
    Brightness,
    Contour,
    Damping,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    fs::create_dir_all(&args.out)?;

    if args.exciter.is_some() || args.body.is_some() {
        let patch = Patch {
            exciter: match args.exciter.unwrap_or(Exciter::Noise) {
                Exciter::Saw => ExciterKind::Saw,
                Exciter::Noise => ExciterKind::Noise,
            },
            body: match args.body.unwrap_or(Body::String) {
                Body::Dry => BodyKind::Dry,
                Body::String => BodyKind::String,
                Body::Modal => BodyKind::Modal,
            },
            colour: args.colour,
            shape: args.shape.unwrap_or(match args.exciter {
                Some(Exciter::Saw) => 0.0,
                _ => 1.0,
            }),
            contour: args.contour,
            structure: args.structure,
            brightness: args.brightness,
            damping: args.damping,
        };
        return write(&args, "custom", &[(String::from("custom"), patch, None)]);
    }

    for (name, sections) in demos() {
        write(&args, name, &sections)?;
    }
    report_cost();
    Ok(())
}

type Section = (String, Patch, Option<Sweep>);

fn demos() -> Vec<(&'static str, Vec<Section>)> {
    use BodyKind::{Dry, Modal, String as Str};
    use ExciterKind::{Noise, Saw};

    let patch =
        |exciter, body, [colour, shape, contour, structure, brightness, damping]: [f32; 6]| Patch {
            exciter,
            body,
            colour,
            shape,
            contour,
            structure,
            brightness,
            damping,
        };
    let section = |label: &str, patch| (label.to_string(), patch, None);
    let sweep = |label: &str, patch, sweep| (label.to_string(), patch, Some(sweep));

    vec![
        (
            "0-exciters-alone",
            vec![
                section("saw", patch(Saw, Dry, [0.7, 0.0, 0.8, 0.0, 0.0, 0.0])),
                section("noise", patch(Noise, Dry, [0.8, 1.0, 0.3, 0.0, 0.0, 0.0])),
            ],
        ),
        (
            "1-noise-string",
            vec![
                section("pluck", patch(Noise, Str, [0.75, 1.0, 0.1, 0.0, 0.6, 0.3])),
                section(
                    "muted pluck",
                    patch(Noise, Str, [0.5, 1.0, 0.1, 0.0, 0.4, 0.75]),
                ),
                section(
                    "stiff, piano-like",
                    patch(Noise, Str, [0.7, 1.0, 0.15, 0.7, 0.7, 0.25]),
                ),
                section(
                    "blown",
                    patch(Noise, Str, [0.55, 1.0, 0.85, 0.0, 0.55, 0.35]),
                ),
            ],
        ),
        (
            "2-saw-string",
            vec![
                section("pluck", patch(Saw, Str, [0.7, 0.0, 0.2, 0.0, 0.55, 0.3])),
                section("bowed", patch(Saw, Str, [0.5, 0.0, 0.9, 0.0, 0.6, 0.3])),
                section(
                    "bowed, stiff",
                    patch(Saw, Str, [0.6, 0.3, 0.9, 0.5, 0.7, 0.2]),
                ),
            ],
        ),
        (
            "3-noise-modal",
            vec![
                section(
                    "mallet on bar",
                    patch(Noise, Modal, [0.6, 1.0, 0.1, 0.333, 0.5, 0.3]),
                ),
                section(
                    "drum skin",
                    patch(Noise, Modal, [0.55, 1.0, 0.15, 0.667, 0.5, 0.55]),
                ),
                section(
                    "metal plate",
                    patch(Noise, Modal, [0.9, 1.0, 0.1, 1.0, 0.9, 0.2]),
                ),
                section(
                    "breath on glass",
                    patch(Noise, Modal, [0.6, 0.7, 0.9, 0.333, 0.6, 0.25]),
                ),
                section(
                    "dust on plate",
                    patch(Noise, Modal, [0.8, 0.1, 0.95, 1.0, 0.7, 0.3]),
                ),
            ],
        ),
        (
            "4-saw-modal",
            vec![
                section(
                    "struck string",
                    patch(Saw, Modal, [0.7, 0.0, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "struck bar",
                    patch(Saw, Modal, [0.7, 0.0, 0.15, 0.333, 0.7, 0.3]),
                ),
                section(
                    "bowed plate",
                    patch(Saw, Modal, [0.7, 0.0, 0.9, 1.0, 0.7, 0.25]),
                ),
            ],
        ),
        (
            "5-macro-sweeps",
            vec![
                sweep(
                    "modal structure: string to plate",
                    patch(Noise, Modal, [0.7, 1.0, 0.1, 0.0, 0.7, 0.3]),
                    Sweep::Structure,
                ),
                sweep(
                    "string brightness",
                    patch(Noise, Str, [0.8, 1.0, 0.1, 0.0, 0.0, 0.3]),
                    Sweep::Brightness,
                ),
                sweep(
                    "string contour: pluck to bow",
                    patch(Saw, Str, [0.6, 0.0, 0.0, 0.0, 0.6, 0.3]),
                    Sweep::Contour,
                ),
                sweep(
                    "string damping",
                    patch(Noise, Str, [0.7, 1.0, 0.1, 0.0, 0.6, 0.0]),
                    Sweep::Damping,
                ),
            ],
        ),
    ]
}

/// Plays the phrase once per section, or twice when a macro sweeps, into one
/// file, and prints where each section starts.
fn write(args: &Args, name: &str, sections: &[Section]) -> Result<(), Box<dyn Error>> {
    let mut samples = Vec::new();
    println!("{name}.wav");
    for (label, patch, sweep) in sections {
        let start = samples.len();
        render(&mut samples, *patch, *sweep);
        // Each section is levelled by itself, so their timbres compare.
        let section = &mut samples[start..];
        let peak = section.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        let gain = 0.7 / peak.max(1e-6);
        section.iter_mut().for_each(|s| *s *= gain);
        println!(
            "  {:>5.1} s  {label} (raw peak {peak:.2})",
            start as f32 / SAMPLE_RATE as f32
        );
    }
    write_wav(&args.out.join(format!("{name}.wav")), &samples)?;
    Ok(())
}

fn render(samples: &mut Vec<f32>, patch: Patch, sweep: Option<Sweep>) {
    let seconds = |time: f32| (time * SAMPLE_RATE as f32) as usize;
    let repeats = if sweep.is_some() { 2 } else { 1 };
    let total = repeats * PHRASE.iter().map(|n| seconds(n.2)).sum::<usize>();
    let mut voice = Voice::new(SAMPLE_RATE as f32);
    voice.set_patch(patch);
    let mut elapsed = 0;

    for &(note, held, length) in PHRASE.iter().cycle().take(repeats * PHRASE.len()) {
        voice.note_on(note, 0.9);
        for index in 0..seconds(length) {
            if index == seconds(held) {
                voice.note_off();
            }
            if let Some(sweep) = sweep
                && elapsed % CONTROL_PERIOD == 0
            {
                let mut moved = patch;
                let value = elapsed as f32 / total as f32;
                match sweep {
                    Sweep::Structure => moved.structure = value,
                    Sweep::Brightness => moved.brightness = value,
                    Sweep::Contour => moved.contour = value,
                    Sweep::Damping => moved.damping = value,
                }
                voice.set_patch(moved);
            }
            samples.push(voice.render());
            elapsed += 1;
        }
    }
    // Let the last note ring out.
    samples.extend((0..seconds(0.8)).map(|_| voice.render()));
}

/// Host time per sample of each body, to compare them with each other. It says
/// nothing about cycles on the Daisy.
fn report_cost() {
    for body in [BodyKind::Dry, BodyKind::String, BodyKind::Modal] {
        let mut voice = Voice::new(SAMPLE_RATE as f32);
        voice.set_patch(Patch {
            body,
            contour: 1.0,
            ..Patch::default()
        });
        voice.note_on(48, 1.0);
        let count = 2_000_000;
        let start = Instant::now();
        let sum: f32 = (0..count).map(|_| voice.render()).sum();
        let nanos = start.elapsed().as_nanos() as f64 / f64::from(count);
        std::hint::black_box(sum);
        println!("host cost, noise into {body:?}: {nanos:.0} ns/sample");
    }
}

fn write_wav(path: &std::path::Path, samples: &[f32]) -> std::io::Result<()> {
    let data = samples.len() as u32 * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(SAMPLE_RATE.to_le_bytes());
    bytes.extend((SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for sample in samples {
        bytes.extend(((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(path, bytes)
}
