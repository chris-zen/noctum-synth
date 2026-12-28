//! Per-model filter survey: resonance peaks across the cutoff range, passband
//! level against resonance, level-dependent saturation, and self-oscillation
//! tracking. Prints CSV sections, one per measurement, for every model.
//!
//! Usage: `filter_survey [--rate=<hz>] [section] [model name]`, where section
//! is one of `response`, `level`, `tracking` or `all` (the default). The rate
//! defaults to 48 kHz; cutoffs above 45% of it are skipped.

use std::sync::OnceLock;

use noctum_core::{
    dsp::{Filter, FilterOversampling, FilterType},
    math::WideF32,
};

const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;
const MAX_CUTOFF_TO_RATE: f32 = 0.45;
const SMALL_SIGNAL: f32 = 1.0e-3;
const RESPONSE_CUTOFFS_HZ: [f32; 8] = [
    60.0, 120.0, 250.0, 1_000.0, 4_000.0, 8_000.0, 12_000.0, 16_000.0,
];
const RESPONSE_RESONANCES: [f32; 7] = [0.0, 0.25, 0.5, 0.6, 0.7, 0.8, 0.9];
const LEVEL_CUTOFF_HZ: f32 = 1_000.0;
const LEVEL_PASSBAND_HZ: f32 = 250.0;
const LEVEL_AMPLITUDES: [f32; 5] = [0.063, 0.25, 0.5, 1.0, 2.0];
const LEVEL_RESONANCES: [f32; 3] = [0.0, 0.5, 0.8];
const THD_HARMONICS: usize = 8;
/// C1 to C7.
const TRACKING_CUTOFFS_HZ: [f32; 7] = [32.703, 65.406, 130.81, 261.63, 523.25, 1_046.5, 2_093.0];
const ONSET_RESONANCE_STEPS: usize = 31;
const ONSET_RMS_THRESHOLD: f32 = 0.01;

static SAMPLE_RATE: OnceLock<f32> = OnceLock::new();

fn main() {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let rate = arguments
        .iter()
        .position(|argument| argument.starts_with("--rate="))
        .map(|index| arguments.remove(index))
        .map(|argument| argument["--rate=".len()..].parse().expect("--rate=<hz>"))
        .unwrap_or(DEFAULT_SAMPLE_RATE);
    SAMPLE_RATE.set(rate).expect("the rate is set once");
    let section = arguments.first().map(String::as_str).unwrap_or("all");
    let model = arguments.get(1).map(String::as_str);
    let models: Vec<FilterType> = FilterType::ALL
        .into_iter()
        .filter(|filter_type| {
            filter_type.is_implemented() && *filter_type != FilterType::PassThrough
        })
        .filter(|filter_type| model.is_none_or(|name| filter_type.name() == name))
        .collect();

    if matches!(section, "all" | "response") {
        response(&models);
    }
    if matches!(section, "all" | "level") {
        level(&models);
    }
    if matches!(section, "all" | "tracking") {
        tracking(&models);
    }
}

/// Small-signal gain at cutoff and in the passband, in dB.
fn response(models: &[FilterType]) {
    println!("# response: small-signal gain (dB) at cutoff and at 0.25*cutoff");
    println!(
        "model,oversampling,cutoff_hz,resonance,cutoff_gain_db,passband_gain_db,peak_over_passband_db"
    );
    for &filter_type in models {
        for oversampling in [FilterOversampling::Off, FilterOversampling::Auto] {
            for cutoff_hz in RESPONSE_CUTOFFS_HZ
                .into_iter()
                .filter(|cutoff_hz| *cutoff_hz <= sample_rate() * MAX_CUTOFF_TO_RATE)
            {
                for resonance in RESPONSE_RESONANCES {
                    let at_cutoff = sine_response(
                        filter_type,
                        oversampling,
                        cutoff_hz,
                        resonance,
                        cutoff_hz,
                        SMALL_SIGNAL,
                    );
                    let passband = sine_response(
                        filter_type,
                        oversampling,
                        cutoff_hz,
                        resonance,
                        cutoff_hz * 0.25,
                        SMALL_SIGNAL,
                    );
                    println!(
                        "{},{oversampling:?},{cutoff_hz:.0},{resonance:.2},{:.2},{:.2},{:.2}",
                        filter_type.name(),
                        db(at_cutoff.fundamental),
                        db(passband.fundamental),
                        db(at_cutoff.fundamental) - db(passband.fundamental),
                    );
                }
            }
        }
    }
}

