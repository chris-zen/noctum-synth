//! How much the fast analog source engine changes the sound of every factory
//! program, against the analog Rev2 engine it was copied from.
//!
//! Renders each Rev2 factory program (Layer A, one layer, as on the Micro)
//! once with each engine, identically otherwise, and reports the residual
//! (fast - analog) relative to the analog render, in dB, over a held chord and
//! its release, plus the largest sample difference. Both engines draw their
//! drift from the same seeds, so a bit-exact copy nulls completely.
//!
//! Slop (random pitch drift) advances on the control tick in the fast
//! engine, so its pitch trails the analog engine's by up to one tick and the
//! phases part slowly. `OSC_NULL_NO_SLOP=1` turns slop and every route to it
//! off in both renders, to compare the waveforms alone. `OSC_NULL_ONLY=<name>`
//! renders one program; `OSC_NULL_SHOW=<name>` prints its oscillator settings.
//! `OSC_NULL_DUMP=<file>` renders only the analog engine and writes its raw
//! output, to check that a change to it leaves every sample unchanged.
//!
//! usage: osc_engine_null [factory.syx] [sample_rate] [control_divisor] [filter: ota-lite|ladder]

use std::path::PathBuf;

use synth_core::{VOICE_PACKS, dsp::FilterType};
use synth_prophet::rev2::{
    ModDestination, Patch, SynthEngineWithMemory,
    midi::{PROGRAM_DATA_SYSEX_LEN, decode},
    voice::SourceEngineKind,
};

type Engine = SynthEngineWithMemory<Vec<f32>, { VOICE_PACKS }, 1>;

const BLOCK: usize = 32;
const NOTES: [u8; 4] = [48, 55, 64, 72];

fn main() {
    let mut args = std::env::args().skip(1);
    let source = args.next().map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from("reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx")
    });
    let sample_rate: f32 = args
        .next()
        .map_or(48_000.0, |v| v.parse().expect("sample rate"));
    let divisor: u32 = args.next().map_or(8, |v| v.parse().expect("divisor"));
    let filter = match args.next().as_deref() {
        None | Some("ota-lite") => FilterType::OtaLite,
        Some("ladder") => FilterType::TransistorLadder,
        Some(other) => panic!("unknown filter `{other}`"),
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
        .map(|patch| {
            if std::env::var_os("OSC_NULL_NO_SLOP").is_some() {
                without_slop(patch)
            } else {
                patch
            }
        })
        .filter(|patch| {
            std::env::var("OSC_NULL_ONLY").map_or(true, |only| patch.layer_a.name.as_str() == only)
        })
        .collect();

    let hold = sample_rate as usize;
    let release = hold / 2;
    println!(
        "filter={filter:?} programs={} sample_rate={sample_rate} divisor={divisor} hold_s=1.0 release_s=0.5",
        programs.len()
    );
    let mut residuals: Vec<(f64, f32, String)> = Vec::with_capacity(programs.len());
    let mut exact = 0;
    let show = std::env::var("OSC_NULL_SHOW").ok();
    // With OSC_NULL_DUMP=<file>, only the analog engine renders, and its raw
    // f32 output for every program goes to the file: compare two builds of
    // the analog engine byte for byte.
    if let Some(path) = std::env::var_os("OSC_NULL_DUMP") {
        let mut bytes = Vec::new();
        for patch in &programs {
            let reference = render(
                patch,
                filter,
                sample_rate,
                divisor,
                hold,
                release,
                SourceEngineKind::AnalogRev2,
            );
            bytes.extend(reference.iter().flat_map(|sample| sample.to_le_bytes()));
        }
        std::fs::write(&path, bytes).expect("dump written");
        return;
    }
    for patch in &programs {
        if show.as_deref() == Some(patch.layer_a.name.as_str()) {
            let layer = &patch.layer_a;
            println!(
                "{}: osc1 {:?}\nosc2 {:?}\nsync={} slop={} sub={} noise={} mix={}",
                layer.name,
                layer.osc1,
                layer.osc2,
                layer.hard_sync,
                layer.osc_slop,
                layer.sub_osc_level,
                layer.noise_level,
                layer.osc_mix
            );
        }
        let reference = render(
            patch,
            filter,
            sample_rate,
            divisor,
            hold,
            release,
            SourceEngineKind::AnalogRev2,
        );
        let candidate = render(
            patch,
            filter,
            sample_rate,
            divisor,
            hold,
            release,
            SourceEngineKind::AnalogFast,
        );
        let signal: f64 = reference.iter().map(|s| f64::from(*s).powi(2)).sum();
        let error: f64 = reference
            .iter()
            .zip(&candidate)
            .map(|(r, c)| f64::from(r - c).powi(2))
            .sum();
        let peak = reference
            .iter()
            .zip(&candidate)
            .map(|(r, c)| (r - c).abs())
            .fold(0.0f32, f32::max);
        if error == 0.0 {
            exact += 1;
        }
        if signal > 1e-9 {
            residuals.push((
                10.0 * (error / signal).max(1e-20).log10(),
                peak,
                patch.layer_a.name.to_string(),
            ));
        }
    }
    residuals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let at = |q: usize| residuals[(residuals.len() * q / 100).min(residuals.len() - 1)].0;
    let worst = residuals.last().expect("programs");
    let max_peak = residuals.iter().map(|r| r.1).fold(0.0f32, f32::max);
    println!(
        "programs={} bit_exact={exact} residual_db median={:.1} p90={:.1} p99={:.1} worst={:.1} ({}) max_sample_diff={max_peak:.2e}",
        residuals.len(),
        at(50),
        at(90),
        at(99),
        worst.0,
        worst.2
    );
    for (db, peak, name) in residuals.iter().rev().take(8) {
        println!("  worst: {db:.1} dB  peak {peak:.2e}  {name}");
    }
}

