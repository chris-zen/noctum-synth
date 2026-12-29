//! Renders the Hesper sounds of the landing page to stereo WAV files.
//!
//! The patches are written here, so that nothing of anyone else's sound banks is
//! published.

use std::{error::Error, fs, path::PathBuf};

use clap::Parser;
use noctum_core::{VOICE_PACKS, dsp::LfoWaveform};
use noctum_hesper::instrument::{EffectType, LayerPatch, ModDestination, Patch, SynthWithMemory};

const SAMPLE_RATE: u32 = 48_000;
const BLOCK: usize = 48;

type Engine = SynthWithMemory<Vec<f32>, { VOICE_PACKS }, 2>;

/// Notes, when they start and when they are released, in seconds.
type Phrase = Vec<(u8, f32, f32)>;

#[derive(Parser)]
#[command(about = "Render the Hesper demos of the landing page")]
struct Args {
    /// Where the WAV files go.
    #[arg(long, default_value = "target/hesper-demo")]
    out: PathBuf,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    fs::create_dir_all(&args.out)?;
    for (name, layer, phrase) in [pad(), bass(), pluck()] {
        let samples = render(layer, &phrase)?;
        let path = args.out.join(format!("{name}.wav"));
        fs::write(&path, wav(&samples))?;
        println!("{}", path.display());
    }
    Ok(())
}

fn two_saws() -> LayerPatch {
    let mut layer = LayerPatch::default();
    layer.osc1.enabled = true;
    layer.osc2.enabled = true;
    layer.osc2.fine_tune = 0.08;
    layer.osc_slop = 0.15;
    layer
}

fn pad() -> (&'static str, LayerPatch, Phrase) {
    let mut layer = two_saws();
    layer.filter.cutoff = 900.0;
    layer.filter.resonance = 0.2;
    layer.filter.key_track = 0.5;
    layer.amplifier.pan_spread = 0.8;
    layer.amplifier.eg_attack = 0.7;
    layer.amplifier.eg_decay = 2.0;
    layer.amplifier.eg_sustain = 0.8;
    layer.amplifier.eg_release = 1.8;
    let lfo = &mut layer.lfos[0];
    lfo.waveform = LfoWaveform::Triangle;
    lfo.destination = ModDestination::FilterCutoff;
    lfo.rate_hz = 0.25;
    lfo.depth = 0.12;
    layer.effects.enabled = true;
    layer.effects.effect_type = EffectType::Chorus;
    layer.effects.mix = 0.5;
    layer.effects.param1 = 0.3;
    layer.effects.param2 = 0.6;
    let chords: [[u8; 4]; 3] = [[48, 55, 63, 70], [44, 56, 60, 67], [46, 53, 62, 69]];
    let phrase = chords
        .iter()
        .enumerate()
        .flat_map(|(at, chord)| {
            let start = at as f32 * 3.2;
            chord.map(|note| (note, start, start + 3.0))
        })
        .collect();
    ("hesper-pad", layer, phrase)
}

fn bass() -> (&'static str, LayerPatch, Phrase) {
    let mut layer = two_saws();
    layer.sub_osc_level = 0.7;
    layer.filter.cutoff = 140.0;
    layer.filter.resonance = 0.45;
    layer.filter.env_amount = 0.35;
    layer.filter.eg_decay = 0.22;
    layer.filter.eg_sustain = 0.0;
    layer.amplifier.eg_release = 0.08;
    let line = [36, 36, 48, 36, 39, 36, 46, 43];
    let phrase = (0..32)
        .map(|at| {
            let start = at as f32 * 0.25;
            (line[at % line.len()], start, start + 0.16)
        })
        .collect();
    ("hesper-bass", layer, phrase)
}

fn pluck() -> (&'static str, LayerPatch, Phrase) {
    let mut layer = two_saws();
    layer.osc2.frequency += 12.0;
    layer.filter.cutoff = 500.0;
    layer.filter.resonance = 0.3;
    layer.filter.env_amount = 0.4;
    layer.filter.eg_decay = 0.35;
    layer.filter.eg_sustain = 0.1;
    layer.amplifier.pan_spread = 1.0;
    layer.amplifier.eg_decay = 0.6;
    layer.amplifier.eg_sustain = 0.0;
    layer.amplifier.eg_release = 0.4;
    layer.effects.enabled = true;
    layer.effects.effect_type = EffectType::DdlStereo;
    layer.effects.mix = 0.35;
    layer.effects.param1 = 0.36;
    layer.effects.param2 = 0.45;
    let line = [
        60, 67, 72, 75, 79, 75, 72, 67, 56, 63, 68, 72, 75, 72, 68, 63,
    ];
    let phrase = (0..48)
        .map(|at| {
            let start = at as f32 * 0.18;
            (line[at % line.len()], start, start + 0.14)
        })
        .collect();
    ("hesper-pluck", layer, phrase)
}

/// The phrase and its tail, interleaved stereo with its peak at -1 dB.
fn render(layer: LayerPatch, phrase: &Phrase) -> Result<Vec<f32>, Box<dyn Error>> {
    let mut engine =
        Engine::new_with_effects_memory(SAMPLE_RATE as f32, vec![0.0; SAMPLE_RATE as usize * 4])
            .map_err(|error| format!("{error:?}"))?;
    engine.apply_patch(&Patch {
        layer_a: layer,
        ..Patch::default()
    });
    let end = phrase.iter().fold(0.0_f32, |end, note| end.max(note.2)) + 2.5;
    let at = |seconds: f32| (seconds * SAMPLE_RATE as f32) as usize / BLOCK;
    let mut samples = Vec::new();
    for block in 0..at(end) {
        for &(note, start, stop) in phrase {
            if at(stop) == block {
                engine.note_off(note);
            }
            if at(start) == block {
                engine.note_on(note, 0.8);
            }
        }
        let mut out = [0.0; BLOCK * 2];
        engine.process_interleaved(&mut out, 2);
        samples.extend(out);
    }
    let peak = samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
    if peak < 1e-4 {
        return Err("a silent demo".into());
    }
    samples.iter_mut().for_each(|s| *s *= 0.89 / peak);
    Ok(samples)
}

/// 16-bit stereo.
fn wav(samples: &[f32]) -> Vec<u8> {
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
    bytes
}
