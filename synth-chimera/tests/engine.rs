//! The instrument from outside: tuning, bounds, silence, and changes while it
//! sounds.

use std::ops::{Deref, DerefMut};

use synth_chimera::{
    BodyEngine, EngineInitError, ExciterEngine, GlobalParam, ParamId, Patch, SynthEngine,
    delay_memory_len,
};
use synth_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget},
    param::ParamIndex,
    tuning::midi_to_hz,
};

const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];
const SAMPLE_RATE: f32 = 48_000.0;
const MACROS: [ParamId; 6] = [
    ParamId::ExciterColour,
    ParamId::ExciterShape,
    ParamId::ExciterContour,
    ParamId::BodyStructure,
    ParamId::BodyBrightness,
    ParamId::BodyDamping,
];

#[test]
fn bodies_play_in_tune_at_every_sample_rate() {
    for sample_rate in SAMPLE_RATES {
        for body in [BodyEngine::String, BodyEngine::Modal] {
            for structure in [0.0, 0.5, 1.0] {
                for note in [24, 36, 57, 81, 96, 108, 115, 120, 123, 125, 127] {
                    let mut patch = patch(ExciterEngine::Noise, body);
                    patch.body.structure = structure;
                    patch.body.damping = 0.1;
                    let mut engine = engine(sample_rate, &patch);
                    engine.note_on(note, 1.0);
                    let samples = render(&mut engine, 1.0);
                    let settled = &samples[(0.1 * sample_rate) as usize..];
                    let cents = cents_off(settled, midi_to_hz(note), sample_rate);
                    assert!(
                        cents.abs() <= 6.0,
                        "{body:?} {structure} note {note} at {sample_rate} Hz: {cents} cents"
                    );
                }
            }
        }
    }
}

#[test]
fn extremes_stay_bounded_and_release_to_silence_at_44100_hz() {
    check_extremes(44_100.0);
}

#[test]
fn extremes_stay_bounded_and_release_to_silence_at_48000_hz() {
    check_extremes(48_000.0);
}

#[test]
fn extremes_stay_bounded_and_release_to_silence_at_96000_hz() {
    check_extremes(96_000.0);
}

#[test]
fn a_long_random_performance_stays_bounded() {
    let mut random = Random(1);
    for sample_rate in SAMPLE_RATES {
        let mut engine = engine(sample_rate, &Patch::default());
        let mut loudest = 0.0_f32;
        for _ in 0..3_000 {
            let note = (random.next() * 128.0) as u8;
            match (random.next() * 8.0) as u32 {
                0..3 => engine.note_on(note, random.next()),
                3 => engine.note_off(note),
                4 => engine.handle_control(ControlMessage::AllNotesOff),
                5 => engine.handle_control(ControlMessage::SustainPedal {
                    pressed: random.next() < 0.3,
                }),
                _ => {
                    let id = ParamId::ALL[(random.next() * 10.0) as usize];
                    engine.set_param(id, random.next() * id.spec().max);
                }
            }
            loudest = loudest.max(peak(&render(&mut engine, 0.02 * random.next())));
        }
        assert!((0.1..=1.0).contains(&loudest), "{loudest}");
        engine.handle_control(ControlMessage::SustainPedal { pressed: false });
        engine.handle_control(ControlMessage::AllNotesOff);
        render(&mut engine, 1.5);
        assert!(!engine.is_sounding());
    }
}

#[test]
fn every_strike_of_the_shortest_noise_burst_is_heard() {
    let mut patch = patch(ExciterEngine::Noise, BodyEngine::String);
    patch.exciter.shape = 0.0;
    patch.exciter.contour = 0.0;
    patch.body.damping = 1.0;
    for note in [36, 60, 96] {
        let mut engine = engine(SAMPLE_RATE, &patch);
        let peaks: Vec<f32> = (0..100)
            .map(|_| {
                engine.note_on(note, 1.0);
                let strike = peak(&render(&mut engine, 0.05));
                engine.note_off(note);
                render(&mut engine, 0.5);
                strike
            })
            .collect();
        let loudest = peak(&peaks);
        let weakest = peaks.iter().copied().fold(f32::INFINITY, f32::min);
        assert!(
            weakest > 0.05 * loudest,
            "note {note}: {weakest} of {loudest}"
        );
    }
}

