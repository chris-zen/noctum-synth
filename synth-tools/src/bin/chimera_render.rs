//! Renders demos of the Chimera instrument to WAV files.
//!
//! Without `--exciter` or `--body` it writes the demo set; with either it
//! writes one phrase with the macros given.

use std::{error::Error, fs, path::PathBuf, time::Instant};

use clap::{Parser, ValueEnum};

use synth_chimera::{
    BodyEngine, BodyPatch, CONTROL_PERIOD, ExciterEngine, ExciterPatch, ParamId, Patch,
    SynthEngine, delay_memory_len,
};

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
#[command(about = "Render demos of the Chimera exciter/body synth")]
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
    /// Defaults to 0 for a saw and 1 for the others.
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
    Mallet,
    Fm,
    Wavetable,
    Additive,
}

#[derive(Clone, Copy, ValueEnum)]
enum Body {
    Dry,
    String,
    Modal,
    Filter,
    Comb,
    Tube,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    fs::create_dir_all(&args.out)?;

    if args.exciter.is_some() || args.body.is_some() {
        let patch = Patch {
            exciter: ExciterPatch {
                engine: match args.exciter.unwrap_or(Exciter::Noise) {
                    Exciter::Saw => ExciterEngine::Saw,
                    Exciter::Noise => ExciterEngine::Noise,
                    Exciter::Mallet => ExciterEngine::Mallet,
                    Exciter::Fm => ExciterEngine::Fm,
                    Exciter::Wavetable => ExciterEngine::Wavetable,
                    Exciter::Additive => ExciterEngine::Additive,
                },
                colour: args.colour,
                shape: args.shape.unwrap_or(match args.exciter {
                    Some(Exciter::Saw) => 0.0,
                    _ => 1.0,
                }),
                contour: args.contour,
                level: 1.0,
            },
            body: BodyPatch {
                engine: match args.body.unwrap_or(Body::String) {
                    Body::Dry => BodyEngine::Dry,
                    Body::String => BodyEngine::String,
                    Body::Modal => BodyEngine::Modal,
                    Body::Filter => BodyEngine::Filter,
                    Body::Comb => BodyEngine::Comb,
                    Body::Tube => BodyEngine::Tube,
                },
                structure: args.structure,
                brightness: args.brightness,
                damping: args.damping,
                level: 1.0,
            },
            ..Patch::default()
        };
        return write(&args, "custom", &[(String::from("custom"), patch, None)]);
    }

    for (name, sections) in demos() {
        write(&args, name, &sections)?;
    }
    report_cost();
    Ok(())
}

/// A name, a sound, and a macro that moves from one end of its range to the
/// other.
type Section = (String, Patch, Option<ParamId>);

