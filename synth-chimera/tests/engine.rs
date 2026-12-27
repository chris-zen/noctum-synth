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
fn bodies_play_in_tune_at_every_sample_rate_with_saw() {
    check_tuning(ExciterEngine::Saw, 1.0);
}

#[test]
fn bodies_play_in_tune_at_every_sample_rate_with_noise() {
    check_tuning(ExciterEngine::Noise, 1.0);
}

#[test]
fn bodies_play_in_tune_at_every_sample_rate_with_mallet() {
    check_tuning(ExciterEngine::Mallet, 1.0);
}

/// Also with operators whose partials are not those of the note.
#[test]
fn bodies_play_in_tune_at_every_sample_rate_with_fm() {
    for shape in [0.0, 0.5, 1.0] {
        check_tuning(ExciterEngine::Fm, shape);
    }
}

/// From one end of the row of waves to the other.
#[test]
fn bodies_play_in_tune_at_every_sample_rate_with_wavetable() {
    for shape in [0.0, 0.5, 1.0] {
        check_tuning(ExciterEngine::Wavetable, shape);
    }
}

/// Also with partials that stretch away from the first one.
#[test]
fn bodies_play_in_tune_at_every_sample_rate_with_additive() {
    for shape in [0.0, 0.5, 1.0] {
        check_tuning(ExciterEngine::Additive, shape);
    }
}

fn check_tuning(exciter: ExciterEngine, shape: f32) {
    for sample_rate in SAMPLE_RATES {
        for body in ringing_bodies() {
            for structure in [0.0, 0.5, 1.0] {
                for note in [24, 36, 57, 81, 96, 108, 115, 120, 123, 125, 127] {
                    let mut patch = patch(exciter, body);
                    patch.exciter.shape = shape;
                    patch.body.structure = structure;
                    patch.body.damping = 0.1;
                    let mut engine = engine(sample_rate, &patch);
                    engine.note_on(note, 1.0);
                    let samples = render(&mut engine, 1.0);
                    let settled = &samples[(0.1 * sample_rate) as usize..];
                    let cents = cents_off(settled, midi_to_hz(note), sample_rate);
                    assert!(
                        cents.abs() <= 6.0,
                        "{exciter:?} {shape} {body:?} {structure} note {note} at {sample_rate} Hz: \
                         {cents} cents"
                    );
                }
            }
        }
    }
}

/// A tube with noise for breath sounds by itself, so its pitch is its own.
#[test]
fn a_blown_tube_speaks_in_tune_at_every_sample_rate() {
    for sample_rate in SAMPLE_RATES {
        for structure in [0.0, 0.5, 1.0] {
            for (brightness, damping) in [(0.2, 0.35), (0.6, 0.35), (1.0, 0.0), (0.6, 0.5)] {
                for note in [36, 48, 60, 72, 84, 96, 108, 120, 127] {
                    let mut patch = patch(ExciterEngine::Noise, BodyEngine::Tube);
                    patch.exciter.contour = 1.0;
                    patch.body.structure = structure;
                    patch.body.brightness = brightness;
                    patch.body.damping = damping;
                    let mut engine = engine(sample_rate, &patch);
                    engine.note_on(note, 1.0);
                    render(&mut engine, 0.5);
                    let samples = render(&mut engine, 1.5);
                    let cents = cents_off(&samples, midi_to_hz(note), sample_rate);
                    assert!(
                        cents.abs() <= 6.0,
                        "{structure} {brightness} {damping} note {note} at {sample_rate} Hz: \
                         {cents} cents"
                    );
                }
            }
        }
    }
}

