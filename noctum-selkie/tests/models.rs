//! The settings that only one engine has: each is heard, stays in tune and leaves
//! the other engines alone. `engine.rs` turns them in its random runs and checks
//! that a jump of one does not click.

mod common;

use noctum_core::{param::ParamKind, tuning::midi_to_hz};
use noctum_selkie::{ExciterEngine, ParamId, Patch, ResonatorEngine};

use crate::common::{cents_off, combinations, engine, level, patch, peak, render};

const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];
const SAMPLE_RATE: f32 = 48_000.0;

/// `steps` values from one end of a parameter to the other, or all choices.
fn values(id: ParamId, steps: usize) -> Vec<f32> {
    let spec = id.spec();
    let count = match spec.kind {
        ParamKind::Choice { count, .. } => count,
        _ => steps,
    };
    let share = |index| index as f32 / (count - 1) as f32;
    (0..count)
        .map(|index| spec.min + share(index) * (spec.max - spec.min))
        .collect()
}

/// A sound in which each setting has something to work on.
fn telling_patch(id: ParamId) -> Patch {
    let exciter = ExciterEngine::ALL
        .into_iter()
        .find(|engine| engine.settings().contains(&id));
    let resonator = ResonatorEngine::ALL
        .into_iter()
        .find(|engine| engine.settings().contains(&id));
    let mut patch = match (exciter, resonator) {
        (Some(exciter), _) => patch(exciter, ResonatorEngine::Dry),
        (None, Some(ResonatorEngine::Tube)) => patch(ExciterEngine::Noise, ResonatorEngine::Tube),
        (None, resonator) => patch(ExciterEngine::Mallet, resonator.unwrap()),
    };
    patch.exciter.contour = match patch.exciter.engine {
        ExciterEngine::Mallet => 0.5,
        _ => 0.9,
    };
    if resonator == Some(ResonatorEngine::Comb) {
        // A fifth, so that the second comb can go up and down.
        patch.resonator.structure = 0.75;
    }
    patch
}

fn own_settings() -> impl Iterator<Item = ParamId> {
    let exciters = ExciterEngine::ALL
        .into_iter()
        .flat_map(|engine| engine.settings());
    let resonators = ResonatorEngine::ALL
        .into_iter()
        .flat_map(|engine| engine.settings());
    exciters.chain(resonators).copied()
}

/// Power of the spectrum in third-octave bands, in dB.
fn bands(samples: &[f32]) -> Vec<f32> {
    let edges: Vec<f32> = (0..=27).map(|n| 40.0 * (n as f32 / 3.0).exp2()).collect();
    let mut powers = vec![0.0_f64; edges.len() - 1];
    for stretch in samples.as_chunks::<4_096>().0.iter().take(6) {
        for (band, edge) in powers.iter_mut().zip(edges.windows(2)) {
            *band += (0..24)
                .map(|step| {
                    let share = (step as f32 + 0.5) / 24.0;
                    power_at(stretch, edge[0] * (edge[1] / edge[0]).powf(share))
                })
                .sum::<f64>();
        }
    }
    let loudest = powers.iter().copied().fold(1e-12, f64::max);
    powers
        .into_iter()
        // What is 50 dB below the loudest is not heard beside it.
        .map(|power| 10.0 * (power.max(1e-5 * loudest)).log10() as f32)
        .collect()
}

fn power_at(samples: &[f32], hertz: f32) -> f64 {
    let angle = std::f64::consts::TAU * f64::from(hertz) / f64::from(SAMPLE_RATE);
    let window = std::f64::consts::TAU / samples.len() as f64;
    let (mut real, mut imaginary) = (0.0, 0.0);
    for (index, sample) in samples.iter().enumerate() {
        let index = index as f64;
        let level = f64::from(*sample) * (0.5 - 0.5 * (window * index).cos());
        let (sin, cos) = (angle * index).sin_cos();
        real += level * cos;
        imaginary += level * sin;
    }
    (real * real + imaginary * imaginary) / (samples.len() as f64).powi(2)
}