#[test]
fn it_is_as_loud_at_every_sample_rate() {
    for (exciter, body) in combinations() {
        for contour in [0.1, 1.0] {
            let [reference, others @ ..] = [48_000.0, 44_100.0, 96_000.0].map(|sample_rate| {
                let mut patch = patch(exciter, body);
                patch.exciter.contour = contour;
                let mut engine = engine(sample_rate, &patch);
                engine.note_on(48, 0.8);
                let samples = render(&mut engine, 2.0);
                let power: f32 = samples.iter().map(|sample| sample * sample).sum();
                10.0 * (power / samples.len() as f32).log10()
            });
            for level in others {
                let decibels = level - reference;
                // The noise of two rates differs, and a burst of it is short.
                assert!(
                    decibels.abs() < 3.0,
                    "{exciter:?} {body:?} contour {contour}: {decibels} dB"
                );
            }
        }
    }
}

/// A jump of a control, in the middle of a steady sound, must not step the
/// waveform by more than the sound itself moves.
#[test]
fn jumps_of_the_controls_do_not_click() {
    for (exciter, body) in combinations() {
        for id in ParamId::ALL {
            // Every mode sweeps to its new frequency, some by several octaves,
            // so the sound itself gets rough.
            if body == BodyEngine::Modal && id == ParamId::BodyStructure {
                continue;
            }
            for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
                // A smooth sound, where a click would stand out.
                let mut patch = patch(exciter, body);
                patch.exciter.colour = 0.0;
                patch.exciter.contour = 1.0;
                patch.set_param(id, from);
                let mut engine = engine(SAMPLE_RATE, &patch);
                engine.note_on(45, 1.0);
                let mut samples = render(&mut engine, 1.0);
                let before = roughness(&samples[24_000..]);
                engine.set_param(id, to);
                samples.extend(render(&mut engine, 0.05));
                // With the last samples before the change, to see a step at it.
                let change = roughness(&samples[47_998..]);
                let after = roughness(&render(&mut engine, 1.0)[24_000..]);
                // A level that starts to glide bends the wave a little.
                let limit = 1.5 * before.max(after) + 0.01 * peak(&samples);
                assert!(
                    change <= limit,
                    "{exciter:?} {body:?} {id:?} to {to}: {change} between {before} and {after}"
                );
            }
        }
    }
}

/// A bowed note, on which another starts or to which the keys fall back.
#[test]
fn a_new_note_does_not_click_on_a_held_one() {
    for body in BodyEngine::ALL {
        for (first, second) in [(45, 45), (45, 52), (57, 40)] {
            let mut patch = patch(ExciterEngine::Saw, body);
            patch.exciter.colour = 0.0;
            patch.exciter.contour = 1.0;
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(first, 1.0);
            let mut samples = render(&mut engine, 1.0);
            engine.note_on(second, 1.0);
            samples.extend(render(&mut engine, 1.0));
            engine.note_off(second);
            samples.extend(render(&mut engine, 0.5));
            let largest = peak(&samples[24_000..48_000]);
            for (name, change) in [("strike", 48_000), ("fallback", 96_000)] {
                let step = samples[change - 1..change + 1_000]
                    .windows(2)
                    .map(|pair| (pair[1] - pair[0]).abs())
                    .fold(0.0, f32::max);
                assert!(
                    step < 0.1 * largest,
                    "{body:?} {first} {second} {name}: {step} of {largest}"
                );
            }
        }
    }
}

#[test]
fn a_note_just_after_a_body_change_leaves_the_old_body_alone() {
    let modal = patch(ExciterEngine::Noise, BodyEngine::Modal);
    let mut fresh = engine(SAMPLE_RATE, &modal);
    fresh.note_on(60, 1.0);
    let expected = peak(&render(&mut fresh, 0.02));

    let string = patch(ExciterEngine::Noise, BodyEngine::String);
    let mut engine = engine(SAMPLE_RATE, &string);
    engine.note_on(60, 0.01);
    render(&mut engine, 0.1);
    engine.apply_patch(&modal);
    render(&mut engine, 0.002);
    engine.note_on(60, 1.0);
    let level = peak(&render(&mut engine, 0.02));
    assert!(level < 1.3 * expected, "{level} {expected}");
}

#[test]
fn a_note_after_an_engine_change_starts_on_the_new_engine_at_once() {
    let mut fresh = engine(SAMPLE_RATE, &patch(ExciterEngine::Saw, BodyEngine::Modal));
    fresh.note_on(60, 1.0);
    let expected = render(&mut fresh, 0.5);

    let mut engine = engine(
        SAMPLE_RATE,
        &patch(ExciterEngine::Noise, BodyEngine::String),
    );
    engine.note_on(48, 0.02);
    render(&mut engine, 0.3);
    engine.apply_patch(fresh.patch());
    engine.note_on(60, 1.0);
    let changed = render(&mut engine, 0.5);
    // Apart from what is left of the quiet note, which fades out.
    let difference: Vec<f32> = changed.iter().zip(&expected).map(|(a, b)| a - b).collect();
    assert!(peak(&difference) < 0.1 * peak(&expected));
    assert!(peak(&difference[4_800..]) < 0.01 * peak(&expected));
}