/// The breath rings every partial of a tube and the reed makes more of them, by
/// chance and most in a high note, whose few partials all ring long. The note
/// must stay the one that is heard.
#[test]
fn a_blown_tube_does_not_jump_to_another_partial() {
    for (sample_rate, structure, brightness, damping, notes) in [
        (44_100.0, 0.0, 1.0, 0.6, [94, 97, 98, 102]),
        (48_000.0, 0.5, 1.0, 0.6, [96, 97, 99, 104]),
        (48_000.0, 0.5, 0.6, 0.1, [113, 116, 124, 127]),
        (48_000.0, 0.0, 1.0, 0.0, [111, 120, 122, 124]),
        (96_000.0, 0.5, 1.0, 0.0, [112, 118, 120, 124]),
    ] {
        for note in notes {
            let mut patch = patch(ExciterEngine::Noise, BodyEngine::Tube);
            patch.exciter.contour = 1.0;
            patch.body.structure = structure;
            patch.body.brightness = brightness;
            patch.body.damping = damping;
            patch.play.damper = 1.0;
            let mut engine = engine(sample_rate, &patch);
            for strike in 0..20 {
                engine.note_on(note, 1.0);
                render(&mut engine, 0.7);
                let samples = render(&mut engine, 0.3);
                engine.note_off(note);
                render(&mut engine, 0.5);
                let hertz = midi_to_hz(note);
                let own = band_level(&samples, hertz, sample_rate);
                // Those of a bore that is not straight lie elsewhere too, and
                // short stretches hear what is near.
                for step in 6..=24 {
                    let other = 0.25 * step as f32 * hertz;
                    if other > 0.45 * sample_rate {
                        break;
                    }
                    let level = band_level(&samples, other, sample_rate);
                    assert!(
                        level < own + 6.0,
                        "{structure} {brightness} {damping} note {note} at {sample_rate} Hz, \
                         strike {strike}: {level} dB at {other} Hz, {own} dB at the note"
                    );
                }
            }
        }
    }
}