/// Every quarter of the travel, and every choice, moves the bands of the spectrum
/// of a note by 0.7 dB or more on average, which is easy to hear.
#[test]
fn every_setting_is_heard_over_its_whole_range() {
    // The partials that the reed makes are few, below: the breath fills the bands.
    for id in own_settings().filter(|id| *id != ParamId::TubeReed) {
        let spectra: Vec<_> = values(id, 5)
            .into_iter()
            .map(|value| {
                let mut patch = telling_patch(id);
                patch.set_param(id, value);
                let mut engine = engine(SAMPLE_RATE, &patch);
                engine.note_on(48, 0.8);
                bands(&render(&mut engine, 0.55))
            })
            .collect();
        for (step, pair) in spectra.windows(2).enumerate() {
            let change = pair[0].iter().zip(&pair[1]).map(|(a, b)| (a - b).abs());
            let mean = change.sum::<f32>() / pair[0].len() as f32;
            println!("{id:?} step {step}: {mean:.2} dB");
            assert!(mean > 0.7, "{id:?} step {step}: {mean} dB");
        }
    }
}

/// A softer reed makes more of the second and third partial, in each quarter of the
/// knob.
#[test]
fn the_reed_goes_from_reedy_to_pure() {
    for structure in [0.0, 0.5] {
        let partials = values(ParamId::TubeReed, 5).into_iter().map(|reed| {
            let mut patch = patch(ExciterEngine::Noise, ResonatorEngine::Tube);
            patch.exciter.contour = 1.0;
            patch.resonator.structure = structure;
            patch.set_param(ParamId::TubeReed, reed);
            patch.set_param(ParamId::TubeBreath, -1.0);
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(60, 0.8);
            render(&mut engine, 0.5);
            let samples = render(&mut engine, 1.5);
            let parts = samples.as_chunks::<9_600>().0.iter();
            let count = parts.len() as f64;
            let power: f64 = parts
                .map(|part| {
                    let [first, second, third] =
                        [1.0, 2.0, 3.0].map(|n| power_at(part, n * midi_to_hz(60)));
                    (second + third) / first
                })
                .sum();
            10.0 * (power / count).log10()
        });
        let partials: Vec<f64> = partials.collect();
        println!("{structure}: {partials:.1?} dB");
        assert!(
            partials.is_sorted_by(|softer, stiffer| *softer > stiffer + 0.4),
            "{partials:?}"
        );
        assert!(partials[0] > partials[4] + 10.0);
    }
}

/// One of an engine that does not play changes nothing at all.
#[test]
fn settings_leave_the_other_engines_alone() {
    for (exciter, resonator) in combinations() {
        let play = |changes: bool| {
            let mut patch = patch(exciter, resonator);
            if changes {
                for id in own_settings() {
                    let is_own =
                        exciter.settings().contains(&id) || resonator.settings().contains(&id);
                    if !is_own {
                        let spec = id.spec();
                        let default = Patch::default().param(id);
                        let end = if default == spec.max {
                            spec.min
                        } else {
                            spec.max
                        };
                        patch.set_param(id, end);
                    }
                }
            }
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(48, 0.8);
            render(&mut engine, 0.2)
        };
        assert_eq!(play(false), play(true), "{exciter:?} {resonator:?}");
    }
}

