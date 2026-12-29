//! Renders the drums of Talos to WAV files, and measures what each costs.

use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use clap::Parser;

use noctum_core::{control::TransportCommand, sequencer::BankEdit};
use noctum_talos::{
    FACTORY_KITS, FACTORY_SOUNDS, FactorySound, Model, Program, Synth, VOICES, VoiceSettings,
    effects_memory_len,
};

const SAMPLE_RATE: u32 = 48_000;
const SOFT: f32 = 0.45;
/// Longest that a hit is rendered.
const HIT_SECONDS: f32 = 6.0;

const TEMPO_BPM: f32 = 100.0;
const BARS: usize = 4;
/// Two bars for each voice of the default kit, a character for a sixteenth.
const PATTERN: [&str; VOICES] = [
    "X..x..x.x.X...o.X..x..x.x.X...o.",
    "....X..-.-..X..-....X..-.-..X..-",
    "....X.......X.......X.......X...",
    "xoooxoo.xoooxo..xoooxoo.xoooxo..",
    "..............x...............x.",
    "..........................xx.xXx",
    "X...............................",
    "..o..o..o..o.o....o..o..o..o.o..",
];

#[derive(Parser)]
#[command(about = "Render the drums of Talos, a soft hit and a hard one of each, and the kits")]
struct Args {
    /// Where the WAV files go.
    #[arg(long, default_value = "target/talos")]
    out: PathBuf,
    /// Write nothing, and print the share of real time that each model takes.
    #[arg(long)]
    cost: bool,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    if args.cost {
        print_costs()?;
        return Ok(());
    }
    fs::create_dir_all(&args.out)?;
    println!("{:<26} {:>7} {:>7}", "", "soft dB", "hard dB");
    for (index, sound) in FACTORY_SOUNDS.iter().enumerate() {
        let hits = [render_hit(sound, SOFT)?, render_hit(sound, 1.0)?];
        let [soft, hard] = [&hits[0], &hits[1]].map(|hit| decibels(peak(hit)));
        let title = format!("{} {}", sound.model.label(), sound.name);
        println!("{title:<26} {soft:>7.1} {hard:>7.1}");
        let name = sound.name.to_lowercase().replace(' ', "-");
        let file = format!("{:02}_{}_{name}.wav", index + 1, sound.model.key());
        write_wav(&args.out.join(file), &hits.concat())?;
    }
    let default = ("Default", default_program());
    let kits = FACTORY_KITS.iter().map(|kit| (kit.name, kit.program()));
    println!("{:<26} {:>7} {:>7}", "", "peak dB", "mean dB");
    for (index, (name, program)) in core::iter::once(default).chain(kits).enumerate() {
        let played = render_program(program)?;
        let power = played.iter().map(|sample| sample * sample).sum::<f32>();
        let mean = decibels((power / played.len() as f32).sqrt());
        println!("{name:<26} {:>7.1} {mean:>7.1}", decibels(peak(&played)));
        let name = name.to_lowercase().replace(' ', "-");
        write_wav(&args.out.join(format!("kit_{index}_{name}.wav")), &played)?;
    }
    println!("written to {}", args.out.display());
    Ok(())
}

/// One hit until it is over.
fn render_hit(sound: &FactorySound, velocity: f32) -> Result<Vec<f32>, Box<dyn Error>> {
    let mut engine = engine_with(sound)?;
    engine.hit(0, velocity, 0.0);
    let mut samples = Vec::new();
    let mut block = [0.0; 960];
    while !engine.is_silent() && samples.len() < 2 * (HIT_SECONDS * SAMPLE_RATE as f32) as usize {
        engine.process_interleaved(&mut block, 2);
        samples.extend(block);
    }
    Ok(samples)
}