/// The pitch wheel takes the lowest and the highest note further out.
#[test]
fn the_outermost_notes_bend_in_tune_at_every_sample_rate() {
    for sample_rate in SAMPLE_RATES {
        for body in ringing_bodies() {
            let notes = [(0, -1.0), (127, 1.0)];
            for (exciter, (note, bend)) in ExciterEngine::ALL
                .into_iter()
                .flat_map(|exciter| notes.map(|note| (exciter, note)))
            {
                for structure in [0.0, 1.0] {
                    let mut patch = patch(exciter, body);
                    patch.body.structure = structure;
                    patch.body.brightness = 1.0;
                    patch.body.damping = 0.0;
                    let mut engine = engine(sample_rate, &patch);
                    engine.pitch_bend(bend);
                    engine.note_on(note, 1.0);
                    let samples = render(&mut engine, 3.0);
                    let settled = &samples[(0.1 * sample_rate) as usize..];
                    let expected = midi_to_hz(note) * (bend / 6.0).exp2();
                    let cents = cents_off(settled, expected, sample_rate);
                    assert!(
                        cents.abs() <= 6.0,
                        "{exciter:?} {body:?} {structure} note {note} at {sample_rate} Hz: \
                         {cents} cents"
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
            match (random.next() * 9.0) as u32 {
                0..3 => engine.note_on(note, random.next()),
                3 => engine.note_off(note),
                4 => engine.handle_control(ControlMessage::AllNotesOff),
                5 => engine.handle_control(ControlMessage::SustainPedal {
                    pressed: random.next() < 0.3,
                }),
                6 => engine.pitch_bend(2.0 * random.next() - 1.0),
                _ => {
                    let count = ParamId::ALL.len() as f32;
                    let id = ParamId::ALL[(random.next() * count) as usize];
                    engine.set_param(id, random.next() * id.spec().max);
                }
            }
            loudest = loudest.max(peak(&render(&mut engine, 0.02 * random.next())));
        }
        assert!((0.1..=1.0).contains(&loudest), "{loudest}");
        engine.handle_control(ControlMessage::SustainPedal { pressed: false });
        engine.handle_control(ControlMessage::AllNotesOff);
        // However long the damper let the last body ring.
        engine.set_param(ParamId::PlayDamper, 1.0);
        render(&mut engine, 1.5);
        assert!(!engine.is_sounding());
    }
}

/// Every pair of engines, played for long with notes, bends and macros that jump
/// and with no time to settle.
#[test]
fn long_random_runs_do_not_blow_up_any_pair_of_engines() {
    let mut random = Random(7);
    for (exciter, body) in combinations() {
        for sample_rate in SAMPLE_RATES {
            random_run(exciter, body, sample_rate, 600, &mut random);
        }
    }
}

/// The only body that makes a sound by itself: almost two minutes with each
/// exciter at each rate.
#[test]
fn a_tube_does_not_blow_up_in_very_long_random_runs() {
    let mut random = Random(11);
    for exciter in ExciterEngine::ALL {
        for sample_rate in SAMPLE_RATES {
            random_run(exciter, BodyEngine::Tube, sample_rate, 4_000, &mut random);
        }
    }
}

#[test]
fn every_strike_of_the_shortest_burst_is_heard() {
    for ((exciter, body), note) in combinations()
        .filter(|(_, body)| *body != BodyEngine::Dry)
        .flat_map(|pair| [36, 60, 96].map(|note| (pair, note)))
    {
        // Sparse dust, a rough head.
        let mut patch = patch(exciter, body);
        patch.exciter.shape = 0.0;
        patch.exciter.contour = 0.0;
        patch.body.damping = 1.0;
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
            "{exciter:?} {body:?} note {note}: {weakest} of {loudest}"
        );
    }
}

#[test]
fn a_rough_mallet_is_about_as_loud_from_strike_to_strike() {
    for body in ringing_bodies() {
        for note in [36, 60, 84] {
            let mut patch = patch(ExciterEngine::Mallet, body);
            patch.exciter.colour = 0.7;
            patch.exciter.shape = 0.0;
            patch.exciter.contour = 0.0;
            patch.body.damping = 0.8;
            let mut engine = engine(SAMPLE_RATE, &patch);
            let levels: Vec<f32> = (0..50)
                .map(|_| {
                    engine.note_on(note, 1.0);
                    let strike = level(&render(&mut engine, 0.1));
                    engine.note_off(note);
                    render(&mut engine, 1.0);
                    strike
                })
                .collect();
            let loudest = levels.iter().copied().fold(f32::MIN, f32::max);
            let faintest = levels.iter().copied().fold(f32::MAX, f32::min);
            assert!(
                loudest - faintest < 9.0,
                "{body:?} note {note}: {faintest} to {loudest} dB"
            );
        }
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

/// From a pluck to a bow and from low to high, no note is lost and none sticks
/// out. `chimera_loudness` in `synth-tools` reports this in detail.
#[test]
fn engines_notes_and_contours_are_about_as_loud() {
    for (exciter, body) in combinations().filter(|(_, body)| *body != BodyEngine::Dry) {
        for contour in [0.0, 0.1, 0.5, 0.9, 1.0] {
            for note in [36, 60, 84] {
                let mut patch = patch(exciter, body);
                patch.exciter.contour = contour;
                let mut engine = engine(SAMPLE_RATE, &patch);
                engine.note_on(note, 0.8);
                let loudest = render(&mut engine, 1.0)
                    .chunks(4_800)
                    .map(|part| part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32)
                    .fold(0.0, f32::max);
                let level = 10.0 * loudest.log10();
                assert!(
                    (-26.0..=-10.0).contains(&level),
                    "{exciter:?} {body:?} contour {contour} note {note}: {level} dB"
                );
            }
        }
    }
}

/// A body with a short ring takes in more to be as loud, but not once its modes
/// are so wide that they sound together.
#[test]
fn damping_does_not_make_a_bowed_modal_body_louder() {
    for structure in [0.0, 0.4, 1.0] {
        for note in [24, 36, 48, 72] {
            let levels = [0.0, 0.25, 0.5, 0.75, 1.0].map(|damping| {
                let mut patch = patch(ExciterEngine::Saw, BodyEngine::Modal);
                patch.exciter.contour = 0.9;
                patch.body.structure = structure;
                patch.body.damping = damping;
                let mut engine = engine(SAMPLE_RATE, &patch);
                engine.note_on(note, 0.8);
                level(&render(&mut engine, 3.0)[72_000..])
            });
            let loudest = levels.iter().copied().fold(f32::MIN, f32::max);
            assert!(
                loudest < levels[0] + 4.0,
                "structure {structure} note {note}: {levels:?}"
            );
        }
    }
}

/// A damper takes sound away, while the exciter still ends.
#[test]
fn a_choked_note_is_never_louder_than_the_held_one_and_ends_soon() {
    for exciter in ExciterEngine::ALL {
        for body in ringing_bodies() {
            for contour in [0.65, 1.0] {
                for (note, damping) in [(24, 0.0), (36, 0.35), (60, 0.0)] {
                    let mut patch = patch(exciter, body);
                    patch.exciter.contour = contour;
                    patch.body.damping = damping;
                    patch.play.damper = 1.0;
                    let mut engine = engine(SAMPLE_RATE, &patch);
                    engine.note_on(note, 0.8);
                    let held = level(&render(&mut engine, 3.0)[120_000..]);
                    engine.note_off(note);
                    let released = render(&mut engine, 0.4);
                    // As long as the lowest note takes for two periods.
                    let loudest = released.chunks(2_936).map(level).fold(f32::MIN, f32::max);
                    let later = level(&released[2_400..4_800]);
                    let name = format!("{exciter:?} {body:?} contour {contour} note {note}");
                    assert!(loudest < held + 0.5, "{name}: {loudest} after {held} dB");
                    // The exciter alone falls by 12 dB.
                    assert!(later < held - 15.0, "{name}: {later} after {held} dB");
                }
            }
        }
    }
}

/// A dull bowed note stays dull when it is choked.
#[test]
fn a_damper_does_not_click() {
    for (exciter, body) in combinations().filter(|(_, body)| *body != BodyEngine::Dry) {
        for note in [24, 36, 48] {
            let mut patch = patch(exciter, body);
            patch.exciter.colour = 0.0;
            patch.exciter.contour = 1.0;
            patch.play.damper = 1.0;
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(note, 1.0);
            let mut samples = render(&mut engine, 2.0);
            let held = roughness(&samples[48_000..]);
            engine.note_off(note);
            samples.extend(render(&mut engine, 0.2));
            let released = roughness(&samples[95_998..]);
            // A ring that starts to shorten bends the wave. On a low string it
            // does by up to 1.5% of the peak, with the key let go at the worst
            // point of the wave.
            let limit = 1.5 * held + 0.015 * peak(&samples);
            assert!(
                released < limit,
                "{exciter:?} {body:?} note {note}: {released} after {held}"
            );
        }
    }
}

/// Every quarter of the two macros that shape a body is heard, also after a
/// strike. `chimera_loudness` in `synth-tools` reports this in detail.
#[test]
fn structure_and_brightness_change_a_struck_note_all_along() {
    for exciter in [ExciterEngine::Mallet, ExciterEngine::Noise] {
        for body in ringing_bodies() {
            for id in [ParamId::BodyStructure, ParamId::BodyBrightness] {
                let notes = [0.0, 0.25, 0.5, 0.75, 1.0].map(|value| {
                    let mut patch = patch(exciter, body);
                    patch.set_param(id, value);
                    let mut engine = engine(SAMPLE_RATE, &patch);
                    engine.note_on(48, 0.8);
                    render(&mut engine, 0.25)
                });
                for (quarter, pair) in notes.windows(2).enumerate() {
                    let difference: Vec<f32> =
                        pair[0].iter().zip(&pair[1]).map(|(a, b)| a - b).collect();
                    let change = level(&difference) - level(&pair[0]).max(level(&pair[1]));
                    assert!(
                        change > -25.0,
                        "{exciter:?} {body:?} {id:?} quarter {quarter}: {change} dB"
                    );
                }
            }
        }
    }
}

/// A saw has no partial at the second mode of a bar, but its scrape reaches it.
#[test]
fn a_bowed_bar_sounds_its_own_modes() {
    let mut patch = patch(ExciterEngine::Saw, BodyEngine::Modal);
    patch.exciter.contour = 1.0;
    // The second of the four objects.
    patch.body.structure = 1.0 / 3.0;
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(60, 1.0);
    let samples = &render(&mut engine, 3.0)[48_000..];
    let decibels = |ratio: f32| {
        let step = std::f32::consts::TAU * midi_to_hz(60) * ratio / SAMPLE_RATE;
        let (mut real, mut imaginary) = (0.0_f64, 0.0_f64);
        for (index, sample) in samples.iter().enumerate() {
            let (sin, cos) = (f64::from(step) * index as f64).sin_cos();
            real += f64::from(*sample) * cos;
            imaginary += f64::from(*sample) * sin;
        }
        20.0 * (real.hypot(imaginary) / samples.len() as f64).log10()
    };
    let second = decibels(2.757) - decibels(1.0);
    assert!(second > -45.0, "{second} dB");
}

/// A jump of a control, in the middle of a steady sound, must not step the
/// waveform by more than the sound itself moves.
#[test]
fn jumps_of_the_controls_do_not_click() {
    for (exciter, body) in combinations() {
        // Single blows with silence between them are not a steady sound to
        // compare with; `synth-core` checks that the mallet itself does not
        // step.
        if exciter == ExciterEngine::Mallet && body == BodyEngine::Dry {
            continue;
        }
        for id in ParamId::ALL {
            // These do nothing to a held note.
            if id.spec().group == ParamId::PlayGlide.spec().group {
                continue;
            }
            // Every mode sweeps to its new frequency, some by several octaves,
            // so the sound itself gets rough.
            if body == BodyEngine::Modal && id == ParamId::BodyStructure {
                continue;
            }
            // So does the second resonance of the filter.
            let sweeps = body == BodyEngine::Filter && id == ParamId::BodyStructure;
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
                if sweeps {
                    let name = || format!("{exciter:?} {body:?} {id:?} to {to}");
                    assert_no_spike(&samples[47_000..], SAMPLE_RATE, name);
                    continue;
                }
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

/// From any exciter to any other under a held note, and back to silence.
#[test]
fn any_change_of_exciter_does_not_click() {
    for (from, body) in combinations() {
        for to in ExciterEngine::ALL {
            let mut patch = patch(from, body);
            patch.exciter.colour = 0.0;
            patch.exciter.contour = 1.0;
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(45, 1.0);
            let mut samples = render(&mut engine, 1.0);
            let before = roughness(&samples[24_000..]);
            engine.set_param(
                ParamId::ExciterEngine,
                ExciterEngine::ALL.iter().position(|e| *e == to).unwrap() as f32,
            );
            samples.extend(render(&mut engine, 0.05));
            let change = roughness(&samples[47_998..]);
            let after = roughness(&render(&mut engine, 1.0)[24_000..]);
            let limit = 1.5 * before.max(after) + 0.01 * peak(&samples);
            assert!(
                change <= limit,
                "{from:?} to {to:?} into {body:?}: {change} between {before} and {after}"
            );
            engine.note_off(45);
            engine.set_param(ParamId::PlayDamper, 1.0);
            render(&mut engine, 1.5);
            assert!(!engine.is_sounding(), "{from:?} to {to:?} into {body:?}");
        }
    }
}

/// The same for the bodies, on a low note, whose wave fills their memory.
#[test]
fn any_change_of_body_does_not_click() {
    for (exciter, from) in combinations().filter(|(exciter, _)| is_periodic(*exciter)) {
        for (index, to) in BodyEngine::ALL.into_iter().enumerate() {
            // Single blows with silence between them are not a steady sound.
            if exciter == ExciterEngine::Mallet {
                continue;
            }
            let mut patch = patch(exciter, from);
            patch.exciter.colour = 0.0;
            patch.exciter.contour = 1.0;
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(24, 1.0);
            let mut samples = render(&mut engine, 1.0);
            let before = roughness(&samples[24_000..]);
            engine.set_param(ParamId::BodyEngine, index as f32);
            samples.extend(render(&mut engine, 0.05));
            let change = roughness(&samples[47_998..]);
            let after = roughness(&render(&mut engine, 1.0)[24_000..]);
            let limit = 1.5 * before.max(after) + 0.01 * peak(&samples);
            assert!(
                change <= limit,
                "{exciter:?} into {from:?} to {to:?}: {change} between {before} and {after}"
            );
            engine.note_off(24);
            engine.set_param(ParamId::PlayDamper, 1.0);
            render(&mut engine, 1.5);
            assert!(!engine.is_sounding(), "{exciter:?} into {from:?} to {to:?}");
        }
    }
}

/// The bend takes the note, and in the comb also the second one, through the
/// lengths at which a body changes how it is built.
#[test]
fn a_high_note_bends_without_a_click() {
    for body in [BodyEngine::Comb, BodyEngine::Tube] {
        for sample_rate in SAMPLE_RATES {
            for structure in [0.0, 0.5, 0.75, 1.0] {
                for note in (90..=122).step_by(4) {
                    let mut patch = patch(ExciterEngine::Mallet, body);
                    patch.exciter.colour = 0.5;
                    patch.body.structure = structure;
                    patch.body.damping = 0.0;
                    let mut engine = engine(sample_rate, &patch);
                    engine.pitch_bend(-1.0);
                    engine.note_on(note, 1.0);
                    render(&mut engine, 0.3);
                    let mut samples = Vec::new();
                    for step in 0..500 {
                        engine.pitch_bend(step as f32 / 250.0 - 1.0);
                        samples.extend(render(&mut engine, 0.001));
                    }
                    assert_no_spike(&samples, sample_rate, || {
                        format!("{body:?} {structure} note {note} at {sample_rate} Hz")
                    });
                }
            }
        }
    }
}

/// A mallet rolls while the key is held, also one that takes over a held note,
/// and stops with it.
#[test]
fn a_mallet_rolls_while_its_key_is_held() {
    let mut patch = patch(ExciterEngine::Noise, BodyEngine::Dry);
    patch.exciter.contour = 1.0;
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(60, 1.0);
    render(&mut engine, 0.5);
    let mallet = ExciterEngine::ALL
        .iter()
        .position(|e| *e == ExciterEngine::Mallet)
        .unwrap();
    engine.set_param(ParamId::ExciterEngine, mallet as f32);
    render(&mut engine, 0.5);
    for _ in 0..8 {
        assert!(peak(&render(&mut engine, 0.25)) > 0.001);
    }
    engine.note_off(60);
    render(&mut engine, 0.5);
    assert!(!engine.is_sounding());
}

/// A bowed note, on which another starts or to which the keys fall back.
#[test]
fn a_new_note_does_not_click_on_a_held_one() {
    for (exciter, body) in combinations().filter(|(exciter, _)| is_periodic(*exciter)) {
        for (first, second) in [(45, 45), (45, 52), (57, 40)] {
            let mut patch = patch(exciter, body);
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
            // A wave with a steep part steps far by itself, and further the
            // higher the note.
            let own = steepest(&samples[24_000..48_000]).max(steepest(&samples[72_000..96_000]));
            let limit = (0.1 * largest).max(1.2 * own);
            for (name, change) in [("strike", 48_000), ("fallback", 96_000)] {
                let step = steepest(&samples[change - 1..change + 1_000]);
                assert!(
                    step < limit,
                    "{exciter:?} {body:?} {first} {second} {name}: {step} of {largest}"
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
fn legato_keys_change_the_pitch_without_a_strike() {
    for legato in [false, true] {
        let mut patch = patch(ExciterEngine::Noise, BodyEngine::String);
        patch.play.legato = legato;
        // By the second key the note has nearly died away.
        patch.body.damping = 0.6;
        let mut engine = engine(SAMPLE_RATE, &patch);
        engine.note_on(48, 1.0);
        let first = peak(&render(&mut engine, 0.8)[..4_800]);
        engine.note_on(55, 1.0);
        let second = peak(&render(&mut engine, 0.1));
        assert_eq!(second < 0.3 * first, legato, "{second} of {first}");
    }
}

#[test]
fn the_pitch_glides_and_bends() {
    let mut patch = patch(ExciterEngine::Saw, BodyEngine::String);
    patch.exciter.contour = 1.0;
    // 0.5 seconds.
    patch.play.glide = 0.5;
    let mut engine = engine(SAMPLE_RATE, &patch);
    let check = |engine: &mut TestEngine, note: f32, name: &str| {
        let expected = 440.0 * ((note - 69.0) / 12.0).exp2();
        let cents = cents_off(&render(engine, 0.5), expected, SAMPLE_RATE);
        assert!(cents.abs() < 6.0, "{name}: {cents} cents");
    };
    engine.note_on(48, 1.0);
    render(&mut engine, 0.3);
    check(&mut engine, 48.0, "first key");
    engine.note_on(60, 1.0);
    // Halfway there after half the time.
    render(&mut engine, 0.23);
    let half = cents_off(&render(&mut engine, 0.04), midi_to_hz(54), SAMPLE_RATE);
    assert!(half.abs() < 90.0, "{half} cents");
    render(&mut engine, 0.6);
    check(&mut engine, 60.0, "after the glide");
    engine.handle_control(ControlMessage::PitchBend { value: 1.0 });
    render(&mut engine, 0.4);
    check(&mut engine, 62.0, "bent up");
    engine.handle_control(ControlMessage::PitchBend { value: -0.5 });
    render(&mut engine, 0.4);
    check(&mut engine, 59.0, "bent down");
    engine.handle_control(ControlMessage::PitchBend { value: 0.0 });
    render(&mut engine, 0.4);
    check(&mut engine, 60.0, "at rest");
}

/// A key that comes while a released note still sounds takes it from its own
/// pitch, whatever key was pressed last.
#[test]
fn a_glide_starts_at_the_pitch_that_sounds() {
    let mut patch = patch(ExciterEngine::Saw, BodyEngine::Dry);
    patch.exciter.contour = 1.0;
    // 0.98 seconds.
    patch.play.glide = 0.7;
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(48, 1.0);
    render(&mut engine, 0.3);
    engine.note_on(72, 1.0);
    engine.note_off(72);
    render(&mut engine, 1.2);
    engine.note_off(48);
    render(&mut engine, 0.02);
    assert!(engine.is_sounding());
    engine.note_on(50, 1.0);
    let pitch = average_hz(&render(&mut engine, 0.1), SAMPLE_RATE);
    assert!(
        (0.9..1.15).contains(&(pitch / midi_to_hz(48))),
        "{pitch} Hz"
    );
}

/// After a silence there is no such pitch, and it starts at the last key.
#[test]
fn a_glide_after_silence_starts_at_the_last_key() {
    let mut patch = patch(ExciterEngine::Saw, BodyEngine::Dry);
    patch.exciter.contour = 1.0;
    patch.play.glide = 0.7;
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(48, 1.0);
    engine.note_off(48);
    render(&mut engine, 2.0);
    assert!(!engine.is_sounding());
    engine.note_on(60, 1.0);
    let pitch = average_hz(&render(&mut engine, 0.1), SAMPLE_RATE);
    assert!(
        (0.9..1.15).contains(&(pitch / midi_to_hz(48))),
        "{pitch} Hz"
    );
}

#[test]
fn a_released_key_leaves_a_glide_alone() {
    for legato in [false, true] {
        let [kept, released] = [false, true].map(|releases| {
            let mut patch = patch(ExciterEngine::Saw, BodyEngine::Dry);
            patch.exciter.contour = 1.0;
            // 0.5 seconds.
            patch.play.glide = 0.5;
            patch.play.legato = legato;
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(48, 1.0);
            render(&mut engine, 0.2);
            engine.note_on(60, 1.0);
            let mut samples = render(&mut engine, 0.4);
            if releases {
                engine.note_off(48);
            }
            samples.extend(render(&mut engine, 0.4));
            samples
        });
        assert_eq!(kept, released, "legato {legato}");
    }
}

/// A bowed note under the wheel, a glide, and the damper on release.
#[test]
fn playing_controls_do_not_click() {
    for (exciter, body) in combinations().filter(|(exciter, _)| is_periodic(*exciter)) {
        let mut patch = patch(exciter, body);
        patch.exciter.colour = 0.0;
        patch.exciter.contour = 1.0;
        patch.play.glide = 0.3;
        patch.play.legato = true;
        patch.play.damper = 1.0;
        let mut engine = engine(SAMPLE_RATE, &patch);
        engine.note_on(45, 1.0);
        let steady = render(&mut engine, 1.0);
        let largest = peak(&steady[24_000..]);
        let mut samples = steady[47_999..].to_vec();
        engine.pitch_bend(1.0);
        samples.extend(render(&mut engine, 0.2));
        engine.pitch_bend(-1.0);
        samples.extend(render(&mut engine, 0.2));
        engine.note_on(57, 1.0);
        samples.extend(render(&mut engine, 0.3));
        engine.note_off(57);
        engine.note_off(45);
        samples.extend(render(&mut engine, 0.3));
        let change = steepest(&samples);
        // A wave with a steep part steps far by itself, up to twice as far at
        // the highest pitch of these.
        let own = steepest(&steady[24_000..]);
        assert!(
            change < (0.1 * largest).max(2.0 * own),
            "{exciter:?} {body:?}: {change} of {largest}"
        );
    }
}

#[test]
fn a_released_body_rings_as_long_as_the_damper_lets_it() {
    for body in ringing_bodies() {
        let mut levels = [0.0, 0.62, 1.0].map(|damper| {
            let mut patch = patch(ExciterEngine::Noise, body);
            patch.play.damper = damper;
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(48, 1.0);
            let held = peak(&render(&mut engine, 0.1));
            engine.note_off(48);
            render(&mut engine, 0.2);
            peak(&render(&mut engine, 0.05)) / held
        });
        assert!(levels.is_sorted_by(|a, b| *a > 3.0 * b), "{levels:?}");
        levels.reverse();
        assert!(levels[0] < 1e-3, "{levels:?}");
    }
}

#[test]
fn a_harder_key_is_louder_and_brighter() {
    for (exciter, body) in combinations() {
        let [soft, hard] = [0.3, 1.0].map(|velocity| {
            let mut patch = patch(exciter, body);
            if exciter == ExciterEngine::Saw {
                patch.exciter.shape = 0.0;
            }
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(48, velocity);
            let samples = render(&mut engine, 0.3);
            (peak(&samples), brightness(&samples))
        });
        assert!(hard.0 > 1.5 * soft.0, "{exciter:?} {body:?} level");
        assert!(hard.1 > soft.1, "{exciter:?} {body:?} brightness");
    }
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

/// Noise steps from sample to sample by itself, so where a test looks at single
/// steps, those of a click cannot be told from its own.
fn is_periodic(exciter: ExciterEngine) -> bool {
    exciter != ExciterEngine::Noise
}

/// Notes, bends and macros by chance, for 25 ms per step on average.
fn random_run(
    exciter: ExciterEngine,
    body: BodyEngine,
    sample_rate: f32,
    steps: usize,
    random: &mut Random,
) {
    let mut patch = patch(exciter, body);
    // The longest ring there is, held or released.
    patch.body.damping = 0.0;
    patch.play.damper = 0.0;
    let mut engine = engine(sample_rate, &patch);
    for step in 0..steps {
        let name = || format!("{exciter:?} {body:?} at {sample_rate} Hz, step {step}");
        let note = (random.next() * 128.0) as u8;
        match (random.next() * 8.0) as u32 {
            0..3 => engine.note_on(note, random.next()),
            3 => engine.handle_control(ControlMessage::AllNotesOff),
            4 => engine.pitch_bend(2.0 * random.next() - 1.0),
            _ => {
                let id = MACROS[(random.next() * MACROS.len() as f32) as usize];
                // Often at an end, where the most happens.
                engine.set_param(id, (2.0 * random.next() - 0.5).clamp(0.0, 1.0));
            }
        }
        let samples = render(&mut engine, 0.05 * random.next());
        assert!(
            samples.iter().all(|sample| sample.is_finite()),
            "{}",
            name()
        );
        assert!(peak(&samples) <= 1.0, "{}: {}", name(), peak(&samples));
    }
    engine.handle_control(ControlMessage::AllNotesOff);
    engine.set_param(ParamId::PlayDamper, 1.0);
    render(&mut engine, 2.0);
    assert!(!engine.is_sounding(), "{exciter:?} {body:?} still sounds");
}

fn combinations() -> impl Iterator<Item = (ExciterEngine, BodyEngine)> {
    ExciterEngine::ALL
        .into_iter()
        .flat_map(|exciter| BodyEngine::ALL.into_iter().map(move |body| (exciter, body)))
}

/// The bodies that have a pitch of their own.
fn ringing_bodies() -> impl Iterator<Item = BodyEngine> {
    BodyEngine::ALL
        .into_iter()
        .filter(|body| *body != BodyEngine::Dry)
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

/// Mean power in dB.
fn level(samples: &[f32]) -> f32 {
    let power: f32 = samples.iter().map(|sample| sample * sample).sum();
    10.0 * (power / samples.len() as f32).max(1e-12).log10()
}

/// Power in dB around `hertz`, within about an eighth of it.
fn band_level(samples: &[f32], hertz: f32, sample_rate: f32) -> f32 {
    let length = (8.0 * sample_rate / hertz) as usize;
    let step = std::f32::consts::TAU * hertz / sample_rate;
    let window = std::f32::consts::TAU / length as f32;
    let stretches = samples.chunks_exact(length);
    let count = stretches.len() as f32;
    let power: f32 = stretches
        .map(|stretch| {
            let (mut real, mut imaginary) = (0.0, 0.0);
            for (index, sample) in stretch.iter().enumerate() {
                let index = index as f32;
                let level = sample * (1.0 - (window * index).cos());
                let (sin, cos) = (step * index).sin_cos();
                real += level * cos;
                imaginary += level * sin;
            }
            (real * real + imaginary * imaginary) / (length * length) as f32
        })
        .sum();
    10.0 * (power / count).max(1e-12).log10()
}

/// Frequency of a wave that rises through zero once per period.
fn average_hz(samples: &[f32], sample_rate: f32) -> f32 {
    let periods = samples
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count();
    periods as f32 * sample_rate / samples.len() as f32
}

/// Largest step from one sample to the next.
fn steepest(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

/// Largest second difference: small for a smooth wave, large at a step.
fn roughness(samples: &[f32]) -> f32 {
    samples
        .windows(3)
        .map(|s| (s[0] - 2.0 * s[1] + s[2]).abs())
        .fold(0.0, f32::max)
}

/// Fails if a stretch of 2 ms is much rougher than those a little before and after
/// it, as a click is and a sweep is not.
fn assert_no_spike(samples: &[f32], sample_rate: f32, name: impl Fn() -> String) {
    let largest = peak(samples);
    let stretch = (0.002 * sample_rate) as usize;
    let parts: Vec<f32> = samples.chunks_exact(stretch).map(roughness).collect();
    for around in parts.windows(7) {
        let steady = [0, 1, 5, 6].map(|index| around[index]);
        let steady = steady.into_iter().fold(0.0, f32::max);
        assert!(
            around[3] < 2.0 * steady + 0.02 * largest,
            "{}: {} next to {steady}",
            name(),
            around[3]
        );
    }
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

/// The power of the steps over that of the wave: it grows with its mean
/// frequency.
fn brightness(samples: &[f32]) -> f32 {
    let steps: f32 = samples
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).powi(2))
        .sum();
    steps / samples.iter().map(|sample| sample * sample).sum::<f32>()
}

/// Numbers from 0 to 1, the same in every run.
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
}