/// Every resonator, struck, at both ends of each of its settings, one by one and
/// together; and every exciter that has a pitch into a string.
#[test]
fn settings_keep_the_note_in_tune() {
    let mut worst = 0.0_f32;
    let mut check = |patch: &Patch, name: &str| {
        for sample_rate in SAMPLE_RATES {
            for note in [24, 45, 69, 93, 108, 120, 127] {
                let mut engine = engine(sample_rate, patch);
                engine.note_on(note, 1.0);
                let samples = render(&mut engine, 1.0);
                let settled = &samples[(0.1 * sample_rate) as usize..];
                let cents = cents_off(settled, midi_to_hz(note), sample_rate);
                worst = worst.max(cents.abs());
                assert!(
                    cents.abs() <= 6.0,
                    "{name} note {note} at {sample_rate} Hz: {cents} cents"
                );
            }
        }
    };
    let ends = |settings: &[ParamId]| -> Vec<Vec<(ParamId, f32)>> {
        let choices = settings.iter().map(|id| {
            let mut values = values(*id, 2);
            values.push(Patch::default().param(*id));
            values
        });
        choices
            .zip(settings)
            .fold(vec![vec![]], |all, (values, id)| {
                all.iter()
                    .flat_map(|before| {
                        values.iter().map(|value| {
                            let mut settings = before.clone();
                            settings.push((*id, *value));
                            settings
                        })
                    })
                    .collect()
            })
    };
    let resonators = ResonatorEngine::ALL.into_iter().skip(1);
    for resonator in resonators {
        for settings in ends(resonator.settings()) {
            let mut patch = patch(ExciterEngine::Mallet, resonator);
            patch.resonator.damping = 0.1;
            for (id, value) in &settings {
                patch.set_param(*id, *value);
            }
            check(&patch, &format!("{settings:?}"));
        }
    }
    for exciter in ExciterEngine::ALL {
        for settings in ends(exciter.settings()) {
            let mut patch = patch(exciter, ResonatorEngine::String);
            patch.resonator.damping = 0.1;
            for (id, value) in &settings {
                patch.set_param(*id, *value);
            }
            check(&patch, &format!("{settings:?}"));
        }
    }
    println!("worst: {worst} cents");
}

/// The breath and the reed, while noise blows the tube.
#[test]
fn a_blown_tube_stays_in_tune_whatever_its_reed_and_breath() {
    let mut worst = 0.0_f32;
    for sample_rate in SAMPLE_RATES {
        for (structure, reed, breath, note) in [0.0, 0.5, 1.0]
            .into_iter()
            .flat_map(|structure| [-1.0, 0.0, 1.0].map(|reed| (structure, reed)))
            .flat_map(|(structure, reed)| [-1.0, 1.0].map(|breath| (structure, reed, breath)))
            .flat_map(|(structure, reed, breath)| {
                [36, 48, 60, 72, 84, 96, 108, 120].map(|note| (structure, reed, breath, note))
            })
        {
            let mut patch = patch(ExciterEngine::Noise, ResonatorEngine::Tube);
            patch.exciter.contour = 1.0;
            patch.resonator.structure = structure;
            patch.set_param(ParamId::TubeReed, reed);
            patch.set_param(ParamId::TubeBreath, breath);
            let mut engine = engine(sample_rate, &patch);
            engine.note_on(note, 1.0);
            render(&mut engine, 0.5);
            let cents = cents_off(&render(&mut engine, 1.5), midi_to_hz(note), sample_rate);
            worst = worst.max(cents.abs());
            // Much air moves the measured pitch by chance.
            let limit = if breath > 0.0 { 8.0 } else { 6.0 };
            assert!(
                cents.abs() <= limit,
                "{structure} reed {reed} breath {breath} note {note} at {sample_rate} Hz: {cents}"
            );
        }
    }
    println!("worst: {worst} cents");
}

/// The hiss of a wave in the tube goes over the range of Breath once, as that of
/// the noise that blows it does: from an eighth to three times the usual.
#[test]
fn breath_moves_the_hiss_of_a_wave_by_what_it_says() {
    for exciter in [ExciterEngine::Saw, ExciterEngine::Wavetable] {
        let [low, usual, high] = [-1.0, 0.0, 1.0].map(|breath| {
            let mut patch = patch(exciter, ResonatorEngine::Tube);
            patch.exciter.contour = 1.0;
            patch.resonator.structure = 0.0;
            patch.set_param(ParamId::TubeBreath, breath);
            beside_the_harmonics(&patch, 60)
        });
        println!("{exciter:?}: {low:.1} {usual:.1} {high:.1} dB");
        assert!(
            (low - usual + 18.1).abs() < 1.5,
            "{exciter:?}: {low} {usual}"
        );
        assert!(
            (high - usual - 9.5).abs() < 1.5,
            "{exciter:?}: {high} {usual}"
        );
    }
}

