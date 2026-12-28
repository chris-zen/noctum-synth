//! How much a control-rate divisor changes the sound of every factory program.
//!
//! Renders each Rev2 factory program (Layer A, one layer, as on the Micro) at
//! control divisor 1 and at each candidate divisor, identically otherwise, and
//! reports the residual (candidate - reference) relative to the reference, in dB,
//! over a held chord and its release. The engine is deterministic, so the
//! residual is the divisor's effect alone.
//!
//! The host build renders at 48 kHz internally. Micro 1 also runs at 48 kHz;
//! Micro 4 runs at 24 kHz, so its divisor `n` has the control rate of `2n` here.
//! To render at a Micro's own DSP rate, build with its rate feature, e.g.
//! `--features noctum-hesper/downsampling-3-2` for 32 kHz; `dsp_hz` reports it.
//!
//! Set `NULL_SOURCE=fast` to render with the fast analog source engine.
//!
//! usage: control_divisor_null [factory.syx] [filter: ota-lite|ladder] [divisor ...]

use std::path::PathBuf;

use noctum_core::{VOICE_PACKS, dsp::FilterType};
use noctum_hesper::instrument::{
    Patch, SynthEngineWithMemory,
    midi::{PROGRAM_DATA_SYSEX_LEN, decode},
    voice::SourceEngineKind,
};

type Engine = SynthEngineWithMemory<Vec<f32>, { VOICE_PACKS }, 1>;

const SAMPLE_RATE: f32 = 48_000.0;
const HOLD_FRAMES: usize = 48_000;
const RELEASE_FRAMES: usize = 24_000;
const BLOCK: usize = 32;
const NOTES: [u8; 4] = [48, 55, 64, 72];

fn main() {
    let mut args = std::env::args().skip(1);
    let source = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from("reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx")
    });
    let filter = match args.next().as_deref() {
        None | Some("ota-lite") => FilterType::OtaLite,
        Some("ladder") => FilterType::TransistorLadder,
        Some(other) => panic!("unknown filter `{other}`"),
    };
    let divisors: Vec<u32> = {
        let parsed: Vec<u32> = args.map(|value| value.parse().expect("divisor")).collect();
        if parsed.is_empty() {
            vec![2, 4]
        } else {
            parsed
        }
    };

    let bytes =
        std::fs::read(&source).unwrap_or_else(|error| panic!("{}: {error}", source.display()));
    let programs: Vec<Patch> = bytes
        .as_chunks::<PROGRAM_DATA_SYSEX_LEN>()
        .0
        .iter()
        .map(|message| {
            decode::program_data(message)
                .expect("factory program decodes")
                .stored
                .patch
        })
        .collect();

    let dsp_hz = noctum_core::rate_adapter::RateAdapter::internal_sample_rate(SAMPLE_RATE);
    println!(
        "filter={filter:?} source={:?} programs={} dsp_hz={dsp_hz} hold_s=1.0 release_s=0.5",
        source_engine(),
        programs.len()
    );
    let references: Vec<Vec<f32>> = programs
        .iter()
        .map(|patch| render(patch, filter, 1))
        .collect();
    for divisor in divisors {
        let mut residuals: Vec<(f64, String)> = Vec::with_capacity(programs.len());
        for (patch, reference) in programs.iter().zip(&references) {
            let candidate = render(patch, filter, divisor);
            let signal: f64 = reference.iter().map(|s| f64::from(*s).powi(2)).sum();
            let error: f64 = reference
                .iter()
                .zip(&candidate)
                .map(|(r, c)| f64::from(r - c).powi(2))
                .sum();
            if signal > 1e-9 {
                residuals.push((
                    10.0 * (error / signal).max(1e-20).log10(),
                    patch.layer_a.name.to_string(),
                ));
            }
        }
        residuals.sort_by(|a, b| a.0.total_cmp(&b.0));
        let median = residuals[residuals.len() / 2].0;
        let p90 = residuals[residuals.len() * 9 / 10].0;
        let worst = residuals.last().expect("programs");
        println!(
            "divisor={divisor} control_hz={:.0} programs={} residual_db median={median:.1} p90={p90:.1} worst={:.1} ({})",
            dsp_hz / divisor as f32,
            residuals.len(),
            worst.0,
            worst.1
        );
        for (db, name) in residuals.iter().rev().take(5) {
            println!("  worst: {db:.1} dB  {name}");
        }
    }
}

fn source_engine() -> SourceEngineKind {
    match std::env::var("NULL_SOURCE").as_deref() {
        Ok("fast") => SourceEngineKind::AnalogFast,
        Ok("analog") | Err(_) => SourceEngineKind::Analog,
        Ok(other) => panic!("unknown NULL_SOURCE `{other}`"),
    }
}

fn render(patch: &Patch, filter: FilterType, divisor: u32) -> Vec<f32> {
    let mut engine = Engine::new_with_effects_memory(SAMPLE_RATE, vec![0.0; 96_000])
        .expect("one-layer effects layout is valid");
    engine.set_filter_type(filter);
    engine.set_control_divisor(divisor);
    engine.apply_patch(patch);
    // After the patch: a topology change rebuilds the voice pool.
    engine.set_source_engine_now(source_engine());
    let mut output = Vec::with_capacity((HOLD_FRAMES + RELEASE_FRAMES) * 2);
    let mut block = [0.0f32; BLOCK * 2];
    for note in NOTES {
        engine.note_on(note, 1.0);
    }
    for frame in (0..HOLD_FRAMES + RELEASE_FRAMES).step_by(BLOCK) {
        if frame == HOLD_FRAMES {
            for note in NOTES {
                engine.note_off(note);
            }
        }
        engine.process_interleaved(&mut block, 2);
        output.extend_from_slice(&block);
    }
    output
}
