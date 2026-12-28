//! The factory patches, played as a player would: what each does loudness-wise,
//! that it stays finite and in range, and that it falls silent.

mod common;

use noctum_selkie::{
    ExciterEngine, FACTORY_PATCHES, FactoryPatch, ModDestination, ModSlot, ModSource, ParamId,
    Patch, PlayMode, ResonatorEngine,
};

use common::{TestEngine, engine, peak, render};

const RATE: f32 = 48_000.0;
const HELD_SECONDS: f32 = 1.5;
/// Keys of the loudness phrase, in the range most of these are played in.
const NOTES: [u8; 3] = [36, 48, 60];
/// How far apart the loudest and the quietest patch may be.
const MOST_SPREAD_DB: f64 = 7.0;
/// The loudest a patch may be at full velocity, under the ±1 where the output is
/// rounded off.
const MOST_PEAK: f32 = 0.9;

/// Presses `note`; with the arpeggiator on, a chord over it, so that it has
/// notes to step through.
fn press(engine: &mut TestEngine, patch: &Patch, note: u8, velocity: f32) {
    engine.note_on(note, velocity);
    if patch.arp.enabled {
        engine.note_on(note + 7, velocity);
        engine.note_on(note + 12, velocity);
    }
}

fn release(engine: &mut TestEngine, patch: &Patch, note: u8) {
    engine.note_off(note);
    if patch.arp.enabled {
        engine.note_off(note + 7);
        engine.note_off(note + 12);
    }
}

/// The loudest 100 ms of a held key in LUFS, K-weighted as in ITU-R BS.1770.
fn loudness(patch: &Patch, note: u8) -> f64 {
    let mut engine = engine(RATE, patch);
    press(&mut engine, patch, note, 0.8);
    let samples = render(&mut engine, HELD_SECONDS);
    let shelf = biquad(
        samples.iter().map(|&x| f64::from(x)),
        [
            1.535_124_859_586_97,
            -2.691_696_189_406_38,
            1.198_392_810_852_85,
        ],
        [-1.690_659_293_182_41, 0.732_480_774_215_85],
    );
    let weighted = biquad(
        shelf.into_iter(),
        [1.0, -2.0, 1.0],
        [-1.990_047_454_833_98, 0.990_072_250_366_21],
    );
    let window = (0.1 * RATE) as usize;
    let loudest = weighted
        .windows(window)
        .step_by(window / 10)
        .map(|window| window.iter().map(|x| x * x).sum::<f64>() / window.len() as f64)
        .fold(0.0, f64::max);
    -0.691 + 10.0 * loudest.max(1e-12).log10()
}

fn biquad(samples: impl Iterator<Item = f64>, b: [f64; 3], a: [f64; 2]) -> Vec<f64> {
    let (mut first, mut second) = (0.0, 0.0);
    samples
        .map(|x| {
            let y = b[0] * x + first;
            first = b[1] * x - a[0] * y + second;
            second = b[2] * x - a[1] * y;
            y
        })
        .collect()
}

#[test]
fn every_exciter_and_resonator_has_a_patch_and_some_use_the_rest() {
    let patches = || FACTORY_PATCHES.iter().map(|factory| factory.patch);
    for engine in ExciterEngine::ALL {
        assert!(patches().any(|p| p.exciter.engine == engine), "{engine:?}");
    }
    for engine in ResonatorEngine::ALL {
        assert!(
            patches().any(|p| p.resonator.engine == engine),
            "{engine:?}"
        );
    }
    assert!(patches().any(|p| p.modulation.iter().any(|slot| slot.amount != 0.0)));
    assert!(patches().any(|p| p.arp.enabled));
    assert!(patches().any(|p| p.delay.mix > 0.0));
    assert!(patches().any(|p| p.reverb.mix > 0.0));
}

#[test]
fn every_patch_has_a_name_of_its_own_and_values_in_range() {
    for (index, FactoryPatch { path, patch, .. }) in FACTORY_PATCHES.iter().enumerate() {
        let (folder, name) = path.split_once('/').expect("a folder and a name");
        assert!(!folder.is_empty() && !name.is_empty() && !name.contains('/'));
        for other in &FACTORY_PATCHES[..index] {
            let other = other.path.split_once('/').unwrap().1;
            assert!(!other.eq_ignore_ascii_case(name), "two of {name}");
        }
        for id in ParamId::ALL {
            let spec = id.spec();
            assert_eq!(
                spec.clamp(patch.param(id)),
                patch.param(id),
                "{path} {id:?}"
            );
        }
        assert_eq!(patch.validated(), *patch, "{path}");
        assert!(!patch.arp.hold, "{path} would never end");
    }
}

#[test]
fn every_patch_sounds_about_as_loud_as_the_others() {
    let mut levels = Vec::new();
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        // Poly plays each voice 6 dB down, to leave room for chords.
        let headroom = if patch.play.mode == PlayMode::Poly {
            6.0
        } else {
            0.0
        };
        let notes = NOTES.map(|note| loudness(patch, note) + headroom);
        // The mean over the notes: a resonator rings some louder than others.
        let level = notes.iter().sum::<f64>() / notes.len() as f64;
        println!("{path:<22} {level:6.1} LUFS  {notes:5.1?}");
        for (note, level) in NOTES.into_iter().zip(notes) {
            assert!(level > -30.0, "{path} at {note}: {level}");
        }
        levels.push(level);
    }
    let low = levels.iter().copied().fold(f64::MAX, f64::min);
    let high = levels.iter().copied().fold(f64::MIN, f64::max);
    println!("from {low:.1} to {high:.1}, spread {:.1} dB", high - low);
    assert!(high - low <= MOST_SPREAD_DB, "{low:.1} to {high:.1}");
}