/// The patch with slop and every modulation of it turned off.
fn without_slop(mut patch: Patch) -> Patch {
    for layer in [&mut patch.layer_a, &mut patch.layer_b] {
        layer.osc_slop = 0.0;
        for lfo in &mut layer.lfos {
            if lfo.destination == ModDestination::OscSlop {
                lfo.depth = 0.0;
            }
        }
        if layer.aux_envelope.destination == ModDestination::OscSlop {
            layer.aux_envelope.amount = 0.0;
        }
        for slot in &mut layer.mod_matrix.free_slots {
            if slot.destination == ModDestination::OscSlop {
                slot.enabled = false;
            }
        }
        for slot in &mut layer.mod_matrix.dedicated {
            if slot.destination == ModDestination::OscSlop {
                slot.enabled = false;
            }
        }
    }
    patch
}

fn render(
    patch: &Patch,
    filter: FilterType,
    sample_rate: f32,
    divisor: u32,
    hold: usize,
    release: usize,
    source: SourceEngineKind,
) -> Vec<f32> {
    let mut engine = Engine::new_with_effects_memory(sample_rate, vec![0.0; 96_000])
        .expect("one-layer effects layout is valid");
    engine.set_filter_type(filter);
    engine.set_control_divisor(divisor);
    let mut block = [0.0f32; BLOCK * 2];
    engine.apply_patch(patch);
    // After the patch: a topology change rebuilds the voice pool.
    engine.set_source_engine_now(source);
    let mut output = Vec::with_capacity((hold + release) * 2);
    for note in NOTES {
        engine.note_on(note, 1.0);
    }
    for frame in (0..hold + release).step_by(BLOCK) {
        if frame == hold / BLOCK * BLOCK {
            for note in NOTES {
                engine.note_off(note);
            }
        }
        engine.process_interleaved(&mut block, 2);
        output.extend_from_slice(&block);
    }
    output
}