/// The exciter change is under way when the voice falls silent, and must not go
/// on under the next note.
#[test]
fn a_note_after_a_change_cut_by_silence_starts_at_full_level() {
    let saw = patch(ExciterEngine::Saw, BodyEngine::Dry);
    let mut fresh = engine(SAMPLE_RATE, &saw);
    fresh.note_on(60, 1.0);
    let expected = peak(&render(&mut fresh, 0.02));

    let noise = patch(ExciterEngine::Noise, BodyEngine::Dry);
    let release = |engine: &mut TestEngine| {
        engine.note_on(60, 1.0);
        render(engine, 0.2);
        engine.note_off(60);
    };
    let mut probe = engine(SAMPLE_RATE, &noise);
    release(&mut probe);
    let mut blocks = 0;
    while probe.is_sounding() {
        render(&mut probe, 0.001);
        blocks += 1;
    }

    let mut engine = engine(SAMPLE_RATE, &noise);
    release(&mut engine);
    for _ in 0..blocks - 5 {
        render(&mut engine, 0.001);
    }
    engine.apply_patch(&saw);
    render(&mut engine, 0.01);
    assert!(!engine.is_sounding());
    engine.note_on(60, 1.0);
    let level = peak(&render(&mut engine, 0.02));
    assert!(
        (0.9..1.1).contains(&(level / expected)),
        "{level} {expected}"
    );
}

#[test]
fn the_last_key_plays_and_a_release_falls_back_without_a_strike() {
    let mut engine = engine(
        SAMPLE_RATE,
        &patch(ExciterEngine::Noise, BodyEngine::String),
    );
    let pitch = |engine: &mut TestEngine, note| {
        let samples = render(engine, 0.5);
        cents_off(&samples[4_800..], midi_to_hz(note), SAMPLE_RATE).abs() < 6.0
    };
    engine.note_on(48, 1.0);
    assert!(pitch(&mut engine, 48));
    engine.note_on(55, 1.0);
    assert!(pitch(&mut engine, 55));
    engine.note_off(55);
    assert!(pitch(&mut engine, 48));
    engine.note_off(48);
    render(&mut engine, 1.5);
    assert!(!engine.is_sounding());
}

#[test]
fn the_pedal_holds_a_released_key() {
    let mut engine = engine(SAMPLE_RATE, &Patch::default());
    engine.handle_control(ControlMessage::SustainPedal { pressed: true });
    engine.note_on(48, 1.0);
    engine.note_off(48);
    render(&mut engine, 1.5);
    assert!(engine.is_sounding());
    engine.handle_control(ControlMessage::SustainPedal { pressed: false });
    render(&mut engine, 1.5);
    assert!(!engine.is_sounding());
}

#[test]
fn messages_set_parameters_by_number_and_bad_ones_are_ignored() {
    let mut engine = engine(SAMPLE_RATE, &Patch::default());
    let set = |param, value| ControlMessage::SetParam {
        target: LayerTarget::Explicit(LayerIndex(0)),
        param,
        value,
    };
    engine.handle_control(set(ParamId::BodyEngine.into(), 2.0));
    engine.handle_control(ControlMessage::edit_param(ParamId::BodyDamping, 9.0));
    let mut expected = Patch::default();
    expected.body.engine = BodyEngine::Modal;
    expected.body.damping = 1.0;
    assert_eq!(engine.patch(), &expected);
    engine.handle_control(set(ParamIndex(99), 0.5));
    engine.handle_control(set(ParamId::BodyDamping.into(), f32::NAN));
    assert_eq!(engine.patch(), &expected);

    engine.handle_control(GlobalParam::MasterVolume(0.0));
    render(&mut engine, 0.1);
    engine.note_on(60, 1.0);
    assert_eq!(peak(&render(&mut engine, 0.1)), 0.0);
}

#[test]
fn the_output_does_not_depend_on_the_buffer_size_or_old_memory() {
    let render_with = |memory: f32, frames: usize| {
        let memory = vec![memory; delay_memory_len(SAMPLE_RATE) + 7];
        let mut engine = SynthEngine::new(SAMPLE_RATE, memory).unwrap();
        engine.note_on(40, 1.0);
        let mut samples = vec![0.0; 9_600];
        for buffer in samples.chunks_mut(2 * frames) {
            engine.process_interleaved(buffer, 2);
        }
        samples
    };
    let expected = render_with(0.0, 4_800);
    assert!(expected.chunks(2).all(|frame| frame[0] == frame[1]));
    assert_eq!(render_with(1.0, 37), expected);
}