/// Every key from the lowest to the highest played range, hard and soft, with
/// the wheel and the aftertouch at both ends.
#[test]
fn no_patch_clips_or_blows_up() {
    let mut highest = 0.0_f32;
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        let mut of_patch = 0.0_f32;
        for note in [24, 31, 36, 43, 48, 55, 60, 67, 72, 79, 84, 96] {
            for (velocity, controllers) in [(1.0, 0.0), (1.0, 1.0), (0.2, 0.0)] {
                let mut engine = engine(RATE, patch);
                engine.mod_wheel(controllers);
                engine.pressure(controllers);
                press(&mut engine, patch, note, velocity);
                let held = peak(&render_stereo(&mut engine, 1.0));
                assert!(held > 0.005, "{path} at {note}, {velocity}: {held}");
                of_patch = of_patch.max(held);
            }
        }
        println!("{path:<22} peak {of_patch:.2}");
        assert!(of_patch < MOST_PEAK, "{path}: {of_patch}");
        highest = highest.max(of_patch);
    }
    println!("highest peak {highest:.2}");
}

/// Left and right by turns: the mean of a mono render hides the peaks of a wide
/// reverb.
fn render_stereo(engine: &mut TestEngine, seconds: f32) -> Vec<f32> {
    let mut samples = vec![0.0; 2 * (seconds * RATE) as usize];
    engine.process_interleaved(&mut samples, 2);
    samples
}

/// A resonance takes seconds to build up under a held key. These are keys at
/// which pads have run into the limiter.
#[test]
fn no_held_key_builds_up_into_the_limiter() {
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        for note in [33, 48, 59, 85] {
            let mut engine = engine(RATE, patch);
            press(&mut engine, patch, note, 1.0);
            let held = peak(&render_stereo(&mut engine, 10.0));
            assert!(held < MOST_PEAK, "{path} at {note}: {held}");
        }
    }
}

/// How strong the part of `samples` at `hertz` is.
fn partial(samples: &[f32], hertz: f64) -> f64 {
    let step = std::f64::consts::TAU * hertz / f64::from(RATE);
    let window = std::f64::consts::TAU / samples.len() as f64;
    let (mut real, mut imaginary) = (0.0, 0.0);
    for (index, sample) in samples.iter().enumerate() {
        let index = index as f64;
        let level = f64::from(*sample) * (0.5 - 0.5 * (window * index).cos());
        let (sin, cos) = (step * index).sin_cos();
        real += level * cos;
        imaginary += level * sin;
    }
    real.hypot(imaginary)
}

/// A held bass is heard at its key, not an octave up, however hard it is played.
#[test]
fn a_bass_is_heard_at_the_pitch_of_its_key() {
    let basses = FACTORY_PATCHES
        .iter()
        .filter(|f| f.path.starts_with("Bass/"));
    for FactoryPatch { path, patch, .. } in basses {
        for note in [33, 40] {
            let hertz = 440.0 * ((f64::from(note) - 69.0) / 12.0).exp2();
            for velocity in [0.2, 0.6, 0.8, 1.0] {
                let mut engine = engine(RATE, patch);
                engine.note_on(note, velocity);
                render(&mut engine, 0.8);
                let held = render(&mut engine, 0.5);
                let octave = partial(&held, 2.0 * hertz) / partial(&held, hertz);
                // At most 3 dB over the fundamental.
                assert!(octave < 1.41, "{path} at {note}, {velocity}: {octave}");
            }
        }
    }
}

/// There is one source to a route, so a controller on the pitch is no vibrato:
/// it puts the instrument out of tune for as long as it is up.
#[test]
fn no_controller_detunes_a_patch() {
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        for route in patch.modulation {
            let held_by_hand = matches!(
                route.source,
                ModSource::Velocity | ModSource::ModWheel | ModSource::Aftertouch
            );
            assert!(
                !held_by_hand || route.destination != ModDestination::Pitch,
                "{path}"
            );
        }
    }
}

#[test]
fn every_patch_falls_silent_after_its_keys() {
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        for note in [36, 60] {
            let mut engine = engine(RATE, patch);
            press(&mut engine, patch, note, 1.0);
            render(&mut engine, 2.0);
            release(&mut engine, patch, note);
            let mut seconds = 0;
            while engine.is_sounding() {
                assert!(peak(&render(&mut engine, 1.0)).is_finite(), "{path}");
                seconds += 1;
                assert!(seconds <= 30, "{path} at {note} rings on");
            }
            println!("{path:<22} {note}: silent within {seconds} s");
            assert_eq!(peak(&render(&mut engine, 0.5)), 0.0, "{path}");
        }
    }
}

/// What a route is for is heard: without it the patch plays differently.
#[test]
fn every_route_of_a_patch_changes_its_sound() {
    let played = |patch: &Patch| {
        let mut engine = engine(RATE, patch);
        engine.mod_wheel(1.0);
        engine.pressure(1.0);
        press(&mut engine, patch, 48, 0.6);
        render(&mut engine, 1.0)
    };
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        let with = played(patch);
        for (slot, route) in patch.modulation.iter().enumerate() {
            if route.source == ModSource::Off {
                continue;
            }
            let mut without = *patch;
            without.modulation[slot] = ModSlot::default();
            assert_ne!(played(&without), with, "{path} route {slot}");
        }
    }
}

#[test]
fn every_patch_plays_at_the_other_sample_rates() {
    for FactoryPatch { path, patch, .. } in &FACTORY_PATCHES {
        for rate in [44_100.0, 96_000.0] {
            let mut engine = engine(rate, patch);
            press(&mut engine, patch, 48, 1.0);
            let held = peak(&render(&mut engine, 1.0));
            assert!(held > 0.005 && held < MOST_PEAK, "{path} at {rate}: {held}");
        }
    }
}