fn demos() -> Vec<(&'static str, Vec<Section>)> {
    use BodyEngine::{Comb, Dry, Filter, Modal, String as Str, Tube};
    use ExciterEngine::{Additive, Fm, Mallet, Noise, Saw, Wavetable};

    let patch =
        |exciter, body, [colour, shape, contour, structure, brightness, damping]: [f32; 6]| Patch {
            exciter: ExciterPatch {
                engine: exciter,
                colour,
                shape,
                contour,
                level: 1.0,
            },
            body: BodyPatch {
                engine: body,
                structure,
                brightness,
                damping,
                level: 1.0,
            },
            ..Patch::default()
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
                    ParamId::BodyStructure,
                ),
                sweep(
                    "string brightness",
                    patch(Noise, Str, [0.8, 1.0, 0.1, 0.0, 0.0, 0.3]),
                    ParamId::BodyBrightness,
                ),
                sweep(
                    "string contour: pluck to bow",
                    patch(Saw, Str, [0.6, 0.0, 0.0, 0.0, 0.6, 0.3]),
                    ParamId::ExciterContour,
                ),
                sweep(
                    "string damping",
                    patch(Noise, Str, [0.7, 1.0, 0.1, 0.0, 0.6, 0.0]),
                    ParamId::BodyDamping,
                ),
            ],
        ),
        (
            "6-mallet",
            vec![
                section(
                    "soft mallet on bar",
                    patch(Mallet, Modal, [0.35, 1.0, 0.1, 0.333, 0.6, 0.3]),
                ),
                section(
                    "hard mallet on bar",
                    patch(Mallet, Modal, [0.95, 1.0, 0.1, 0.333, 0.6, 0.3]),
                ),
                section(
                    "hammered string",
                    patch(Mallet, Str, [0.7, 1.0, 0.1, 0.5, 0.7, 0.25]),
                ),
                section(
                    "bouncing on a skin",
                    patch(Mallet, Modal, [0.6, 1.0, 0.45, 0.667, 0.5, 0.5]),
                ),
                section(
                    "rolled plate",
                    patch(Mallet, Modal, [0.6, 1.0, 0.85, 1.0, 0.6, 0.25]),
                ),
                section(
                    "rough stick on glass",
                    patch(Mallet, Modal, [0.8, 0.0, 0.1, 0.333, 0.7, 0.3]),
                ),
                sweep(
                    "mallet hardness",
                    patch(Mallet, Modal, [0.0, 1.0, 0.1, 0.333, 0.7, 0.3]),
                    ParamId::ExciterColour,
                ),
                sweep(
                    "one blow to a roll",
                    patch(Mallet, Str, [0.6, 1.0, 0.0, 0.0, 0.6, 0.35]),
                    ParamId::ExciterContour,
                ),
            ],
        ),
        (
            "7-fm",
            vec![
                section("fm alone", patch(Fm, Dry, [0.6, 1.0, 0.8, 0.0, 0.0, 0.0])),
                section(
                    "plucked string",
                    patch(Fm, Str, [0.6, 1.0, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "bowed string",
                    patch(Fm, Str, [0.5, 0.75, 0.9, 0.0, 0.6, 0.3]),
                ),
                section(
                    "struck bell",
                    patch(Fm, Modal, [0.7, 0.0, 0.15, 1.0, 0.8, 0.2]),
                ),
                section(
                    "hit bar",
                    patch(Fm, Modal, [0.6, 0.25, 0.15, 0.333, 0.6, 0.3]),
                ),
                sweep(
                    "index",
                    patch(Fm, Str, [0.0, 1.0, 0.9, 0.0, 0.7, 0.3]),
                    ParamId::ExciterColour,
                ),
                sweep(
                    "ratio",
                    patch(Fm, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::ExciterShape,
                ),
            ],
        ),
        (
            "8-wavetable",
            vec![
                sweep(
                    "waves alone",
                    patch(Wavetable, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::ExciterShape,
                ),
                sweep(
                    "waves bowing a string",
                    patch(Wavetable, Str, [0.6, 0.0, 0.9, 0.0, 0.6, 0.3]),
                    ParamId::ExciterShape,
                ),
                section(
                    "plucked vowel",
                    patch(Wavetable, Str, [0.7, 0.29, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "glass on a bar",
                    patch(Wavetable, Modal, [0.7, 0.0, 0.15, 0.333, 0.7, 0.3]),
                ),
                section(
                    "bowed organ plate",
                    patch(Wavetable, Modal, [0.5, 0.57, 0.9, 1.0, 0.6, 0.3]),
                ),
            ],
        ),
        (
            "9-additive",
            vec![
                section(
                    "harmonic alone",
                    patch(Additive, Dry, [0.6, 1.0, 0.8, 0.0, 0.0, 0.0]),
                ),
                sweep(
                    "stretch alone",
                    patch(Additive, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::ExciterShape,
                ),
                sweep(
                    "colour",
                    patch(Additive, Str, [0.0, 1.0, 0.9, 0.0, 0.7, 0.3]),
                    ParamId::ExciterColour,
                ),
                section(
                    "plucked string",
                    patch(Additive, Str, [0.7, 1.0, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "stretched bell",
                    patch(Additive, Modal, [0.7, 0.2, 0.15, 1.0, 0.8, 0.2]),
                ),
                section(
                    "stretched into a string",
                    patch(Additive, Str, [0.7, 0.4, 0.8, 0.3, 0.7, 0.3]),
                ),
            ],
        ),
        (
            "10-filter",
            vec![
                section(
                    "struck, two resonances",
                    patch(Noise, Filter, [0.7, 1.0, 0.1, 0.4, 0.8, 0.35]),
                ),
                section(
                    "acid saw",
                    patch(Saw, Filter, [0.8, 0.0, 0.8, 0.35, 0.8, 0.3]),
                ),
                section(
                    "mallet on a filter",
                    patch(Mallet, Filter, [0.6, 1.0, 0.1, 0.3, 0.7, 0.4]),
                ),
                section(
                    "breath",
                    patch(Noise, Filter, [0.7, 1.0, 0.9, 0.5, 0.7, 0.3]),
                ),
                sweep(
                    "structure: second resonance over the harmonics",
                    patch(Saw, Filter, [0.8, 0.0, 0.9, 0.0, 0.9, 0.3]),
                    ParamId::BodyStructure,
                ),
                sweep(
                    "brightness",
                    patch(Saw, Filter, [0.8, 0.0, 0.9, 0.5, 0.0, 0.5]),
                    ParamId::BodyBrightness,
                ),
                sweep(
                    "damping: from a whistle to a plain lowpass",
                    patch(Wavetable, Filter, [0.7, 0.3, 0.9, 0.4, 0.8, 0.0]),
                    ParamId::BodyDamping,
                ),
            ],
        ),
        (
            "11-comb",
            vec![
                section("pluck", patch(Noise, Comb, [0.75, 1.0, 0.1, 0.0, 0.6, 0.3])),
                section(
                    "beating pair",
                    patch(Saw, Comb, [0.7, 0.0, 0.2, 0.25, 0.7, 0.2]),
                ),
                section(
                    "struck fifth",
                    patch(Mallet, Comb, [0.7, 1.0, 0.1, 0.75, 0.7, 0.3]),
                ),
                section(
                    "bowed octave",
                    patch(Saw, Comb, [0.6, 0.0, 0.9, 1.0, 0.7, 0.3]),
                ),
                section(
                    "blown minor third",
                    patch(Noise, Comb, [0.6, 1.0, 0.9, 0.5, 0.6, 0.3]),
                ),
                sweep(
                    "structure: unison to octave",
                    patch(Noise, Comb, [0.7, 1.0, 0.15, 0.0, 0.7, 0.25]),
                    ParamId::BodyStructure,
                ),
                sweep(
                    "damping",
                    patch(Fm, Comb, [0.5, 1.0, 0.2, 0.25, 0.7, 0.0]),
                    ParamId::BodyDamping,
                ),
            ],
        ),
        (
            "12-tube",
            vec![
                section("puff", patch(Noise, Tube, [0.7, 1.0, 0.1, 0.5, 0.6, 0.35])),
                section(
                    "blown, widening bore",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 0.0, 0.7, 0.3]),
                ),
                section(
                    "blown, straight bore",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 0.5, 0.7, 0.3]),
                ),
                section(
                    "blown, narrowing bore",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 1.0, 0.7, 0.3]),
                ),
                section(
                    "slapped",
                    patch(Mallet, Tube, [0.7, 1.0, 0.1, 0.5, 0.7, 0.5]),
                ),
                section(
                    "held saw",
                    patch(Saw, Tube, [0.6, 0.0, 0.9, 0.5, 0.7, 0.35]),
                ),
                sweep(
                    "structure: widening to narrowing",
                    patch(Wavetable, Tube, [0.7, 1.0, 0.2, 0.0, 0.7, 0.3]),
                    ParamId::BodyStructure,
                ),
                sweep(
                    "damping: from a tone to breath",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 0.0, 0.7, 0.0]),
                    ParamId::BodyDamping,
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

fn render(samples: &mut Vec<f32>, patch: Patch, sweep: Option<ParamId>) {
    let seconds = |time: f32| (time * SAMPLE_RATE as f32) as usize;
    let repeats = if sweep.is_some() { 2 } else { 1 };
    let total = repeats * PHRASE.iter().map(|n| seconds(n.2)).sum::<usize>();
    let mut engine = engine(&patch);
    let mut elapsed = 0;
    let mut play = |engine: &mut SynthEngine<Vec<f32>>, mut frames: usize| {
        while frames > 0 {
            if let Some(id) = sweep {
                engine.set_param(id, elapsed as f32 / total as f32);
            }
            let mut block = [0.0; CONTROL_PERIOD];
            let block = &mut block[..frames.min(CONTROL_PERIOD)];
            engine.process_interleaved(block, 1);
            samples.extend_from_slice(block);
            elapsed += block.len();
            frames -= block.len();
        }
    };

    for &(note, held, length) in PHRASE.iter().cycle().take(repeats * PHRASE.len()) {
        engine.note_on(note, 0.9);
        play(&mut engine, seconds(held));
        engine.note_off(note);
        play(&mut engine, seconds(length) - seconds(held));
    }
    // Let the last note ring out.
    play(&mut engine, seconds(0.8));
}

/// Host time per sample of each body, to compare them with each other. It says
/// nothing about cycles on the Daisy.
fn report_cost() {
    const FRAMES: usize = 2_000_000;
    for body in BodyEngine::ALL {
        let mut patch = Patch::default();
        patch.body.engine = body;
        patch.exciter.contour = 1.0;
        let mut engine = engine(&patch);
        engine.note_on(48, 1.0);
        let mut samples = vec![0.0; FRAMES];
        let start = Instant::now();
        engine.process_interleaved(&mut samples, 1);
        let nanos = start.elapsed().as_nanos() as f64 / FRAMES as f64;
        std::hint::black_box(samples);
        println!("host cost, noise into {body:?}: {nanos:.0} ns/sample");
    }
}

fn engine(patch: &Patch) -> SynthEngine<Vec<f32>> {
    let sample_rate = SAMPLE_RATE as f32;
    let memory = vec![0.0; delay_memory_len(sample_rate)];
    let mut engine = SynthEngine::new(sample_rate, memory).expect("the memory is long enough");
    engine.apply_patch(patch);
    engine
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