/// Gain and distortion against input level, in the passband and at the peak.
fn level(models: &[FilterType]) {
    println!("# level: oversampling Off, cutoff {LEVEL_CUTOFF_HZ} Hz");
    println!(
        "model,resonance,amplitude,passband_gain_db,passband_thd_pct,cutoff_gain_db,cutoff_thd_pct"
    );
    for &filter_type in models {
        for resonance in LEVEL_RESONANCES {
            for amplitude in LEVEL_AMPLITUDES {
                let passband = sine_response(
                    filter_type,
                    FilterOversampling::Off,
                    LEVEL_CUTOFF_HZ,
                    resonance,
                    LEVEL_PASSBAND_HZ,
                    amplitude,
                );
                let at_cutoff = sine_response(
                    filter_type,
                    FilterOversampling::Off,
                    LEVEL_CUTOFF_HZ,
                    resonance,
                    LEVEL_CUTOFF_HZ,
                    amplitude,
                );
                println!(
                    "{},{resonance:.2},{amplitude:.3},{:.2},{:.3},{:.2},{:.3}",
                    filter_type.name(),
                    db(passband.fundamental),
                    passband.thd * 100.0,
                    db(at_cutoff.fundamental),
                    at_cutoff.thd * 100.0,
                );
            }
        }
    }
}

/// Self-oscillation pitch against cutoff, and the resonance where it starts.
fn tracking(models: &[FilterType]) {
    println!("# tracking: resonance 1.0, no input, oversampling Off");
    println!("model,cutoff_hz,pitch_hz,error_cents,rms");
    for &filter_type in models {
        for cutoff_hz in TRACKING_CUTOFFS_HZ {
            let samples = free_run(filter_type, cutoff_hz, 1.0, 2.0);
            let pitch_hz = crossing_pitch(&samples);
            let error = if pitch_hz > 0.0 {
                1200.0 * (pitch_hz / cutoff_hz).log2()
            } else {
                f32::NAN
            };
            println!(
                "{},{cutoff_hz:.1},{pitch_hz:.2},{error:.1},{:.4}",
                filter_type.name(),
                rms(&samples),
            );
        }
    }

    println!("# onset: lowest resonance whose free-running tail rms exceeds {ONSET_RMS_THRESHOLD}");
    println!("model,cutoff_hz,onset_resonance");
    for &filter_type in models {
        for cutoff_hz in [110.0, 1_000.0, 6_000.0] {
            let onset = (0..ONSET_RESONANCE_STEPS)
                .map(|step| 0.7 + 0.01 * step as f32)
                .find(|&resonance| {
                    rms(&free_run(filter_type, cutoff_hz, resonance, 1.0)) > ONSET_RMS_THRESHOLD
                });
            println!(
                "{},{cutoff_hz:.0},{}",
                filter_type.name(),
                onset.map_or("none".to_string(), |value| format!("{value:.2}")),
            );
        }
    }
}

struct SineResponse {
    fundamental: f32,
    thd: f32,
}