/// A sine folds back less: `the_drive_makes_partials_and_folds_little_back` in
/// `noctum-core`. Here the richest wave meets the brightest filter.
#[test]
fn the_drive_folds_little_of_a_bright_wave_back() {
    for (exciter, mode, note) in [
        (ExciterEngine::Wavetable, 0.0, 81),
        (ExciterEngine::Wavetable, 0.0, 93),
        (ExciterEngine::Saw, 0.0, 101),
        (ExciterEngine::Saw, 2.0, 101),
    ] {
        let [clean, driven] = [0.0, 1.0].map(|drive| {
            let mut patch = patch(exciter, ResonatorEngine::Filter);
            patch.exciter.colour = 1.0;
            patch.exciter.shape = if exciter == ExciterEngine::Saw {
                0.0
            } else {
                1.0
            };
            patch.exciter.contour = 1.0;
            patch.resonator.structure = 1.0;
            patch.resonator.brightness = 1.0;
            patch.resonator.damping = 0.35;
            patch.set_param(ParamId::FilterMode, mode);
            patch.set_param(ParamId::FilterDrive, drive);
            beside_the_harmonics(&patch, note)
        });
        println!("{exciter:?} mode {mode} note {note}: {clean:.1} dB, driven {driven:.1} dB");
        assert!(
            clean < -45.0 && driven < -30.0,
            "{exciter:?} {note}: {clean} {driven}"
        );
    }
}

/// The power of a held note that is at none of its harmonics, over that of the whole,
/// in dB.
fn beside_the_harmonics(patch: &Patch, note: u8) -> f32 {
    let mut engine = engine(SAMPLE_RATE, patch);
    engine.note_on(note, 1.0);
    render(&mut engine, 6.0);
    let mut left: Vec<f64> = render(&mut engine, 1.0)
        .into_iter()
        .map(f64::from)
        .collect();
    let length = left.len() as f64;
    // Both sums under a window that keeps a harmonic to itself.
    let window = |index: usize| {
        let turn = std::f64::consts::TAU * index as f64 / length;
        0.358_75 - 0.488_29 * turn.cos() + 0.141_28 * (2.0 * turn).cos()
            - 0.011_68 * (3.0 * turn).cos()
    };
    for (index, sample) in left.iter_mut().enumerate() {
        *sample *= window(index);
    }
    let power = |samples: &[f64]| samples.iter().map(|x| x * x).sum::<f64>();
    let whole = power(&left);
    let hertz = 440.0 * ((f64::from(note) - 69.0) / 12.0).exp2();
    let weight: f64 = (0..left.len()).map(|index| window(index).powi(2)).sum();
    for harmonic in 1..=(0.5 * f64::from(SAMPLE_RATE) / hertz) as usize {
        let turn = std::f64::consts::TAU * harmonic as f64 * hertz / f64::from(SAMPLE_RATE);
        // What fits the samples best, as they are weighed.
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in left.iter().enumerate() {
            let (sin, cos) = (turn * index as f64).sin_cos();
            real += sample * window(index) * cos;
            imaginary += sample * window(index) * sin;
        }
        for (index, sample) in left.iter_mut().enumerate() {
            let (sin, cos) = (turn * index as f64).sin_cos();
            *sample -= 2.0 / weight * window(index) * (real * cos + imaginary * sin);
        }
    }
    (10.0 * (power(&left) / whole).log10()) as f32
}

/// The second comb is where its tuning says, up and down.
#[test]
fn the_second_comb_is_in_tune() {
    for (semitones, polarity) in [-12.0, -5.0, -2.0, 3.0, 7.0, 12.0]
        .into_iter()
        .flat_map(|semitones| [0.0, 1.0].map(|polarity| (semitones, polarity)))
    {
        let mut patch = patch(ExciterEngine::Mallet, ResonatorEngine::Comb);
        patch.resonator.damping = 0.1;
        patch.set_param(ParamId::CombPolarity, polarity);
        patch.set_param(ParamId::CombTuning, f32::cbrt(semitones / 12.0));
        for note in [30, 57, 84] {
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(note, 1.0);
            let samples = &render(&mut engine, 1.0)[4_800..];
            let expected = midi_to_hz(note) * (semitones / 12.0_f32).exp2();
            let cents = cents_off(samples, expected, SAMPLE_RATE);
            assert!(
                cents.abs() <= 6.0,
                "{semitones} semitones from {note}, polarity {polarity}: {cents} cents"
            );
        }
    }
}

