//! Pulls one part out of a stretch of a WAV file, for listening to what the
//! sound-matching analysis would work from.

use std::{error::Error, path::PathBuf};

use clap::Parser;

use noctum_analysis::{
    audio::Audio,
    load::{ClipRequest, load_clip, wav::write_wav},
    pitch::{PitchTrack, hz_to_midi},
    separate::{DspSeparator, SeparationRequest, Separator, Target},
    time::{format_time, parse_time},
};

/// Rate everything is analysed at.
const SAMPLE_RATE: u32 = 48_000;
/// Context read around the region for the analysis, then cut off again.
const PADDING_S: f64 = 1.0;
/// Shortest note listed.
const MIN_NOTE_S: f32 = 0.06;
const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

#[derive(Parser)]
#[command(about = "Extract one part from a stretch of a WAV file")]
struct Args {
    /// WAV file to read.
    input: PathBuf,
    /// Start, as seconds or m:ss.
    #[arg(long)]
    start: Option<String>,
    /// End, as seconds or m:ss. Default: 8 s after the start.
    #[arg(long)]
    end: Option<String>,
    /// bass, lead, harmonic, percussive, centre or side.
    #[arg(long, default_value = "bass")]
    target: String,
    /// Lowest MIDI note of a bass or lead (60 is middle C).
    #[arg(long, requires = "high")]
    low: Option<f32>,
    /// Highest MIDI note of a bass or lead.
    #[arg(long, requires = "low")]
    high: Option<f32>,
    /// Folder for the WAV files.
    #[arg(long, default_value = "target/separated")]
    out: PathBuf,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let target = Target::from_name(&args.target).ok_or_else(|| {
        let names: Vec<&str> = Target::ALL.iter().map(|target| target.name()).collect();
        format!("Unknown target; use one of {}", names.join(", "))
    })?;
    let clip = load_clip(
        &args.input,
        &ClipRequest {
            start_s: args.start.as_deref().map(parse_time).transpose()?,
            end_s: args.end.as_deref().map(parse_time).transpose()?,
            padding_s: PADDING_S,
            sample_rate: SAMPLE_RATE,
        },
    )?;
    for warning in &clip.warnings {
        println!("warning: {warning}");
    }
    let mut request = SeparationRequest::new(target);
    request.pitch_range = args.low.zip(args.high);
    let result = DspSeparator.separate(&clip.audio, &request)?;

    let first = (clip.lead_s * f64::from(SAMPLE_RATE)).round() as usize;
    let length = (clip.region.duration_s() * f64::from(SAMPLE_RATE)).round() as usize;
    let stem = args
        .input
        .file_stem()
        .map_or_else(|| "clip".into(), |stem| stem.to_string_lossy().into_owned());
    let name = format!("{stem}-{:.0}s", clip.region.start_s);
    std::fs::create_dir_all(&args.out)?;
    for (suffix, audio) in [
        ("region".to_owned(), &clip.audio),
        (target.name().to_owned(), &result.extracted),
        (format!("without-{}", target.name()), &result.residual),
    ] {
        let path = args.out.join(format!("{name}-{suffix}.wav"));
        write_wav(&path, &cut(audio, first, length))?;
        println!("wrote {}", path.display());
    }

    println!(
        "\n{} to {}, {:.0} % of the energy extracted",
        format_time(clip.region.start_s),
        format_time(clip.region.end_s),
        100.0 * result.quality.energy_share
    );
    if let Some(quality) = &result.quality.pitched {
        println!(
            "verdict {} (confidence {:.2}), pitched {:.0} % of the time, harmonics usable to {:.0} Hz, octave doubt {:.0} %",
            quality.verdict.name(),
            quality.confidence,
            100.0 * quality.voiced_share,
            quality.usable_hz,
            100.0 * quality.octave_doubt
        );
    }
    if let Some(template) = &result.template {
        println!("\nnotes heard (time in the file, MIDI, name, length):");
        for (start_s, midi, length_s) in notes(&template.track) {
            let time = clip.region.start_s - clip.lead_s + f64::from(start_s);
            if time + f64::from(length_s) <= clip.region.start_s || time >= clip.region.end_s {
                continue;
            }
            println!(
                "  {}  {midi:3}  {:<4} {length_s:.2} s",
                format_time(time),
                note_name(midi)
            );
        }
    }
    Ok(())
}

/// The region without its padding.
fn cut(audio: &Audio, first: usize, length: usize) -> Audio {
    let first = first.min(audio.frames());
    let last = (first + length).min(audio.frames());
    Audio {
        sample_rate: audio.sample_rate,
        channels: audio
            .channels
            .iter()
            .map(|channel| channel[first..last].to_vec())
            .collect(),
    }
}

/// Runs of one semitone in the track: `(start_s, midi, length_s)`. A rough
/// listing; repeated notes without a gap show as one.
fn notes(track: &PitchTrack) -> Vec<(f32, u8, f32)> {
    let semitones: Vec<Option<u8>> = track
        .hz
        .iter()
        .map(|hz| hz.map(|hz| hz_to_midi(hz).round().clamp(0.0, 127.0) as u8))
        .collect();
    let mut notes = Vec::new();
    let mut first = 0;
    for run in semitones.chunk_by(|a, b| a == b) {
        let length_s = run.len() as f32 * track.hop_s;
        if let Some(midi) = run[0]
            && length_s >= MIN_NOTE_S
        {
            notes.push((first as f32 * track.hop_s, midi, length_s));
        }
        first += run.len();
    }
    notes
}

/// Name with middle C (MIDI 60) as C3, as the synth shows it.
fn note_name(midi: u8) -> String {
    format!(
        "{}{}",
        NOTE_NAMES[usize::from(midi % 12)],
        i32::from(midi / 12) - 2
    )
}