fn sine_response(
    filter_type: FilterType,
    oversampling: FilterOversampling,
    cutoff_hz: f32,
    resonance: f32,
    frequency: f32,
    amplitude: f32,
) -> SineResponse {
    let mut filter = configured_filter(filter_type, oversampling, cutoff_hz, resonance);
    // Long enough to settle a resonant 60 Hz filter; whole cycles are measured.
    let settle = (sample_rate() * 0.5) as usize;
    let cycles = (frequency * 0.25).ceil().max(8.0);
    let measure = (cycles * sample_rate() / frequency).round() as usize;
    let step = core::f64::consts::TAU * f64::from(frequency) / f64::from(sample_rate());
    for index in 0..settle {
        let _ = process(&mut filter, (step * index as f64).sin() as f32 * amplitude);
    }
    let mut output = Vec::with_capacity(measure);
    for index in settle..settle + measure {
        output.push(process(
            &mut filter,
            (step * index as f64).sin() as f32 * amplitude,
        ));
    }
    let start_phase = step * settle as f64;
    let harmonic = |order: usize| projected_amplitude(&output, step * order as f64, start_phase);
    let fundamental = harmonic(1);
    let distortion = (2..=THD_HARMONICS)
        .map(|order| {
            if frequency * order as f32 >= sample_rate() * 0.5 {
                0.0
            } else {
                harmonic(order).powi(2)
            }
        })
        .sum::<f64>()
        .sqrt();
    SineResponse {
        fundamental: (fundamental / f64::from(amplitude)) as f32,
        thd: (distortion / fundamental.max(1.0e-30)) as f32,
    }
}

fn free_run(filter_type: FilterType, cutoff_hz: f32, resonance: f32, seconds: f32) -> Vec<f32> {
    let mut filter = configured_filter(filter_type, FilterOversampling::Off, cutoff_hz, resonance);
    // A short kick, so models without an internal noise source can start.
    for _ in 0..32 {
        let _ = process(&mut filter, 0.1);
    }
    let frames = (sample_rate() * seconds) as usize;
    let capture_from = frames / 2;
    let mut samples = Vec::with_capacity(frames - capture_from);
    for frame in 0..frames {
        let output = process(&mut filter, 0.0);
        if frame >= capture_from {
            samples.push(output);
        }
    }
    samples
}

fn configured_filter(
    filter_type: FilterType,
    oversampling: FilterOversampling,
    cutoff_hz: f32,
    resonance: f32,
) -> Filter {
    let mut filter = Filter::new(filter_type);
    filter.set_cutoff(cutoff_hz);
    filter.set_resonance(resonance);
    filter.set_poles(4);
    filter.set_oversampling(oversampling);
    filter
}

fn process(filter: &mut Filter, input: f32) -> f32 {
    filter
        .process(
            WideF32::splat(input),
            WideF32::splat(69.0),
            WideF32::ZERO,
            WideF32::splat(1.0),
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            WideF32::ZERO,
            sample_rate(),
        )
        .to_array()[0]
}

fn projected_amplitude(samples: &[f32], step: f64, start_phase: f64) -> f64 {
    let (sin_sum, cos_sum) =
        samples
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(sin_sum, cos_sum), (index, &sample)| {
                let phase = start_phase + step * index as f64;
                (
                    sin_sum + f64::from(sample) * phase.sin(),
                    cos_sum + f64::from(sample) * phase.cos(),
                )
            });
    2.0 * (sin_sum * sin_sum + cos_sum * cos_sum).sqrt() / samples.len() as f64
}

fn crossing_pitch(samples: &[f32]) -> f32 {
    let crossings: Vec<f32> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
        .map(|(index, pair)| index as f32 + pair[0] / (pair[0] - pair[1]))
        .collect();
    match (crossings.first(), crossings.last()) {
        (Some(first), Some(last)) if crossings.len() > 1 => {
            (crossings.len() - 1) as f32 * sample_rate() / (last - first)
        }
        _ => 0.0,
    }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

fn db(gain: f32) -> f32 {
    20.0 * gain.max(1.0e-9).log10()
}

fn sample_rate() -> f32 {
    *SAMPLE_RATE.get().expect("the rate is set in main")
}
