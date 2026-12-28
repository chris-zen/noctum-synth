use std::{env, fs, path::PathBuf};

const HARMONIC_LIMITS: [u16; 33] = [
    1023, 860, 723, 607, 510, 428, 359, 301, 253, 212, 178, 149, 125, 105, 88, 73, 61, 51, 42, 35,
    29, 24, 20, 16, 13, 10, 8, 6, 5, 4, 3, 2, 1,
];

/// Period of each mip level of the exciter's wavetables, in samples. A level
/// has half the harmonics of the one before, from [`WAVETABLE_HARMONICS`].
const WAVETABLE_PERIODS: [usize; 9] = [1024, 512, 512, 256, 256, 256, 256, 256, 256];
const WAVETABLE_HARMONICS: usize = 256;
/// The waves of a bank, in the order a morph goes through them.
const WAVETABLES: usize = 8;
/// A new bank goes at the end: an instrument's patches hold one by its place.
const WAVETABLE_BANKS: usize = 3;
/// RMS of each wave with all its harmonics: that of a saw from -1 to 1.
const WAVETABLE_RMS: f64 = 0.577_35;

/// Amplitude of harmonic `n` of `wave` in `bank`, to any scale. These are our own
/// spectra; all partials start at phase 0, so a wave is odd about its middle
/// and a table holds half a period.
fn wavetable_harmonic(bank: usize, wave: usize, n: usize) -> f64 {
    match bank {
        0 => mixed_harmonic(wave, n),
        1 => swept_harmonic(wave, n),
        _ => sparse_harmonic(wave, n),
    }
}

/// A resonance that climbs over the harmonics of a saw, wave by wave, which a
/// lowpass closes above it.
fn swept_harmonic(wave: usize, n: usize) -> f64 {
    const PEAKS: [f64; WAVETABLES] = [1.5, 2.0, 3.0, 5.0, 8.0, 13.0, 21.0, 34.0];
    let (harmonic, peak) = (n as f64, PEAKS[wave]);
    let lowpass = 1.0 / (1.0 + (harmonic / peak).powi(4)).sqrt();
    let resonance = (-((harmonic - peak) / (0.12 * peak + 0.35)).powi(2)).exp();
    (lowpass + 3.0 * resonance) / harmonic
}

/// Partials with wide gaps between them, and more of them wave by wave: hollow
/// and metallic, yet in tune.
fn sparse_harmonic(wave: usize, n: usize) -> f64 {
    let is_power_of = |base: usize| {
        let mut power = 1;
        while power < n {
            power *= base;
        }
        power == n
    };
    let every = |step: usize| n % step == 1;
    let present = match wave {
        0 => is_power_of(4),
        1 => is_power_of(3),
        2 => is_power_of(2),
        // The Fibonacci numbers.
        3 => [1, 2, 3, 5, 8, 13, 21, 34, 55].contains(&n),
        4 => every(7),
        5 => every(5),
        6 => every(4),
        _ => every(3),
    };
    // A gentle fall for few partials, and that of a saw for many.
    let slope = if wave < 4 { 0.75 } else { 1.0 };
    if present && n < 128 {
        (n as f64).powf(-slope)
    } else {
        0.0
    }
}

/// From glass over vowels, a narrow pulse, an organ, a near sine and a square to
/// a saw.
fn mixed_harmonic(wave: usize, n: usize) -> f64 {
    let harmonic = n as f64;
    let slope = 1.0 / harmonic;
    // A pulse that is `width` of the period long.
    let pulse = |width: f64| (std::f64::consts::PI * harmonic * width).sin().abs() * slope;
    // A resonance around a harmonic, which moves with the note as the whole
    // wave does.
    let formant = |centre: f64, width: f64| (-((harmonic - centre) / width).powi(2)).exp();
    match wave {
        // Glass: a few high partials, far apart.
        0 => match n {
            1 => 1.0,
            7 => 0.6,
            11 => 0.45,
            17 => 0.35,
            23 => 0.25,
            31 => 0.18,
            _ => 0.0,
        },
        // Two vowels, "ee" and "ah".
        1 => slope * (0.15 + formant(2.0, 1.0) * 2.0 + formant(13.0, 2.0) * 4.0),
        2 => slope * (0.2 + formant(5.0, 1.5) * 4.0 + formant(9.0, 1.5) * 4.0),
        // A narrow pulse.
        3 => pulse(0.1),
        // Organ: octaves and fifths.
        4 => match n {
            1 => 1.0,
            2 => 0.8,
            3 => 0.6,
            4 => 0.5,
            6 => 0.35,
            8 => 0.3,
            12 => 0.2,
            16 => 0.15,
            _ => 0.0,
        },
        // Round: little but the note.
        5 => match n {
            1 => 1.0,
            2 => 0.25,
            3 => 0.08,
            _ => 0.0,
        },
        // Hollow: a square.
        6 => (n % 2) as f64 * slope,
        // Full: a saw.
        _ => slope,
    }
}