/// The default kit with a pattern of its own.
fn default_program() -> Program {
    let mut program = Program::default();
    program.kit.bpm = TEMPO_BPM;
    let pattern = program.patterns.selected_mut();
    pattern.repeat.length = PATTERN[0].len() as u16;
    for (row, steps) in pattern.rows.iter_mut().zip(PATTERN) {
        row.settings.step_count = steps.len() as u8;
        for (step, character) in row.note_steps_mut().iter_mut().zip(steps.bytes()) {
            step.on = character != b'.';
            step.velocity = match character {
                b'X' => 127,
                b'x' => 91,
                b'o' => 57,
                _ => 32,
            };
        }
    }
    program
}

/// A program played by its sequencer, four bars of each pattern, and what rings after it.
fn render_program(program: Program) -> Result<Vec<f32>, Box<dyn Error>> {
    let mut engine = Synth::with_patterns(SAMPLE_RATE as f32, effects_memory())?;
    let bar = (SAMPLE_RATE as f32 * 4.0 * 60.0 / program.kit.bpm) as usize;
    let patterns = program.patterns.patterns().len();
    engine.set_kit(&program.kit);
    engine.set_patterns(Some(Box::new(program.patterns)));
    engine.run_patterns(TransportCommand::Start);
    let mut samples = vec![0.0; 2 * bar * (BARS * patterns + 1)];
    let (played, tail) = samples.split_at_mut(2 * bar * BARS * patterns);
    for (pattern, part) in played.chunks_mut(2 * bar * BARS).enumerate() {
        // Chosen in the last bar, the next one starts with the loop after it.
        let (first, last) = part.split_at_mut(2 * bar * (BARS - 1));
        engine.process_interleaved(first, 2);
        if pattern + 1 < patterns {
            engine.edit_pattern(BankEdit::Select {
                pattern: pattern as u8 + 1,
                now: false,
            });
        }
        engine.process_interleaved(last, 2);
    }
    engine.run_patterns(TransportCommand::Stop);
    engine.process_interleaved(tail, 2);
    Ok(samples)
}

/// Hits each drum eight times a second, and takes the slowest of its sounds.
fn print_costs() -> Result<(), Box<dyn Error>> {
    println!("Share of real time of one voice at {SAMPLE_RATE} Hz");
    for model in Model::ALL {
        let mut slowest: f64 = 0.0;
        for sound in FACTORY_SOUNDS.iter().filter(|sound| sound.model == model) {
            let mut fastest = f64::INFINITY;
            for _ in 0..3 {
                let mut engine = engine_with(sound)?;
                let mut block = vec![0.0; 2 * SAMPLE_RATE as usize / 8];
                let start = Instant::now();
                for _ in 0..16 {
                    engine.hit(0, 1.0, 0.0);
                    engine.process_interleaved(&mut block, 2);
                }
                fastest = fastest.min(start.elapsed().as_secs_f64() / 2.0);
            }
            slowest = slowest.max(fastest);
        }
        println!("{:<8} {:>6.2} %", model.label(), 100.0 * slowest);
    }
    Ok(())
}

fn engine_with(sound: &FactorySound) -> Result<Synth<Vec<f32>>, Box<dyn Error>> {
    let mut engine = Synth::new(SAMPLE_RATE as f32, effects_memory())?;
    let settings = VoiceSettings {
        knobs: sound.knobs,
        ..VoiceSettings::new(sound.model)
    };
    engine.set_voice(0, &settings);
    Ok(engine)
}

fn effects_memory() -> Vec<f32> {
    vec![0.0; effects_memory_len(SAMPLE_RATE as f32)]
}

fn peak(samples: &[f32]) -> f32 {
    samples
        .iter()
        .fold(0.0, |peak, sample| peak.max(sample.abs()))
}

fn decibels(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

/// Two channels of 16 bits.
fn write_wav(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    let data = samples.len() as u32 * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(SAMPLE_RATE.to_le_bytes());
    bytes.extend((SAMPLE_RATE * 4).to_le_bytes());
    bytes.extend(4_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for sample in samples {
        bytes.extend(((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(path, bytes)
}
