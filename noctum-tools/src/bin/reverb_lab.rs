//! Renders every reverb algorithm for listening, and measures each one's
//! impulse response.

use std::{error::Error, fs, io::Write, path::Path, path::PathBuf, time::Instant};

use clap::Parser;

use noctum_core::{
    create_render_context,
    dsp::effects::{ConvolutionReverb, ReverbAlgorithm, ReverbSettings, SelectableReverb},
};

/// Seconds of delay memory per layer, as the desktop app gives the reverbs.
const MEMORY_SECONDS: usize = 2;
/// The convolution needs about six floats per frame of response.
const CONVOLUTION_MEMORY_SECONDS: usize = 14;
const IMPULSE_SECONDS: usize = 6;
const DRY_GAIN: f32 = 0.6;
const WET_GAIN: f32 = 0.6;

#[derive(Parser)]
struct Arguments {
    /// Directory the WAV files are written to.
    output: PathBuf,
    #[arg(long, default_value_t = 48_000)]
    rate: u32,
    /// Decay time in seconds.
    #[arg(long, default_value_t = 1.8)]
    decay: f32,
    /// Corner of the tail's low-pass in hertz.
    #[arg(long, default_value_t = 4_000.0)]
    damping: f32,
    /// A stereo or mono WAV impulse response at `rate`, for the convolution
    /// in place of its built-in noise.
    #[arg(long)]
    impulse: Option<PathBuf>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments = Arguments::parse();
    fs::create_dir_all(&arguments.output)?;
    let rate = arguments.rate;
    let settings = ReverbSettings {
        decay_seconds: arguments.decay,
        damping_hz: arguments.damping,
    };
    let response = arguments
        .impulse
        .as_deref()
        .map(|path| read_response(path, rate))
        .transpose()?;
    let phrase = phrase(rate);
    write_wav(
        &arguments.output.join("dry.wav"),
        rate,
        phrase.iter().map(|&x| (x, x)),
    )?;

    println!("algorithm    level_db  rt60_s  dense_ms  stereo_corr  host_ns/frame");
    let mut reference = None;
    for algorithm in ReverbAlgorithm::ALL {
        let mut impulse = vec![0.0; rate as usize * IMPULSE_SECONDS];
        impulse[0] = 1.0;
        let started = Instant::now();
        let wet = render(algorithm, &impulse, settings, rate, response.as_deref());
        let nanos = started.elapsed().as_nanos() as f64 / impulse.len() as f64;
        let energy: f64 = wet.iter().map(|&(l, r)| f64::from(l * l + r * r)).sum();
        let reference = *reference.get_or_insert(energy);
        println!(
            "{:<12} {:>8.1}  {:>6.2}  {:>8}  {:>11.2}  {:>13.1}",
            algorithm.name(),
            10.0 * (energy / reference).log10(),
            decay_time(&wet, rate),
            dense_after(&wet, rate).map_or("never".into(), |ms| ms.to_string()),
            correlation(&wet),
            nanos,
        );

        let wet = render(algorithm, &phrase, settings, rate, response.as_deref());
        let mixed = phrase
            .iter()
            .zip(wet)
            .map(|(&dry, (l, r))| (dry * DRY_GAIN + l * WET_GAIN, dry * DRY_GAIN + r * WET_GAIN));
        let name = algorithm.name().to_lowercase().replace(' ', "-");
        write_wav(&arguments.output.join(format!("{name}.wav")), rate, mixed)?;
    }
    println!("Wrote WAV files to {}", arguments.output.display());
    Ok(())
}

/// The wet signal of `input` through one algorithm.
fn render(
    algorithm: ReverbAlgorithm,
    input: &[f32],
    settings: ReverbSettings,
    rate: u32,
    response: Option<&[(f32, f32)]>,
) -> Vec<(f32, f32)> {
    let seconds = if algorithm == ReverbAlgorithm::Convolution {
        CONVOLUTION_MEMORY_SECONDS
    } else {
        MEMORY_SECONDS
    };
    let mut memory = vec![0.0; rate as usize * seconds];
    let mut reverb = SelectableReverb::new(algorithm);
    let mut convolution = ConvolutionReverb::default();
    let mut ctx = create_render_context!();
    let recorded = response.filter(|_| algorithm == ReverbAlgorithm::Convolution);
    // A convolution loads its response while running: let it finish first.
    let warmup = if algorithm == ReverbAlgorithm::Convolution {
        rate as usize * CONVOLUTION_MEMORY_SECONDS / 6
    } else {
        0
    };
    let silence = std::iter::repeat_n(0.0, warmup);
    silence
        .chain(input.iter().copied())
        .map(|x| {
            match recorded {
                Some(response) => {
                    convolution.next(x, x, &mut memory, settings, rate as f32, response)
                }
                None => reverb.next(x, x, &mut memory, settings, rate as f32, &mut ctx),
            }
            .unwrap_or_default()
        })
        .skip(warmup)
        .collect()
}

/// Short sounds with silence between them, where graininess and ringing are
/// easiest to hear: a click, two plucked chords and a noise hit.
fn phrase(rate: u32) -> Vec<f32> {
    let seconds = |time: f32| (time * rate as f32) as usize;
    let mut out = vec![0.0; seconds(12.0)];
    out[seconds(0.1)] = 0.8;
    for (start, notes) in [
        (2.5, [220.0, 277.18, 329.63]),
        (5.0, [196.0, 246.94, 293.66]),
    ] {
        for n in 0..seconds(0.35) {
            let time = n as f32 / rate as f32;
            let envelope = (-time * 12.0).exp() * (time * 500.0).min(1.0);
            let sum: f32 = notes
                .iter()
                .map(|&hz: &f32| {
                    // A band-limited sawtooth.
                    (1..=12)
                        .map(|k| (std::f32::consts::TAU * hz * k as f32 * time).sin() / k as f32)
                        .sum::<f32>()
                })
                .sum();
            out[seconds(start) + n] = sum * envelope * 0.12;
        }
    }
    let mut state = 0x1234_5678u32;
    for n in 0..seconds(0.08) {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (state >> 8) as f32 / (1 << 23) as f32 - 1.0;
        let envelope = (-(n as f32 / rate as f32) * 60.0).exp();
        out[seconds(8.0) + n] = noise * envelope * 0.5;
    }
    out
}