#[test]
fn bad_rates_and_short_memory_are_refused() {
    for rate in [0.0, -48_000.0, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            SynthEngine::new(rate, vec![0.0; 100_000]),
            Err(EngineInitError::InvalidSampleRate(_))
        ));
    }
    let needed = delay_memory_len(SAMPLE_RATE);
    assert_eq!(
        SynthEngine::new(SAMPLE_RATE, vec![0.0; needed - 1]).err(),
        Some(EngineInitError::ShortDelayMemory {
            needed,
            given: needed - 1
        })
    );
}

/// Plays every corner of the six macros, each a note that is held and then
/// released.
fn check_extremes(sample_rate: f32) {
    for (exciter, body) in combinations() {
        for corner in 0..1 << MACROS.len() {
            let mut patch = patch(exciter, body);
            for (bit, id) in MACROS.into_iter().enumerate() {
                patch.set_param(id, f32::from(u8::from(corner >> bit & 1 == 1)));
            }
            for note in [0, 36, 127] {
                let name = format!("{exciter:?} {body:?} {corner:06b} note {note}");
                let mut engine = engine(sample_rate, &patch);
                engine.note_on(note, 1.0);
                let held = render(&mut engine, 0.2);
                assert!(peak(&held) <= 1.0, "{name}: {}", peak(&held));
                engine.note_off(note);
                for _ in 0..15 {
                    let tail = render(&mut engine, 0.1);
                    assert!(peak(&tail) <= 1.0, "{name}: {}", peak(&tail));
                    if !engine.is_sounding() {
                        break;
                    }
                }
                assert!(!engine.is_sounding(), "{name} still sounds");
                assert_eq!(peak(&render(&mut engine, 0.01)), 0.0, "{name}");
            }
        }
    }
}

fn combinations() -> impl Iterator<Item = (ExciterEngine, BodyEngine)> {
    ExciterEngine::ALL
        .into_iter()
        .flat_map(|exciter| BodyEngine::ALL.into_iter().map(move |body| (exciter, body)))
}

fn patch(exciter: ExciterEngine, body: BodyEngine) -> Patch {
    let mut patch = Patch::default();
    patch.exciter.engine = exciter;
    patch.body.engine = body;
    patch
}

fn engine(sample_rate: f32, patch: &Patch) -> TestEngine {
    let memory = vec![0.0; delay_memory_len(sample_rate)];
    let mut engine = SynthEngine::new(sample_rate, memory).unwrap();
    engine.apply_patch(patch);
    TestEngine {
        engine,
        sample_rate,
    }
}

/// An engine that knows its sample rate, to render seconds.
struct TestEngine {
    engine: SynthEngine<Vec<f32>>,
    sample_rate: f32,
}

impl Deref for TestEngine {
    type Target = SynthEngine<Vec<f32>>;

    fn deref(&self) -> &Self::Target {
        &self.engine
    }
}

impl DerefMut for TestEngine {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.engine
    }
}

fn render(engine: &mut TestEngine, seconds: f32) -> Vec<f32> {
    let mut samples = vec![0.0; (seconds * engine.sample_rate) as usize];
    engine.process_interleaved(&mut samples, 1);
    samples
}

/// Largest magnitude; infinite if a sample is not a number.
fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, sample| {
        if sample.is_finite() {
            f32::max(peak, sample.abs())
        } else {
            f32::INFINITY
        }
    })
}

/// Largest second difference: small for a smooth wave, large at a step.
fn roughness(samples: &[f32]) -> f32 {
    samples
        .windows(3)
        .map(|s| (s[0] - 2.0 * s[1] + s[2]).abs())
        .fold(0.0, f32::max)
}

/// Cents from `expected` to the strongest frequency within a semitone.
fn cents_off(samples: &[f32], expected: f32, sample_rate: f32) -> f32 {
    let power = |cents: f32| {
        let hertz = f64::from(expected) * (f64::from(cents) / 1200.0).exp2();
        let step = std::f64::consts::TAU * hertz / f64::from(sample_rate);
        let window = std::f64::consts::TAU / samples.len() as f64;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (index, sample) in samples.iter().enumerate() {
            let index = index as f64;
            let level = f64::from(*sample) * (0.5 - 0.5 * (window * index).cos());
            let (sin, cos) = (step * index).sin_cos();
            real += level * cos;
            imaginary += level * sin;
        }
        real * real + imaginary * imaginary
    };
    let strongest = |centre: f32, step: f32| {
        (-10..=10)
            .map(|offset| centre + step * offset as f32)
            .map(|cents| (cents, power(cents)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(centre, |(cents, _)| cents)
    };
    strongest(strongest(0.0, 10.0), 1.0)
}

/// Numbers from 0 to 1, the same in every run.
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
}