/// Writes the mip levels of the exciter's wavetables as `i16`. Each level
/// holds half a period, with one sample before it and two after it for the
/// interpolation.
fn write_wavetables(path: PathBuf) {
    let levels = WAVETABLE_PERIODS.len();
    let mut offsets = Vec::new();
    let mut length = 0;
    for period in WAVETABLE_PERIODS {
        offsets.push(length);
        length += period / 2 + 4;
    }
    let bits: Vec<u32> = WAVETABLE_PERIODS
        .iter()
        .map(|period| (period / 2).ilog2())
        .collect();
    let mut gains = Vec::new();
    let mut tables = String::new();
    for table in 0..WAVETABLE_BANKS * WAVETABLES {
        let (bank, wave) = (table / WAVETABLES, table % WAVETABLES);
        let amplitudes: Vec<f64> = (1..=WAVETABLE_HARMONICS)
            .map(|n| wavetable_harmonic(bank, wave, n))
            .collect();
        let rms = (0.5 * amplitudes.iter().map(|a| a * a).sum::<f64>()).sqrt();
        let scale = WAVETABLE_RMS / rms;
        let mut samples = Vec::with_capacity(length);
        for (level, period) in WAVETABLE_PERIODS.into_iter().enumerate() {
            let harmonics = WAVETABLE_HARMONICS >> level;
            samples.extend((0..period / 2 + 4).map(|index| {
                let turns = (index as f64 - 1.0) / period as f64;
                amplitudes[..harmonics]
                    .iter()
                    .enumerate()
                    .map(|(n, a)| {
                        scale * a * (std::f64::consts::TAU * (n + 1) as f64 * turns).sin()
                    })
                    .sum::<f64>()
            }));
        }
        let peak = samples.iter().fold(0.0_f64, |peak, x| peak.max(x.abs()));
        gains.push(peak / f64::from(i16::MAX));
        tables.push_str("    [");
        for sample in samples {
            let value = (sample / peak * f64::from(i16::MAX)).round() as i16;
            tables.push_str(&format!("{value},"));
        }
        tables.push_str("],\n");
    }
    // The shortest digits that give the same `f32`.
    let gains: String = gains.iter().map(|g| format!("{:?},", *g as f32)).collect();
    let source = format!(
        "// Generated by noctum-core/build.rs; do not edit.\n\
         const WAVES: usize = {WAVETABLES};\n\
         const BANKS: usize = {WAVETABLE_BANKS};\n\
         const HARMONICS: usize = {WAVETABLE_HARMONICS};\n\
         const LEVELS: usize = {levels};\n\
         const LEVEL_OFFSETS: [usize; LEVELS] = {offsets:?};\n\
         /// Base 2 logarithm of the intervals of half a period.\n\
         const LEVEL_BITS: [u32; LEVELS] = {bits:?};\n\
         const GAINS: [f32; BANKS * WAVES] = [{gains}];\n\
         static TABLES: [[i16; {length}]; BANKS * WAVES] = [\n{tables}];\n"
    );
    fs::write(path, source).expect("write generated exciter wavetables");
}

/// Sets `fpv5_round` when the build targets a 32-bit ARM core known to have
/// the `VRINT` instructions. Older FPUs lack them (the Pi Zero's, the
/// Cortex-M4's), and stable Rust exposes no FPU `target_feature` on ARM, so
/// this goes by the `target-cpu` flag.
fn detect_fpv5_round() {
    println!("cargo::rustc-check-cfg=cfg(fpv5_round)");
    let arm = env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "arm");
    let cortex_m7 = env::var("CARGO_ENCODED_RUSTFLAGS").is_ok_and(|flags| {
        flags
            .split('\x1f')
            .any(|flag| flag.ends_with("target-cpu=cortex-m7"))
    });
    if arm && cortex_m7 {
        println!("cargo::rustc-cfg=fpv5_round");
    }
}

fn main() {
    detect_fpv5_round();
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    write_wavetables(out_dir.join("exciter_wavetables.rs"));
    let output = out_dir.join("measured_mip_lookup.rs");
    let mut source = String::from(
        "// Generated by noctum-core/build.rs; do not edit.\n\
         #[allow(clippy::excessive_precision, clippy::large_const_arrays)]\n\
         const MIP_SELECTION_LOOKUP: [MipSelection; 1024] = [\n",
    );
    for safe_harmonics in 0..1024_u16 {
        let richer = HARMONIC_LIMITS
            .iter()
            .position(|limit| *limit <= safe_harmonics)
            .unwrap_or(HARMONIC_LIMITS.len() - 1);
        let leaner = (richer + 1).min(HARMONIC_LIMITS.len() - 1);
        let richer_amount = if safe_harmonics == 0 || richer == 0 || richer == leaner {
            1.0
        } else {
            let lower = f64::from(HARMONIC_LIMITS[richer]);
            let upper = f64::from(HARMONIC_LIMITS[richer - 1]);
            (f64::from(safe_harmonics) / lower).ln() / (upper / lower).ln()
        }
        .clamp(0.0, 1.0);
        source.push_str(&format!(
            "    MipSelection {{ richer: {richer}, leaner: {leaner}, richer_amount: {richer_amount:.9e}_f32 }},\n"
        ));
    }
    source.push_str("];\n");
    fs::write(output, source).expect("write generated measured mip lookup");
    println!("cargo::rerun-if-changed=build.rs");
}