/// With all settings of both engines at one end, at the other, and at each mix of
/// the two ends.
#[test]
fn extremes_stay_bounded_and_release_to_silence() {
    for (exciter, resonator) in combinations() {
        let settings = [exciter.settings(), resonator.settings()].concat();
        for corner in 0..1 << settings.len() {
            let mut patch = patch(exciter, resonator);
            for (bit, id) in settings.iter().enumerate() {
                let spec = id.spec();
                let end = if corner >> bit & 1 == 1 {
                    spec.max
                } else {
                    spec.min
                };
                patch.set_param(*id, end);
            }
            for (note, macros, sample_rate) in [0, 40, 100, 127]
                .into_iter()
                .flat_map(|note| [0.0, 1.0].map(|macros| (note, macros)))
                .flat_map(|(note, macros)| SAMPLE_RATES.map(|rate| (note, macros, rate)))
            {
                patch.exciter.colour = macros;
                patch.exciter.contour = macros;
                patch.resonator.brightness = macros;
                patch.resonator.damping = 0.0;
                patch.play.damper = 1.0;
                let name = format!(
                    "{exciter:?} {resonator:?} {corner:04b} note {note}, macros {macros}, {sample_rate} Hz"
                );
                let mut engine = engine(sample_rate, &patch);
                engine.note_on(note, 1.0);
                let held = peak(&render(&mut engine, 0.2));
                assert!(held <= 1.0, "{name}: {held}");
                engine.note_off(note);
                render(&mut engine, 1.5);
                assert!(!engine.is_sounding(), "{name} still sounds");
            }
        }
    }
}

/// However few grains there are.
#[test]
fn no_pluck_of_sparse_noise_is_silent() {
    for resonator in ResonatorEngine::ALL {
        for density in [0.0, 0.3, 0.7] {
            let mut patch = patch(ExciterEngine::Noise, resonator);
            patch.exciter.shape = 0.0;
            patch.exciter.contour = 0.0;
            patch.resonator.damping = 1.0;
            patch.set_param(ParamId::NoiseDensity, density);
            let mut engine = engine(SAMPLE_RATE, &patch);
            let peaks: Vec<f32> = (0..60)
                .map(|_| {
                    engine.note_on(60, 1.0);
                    let strike = peak(&render(&mut engine, 0.05));
                    engine.note_off(60);
                    render(&mut engine, 0.4);
                    strike
                })
                .collect();
            let weakest = peaks.iter().copied().fold(f32::INFINITY, f32::min);
            assert!(
                weakest > 0.05 * peak(&peaks),
                "{resonator:?} {density}: {weakest} of {}",
                peak(&peaks)
            );
        }
    }
}

/// Of each setting over its travel, with every partner that it plays with.
#[test]
fn settings_keep_the_loudness() {
    for id in own_settings() {
        for (exciter, resonator) in combinations() {
            if !(exciter.settings().contains(&id) || resonator.settings().contains(&id)) {
                continue;
            }
            for contour in [0.1, 0.9] {
                let levels: Vec<f32> = values(id, 5)
                    .into_iter()
                    .map(|value| {
                        let mut patch = patch(exciter, resonator);
                        patch.exciter.contour = contour;
                        patch.set_param(id, value);
                        let mut engine = engine(SAMPLE_RATE, &patch);
                        engine.note_on(48, 0.8);
                        level(&render(&mut engine, 0.7))
                    })
                    .collect();
                println!("{id:?} {exciter:?} {resonator:?} {contour}: {levels:.1?}");
                let loudest = levels.iter().copied().fold(f32::MIN, f32::max);
                let softest = levels.iter().copied().fold(f32::MAX, f32::min);
                // How a burst of few grains hits a resonance is up to chance.
                let limit = if exciter == ExciterEngine::Noise {
                    15.0
                } else {
                    10.0
                };
                assert!(
                    loudest - softest < limit,
                    "{id:?} {exciter:?} {resonator:?} {contour}: {levels:?}"
                );
            }
        }
    }
}