/// RT60 from the backward-integrated energy: the time from -5 to -35 dB,
/// doubled.
fn decay_time(response: &[(f32, f32)], rate: u32) -> f64 {
    let mut remaining = vec![0.0f64; response.len()];
    let mut total = 0.0;
    for (index, &(l, r)) in response.iter().enumerate().rev() {
        total += f64::from(l * l + r * r);
        remaining[index] = total;
    }
    let crossing = |db: f64| {
        let level = total * 10f64.powf(db / 10.0);
        remaining.partition_point(|&energy| energy > level)
    };
    2.0 * (crossing(-35.0) - crossing(-5.0)) as f64 / f64::from(rate)
}

/// Milliseconds until the left response's normalised echo density (Abel and
/// Huang) reaches 0.9 of Gaussian noise's, over 20 ms windows.
fn dense_after(response: &[(f32, f32)], rate: u32) -> Option<usize> {
    const GAUSSIAN_OUTLIERS: f32 = 0.3173;
    let window = rate as usize / 50;
    let hop = rate as usize / 200;
    let first = response.iter().position(|&(l, _)| l.abs() > 1.0e-4)?;
    (first..response.len().min(first + rate as usize * 2) - window)
        .step_by(hop)
        .find(|&start| {
            let block = &response[start..start + window];
            let deviation = (block.iter().map(|&(l, _)| l * l).sum::<f32>() / window as f32).sqrt();
            let outliers = block.iter().filter(|&&(l, _)| l.abs() > deviation).count();
            outliers as f32 / window as f32 >= 0.9 * GAUSSIAN_OUTLIERS
        })
        .map(|start| start * 1_000 / rate as usize)
}

fn correlation(response: &[(f32, f32)]) -> f64 {
    let (mut cross, mut left, mut right) = (0.0f64, 0.0f64, 0.0f64);
    for &(l, r) in response {
        cross += f64::from(l * r);
        left += f64::from(l * l);
        right += f64::from(r * r);
    }
    cross / (left * right).sqrt().max(f64::MIN_POSITIVE)
}

/// Reads a 16, 24 or 32-bit PCM or float WAV at `rate`, scaled to unit energy
/// per side so any recording plays at a similar level.
fn read_response(path: &Path, rate: u32) -> Result<Vec<(f32, f32)>, Box<dyn Error>> {
    let bytes = fs::read(path)?;
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let long = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let (mut at, mut format) = (12, None);
    while at + 8 <= bytes.len() {
        let body = at + 8;
        let size = (long(at + 4) as usize).min(bytes.len() - body);
        match &bytes[at..at + 4] {
            b"fmt " if size >= 16 => {
                // An extensible format keeps its real tag in the extension.
                let tag = if word(body) == 0xfffe && size >= 26 {
                    word(body + 24)
                } else {
                    word(body)
                };
                format = Some((tag, word(body + 2), long(body + 4), word(body + 14)));
            }
            b"data" => {
                let (tag, channels, file_rate, bits) = format.ok_or("data before fmt")?;
                if file_rate != rate {
                    return Err(format!("response is {file_rate} Hz, not {rate} Hz").into());
                }
                let decode: fn(&[u8]) -> f32 = match (tag, bits) {
                    (1, 16) => |b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
                    (1, 24) => {
                        |b| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0
                    }
                    (1, 32) => {
                        |b| i32::from_le_bytes(b[..4].try_into().unwrap()) as f32 / 2_147_483_648.0
                    }
                    (3, 32) => |b| f32::from_le_bytes(b[..4].try_into().unwrap()),
                    _ => return Err("unsupported WAV sample format".into()),
                };
                let width = usize::from(bits / 8);
                let step = width * usize::from(channels.max(1));
                let right = if channels > 1 { width } else { 0 };
                let mut frames: Vec<(f32, f32)> = bytes[body..body + size]
                    .chunks_exact(step)
                    .map(|frame| (decode(frame), decode(&frame[right..])))
                    .collect();
                let energy: f32 = frames.iter().map(|&(l, r)| (l * l + r * r) * 0.5).sum();
                let scale = energy.sqrt().max(f32::MIN_POSITIVE).recip();
                for frame in &mut frames {
                    *frame = (frame.0 * scale, frame.1 * scale);
                }
                return Ok(frames);
            }
            _ => {}
        }
        at = body + size + size % 2;
    }
    Err("no data in WAV file".into())
}

fn write_wav(
    path: &Path,
    rate: u32,
    frames: impl Iterator<Item = (f32, f32)>,
) -> std::io::Result<()> {
    let pcm: Vec<u8> = frames
        .flat_map(|(l, r)| [l, r])
        .flat_map(|x| ((x.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16).to_le_bytes())
        .collect();
    let mut file = fs::File::create(path)?;
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + pcm.len() as u32).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&1_u16.to_le_bytes())?;
    file.write_all(&2_u16.to_le_bytes())?;
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * 4).to_le_bytes())?;
    file.write_all(&4_u16.to_le_bytes())?;
    file.write_all(&16_u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&(pcm.len() as u32).to_le_bytes())?;
    file.write_all(&pcm)
}
