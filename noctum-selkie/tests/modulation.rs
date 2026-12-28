//! Modulation from outside: every route is heard, does what its source says,
//! and neither clicks nor blows up.

mod common;

use noctum_core::{
    ControlMessage,
    control::{LayerTarget, ModDestinationIndex, ModSourceIndex, ModulationRoute},
    tuning::midi_to_hz,
};
use noctum_selkie::{
    ExciterEngine, LfoWaveform, MOD_SLOT_PARAMS, ModDestination, ModSlot, ModSource, ParamId,
    Patch, ResonatorEngine,
};

use crate::common::{
    Random, TestEngine, assert_no_spike, average_hz, cents_off, combinations, engine, patch, peak,
    render, roughness, steepest,
};

const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];
const SAMPLE_RATE: f32 = 48_000.0;
/// The sources that a route can take.
const SOURCES: [ModSource; 5] = [
    ModSource::Lfo,
    ModSource::Envelope,
    ModSource::Velocity,
    ModSource::ModWheel,
    ModSource::Aftertouch,
];
/// The sources that stand still at 1 for a note struck as hard as can be.
const STANDING: [ModSource; 3] = [
    ModSource::Velocity,
    ModSource::ModWheel,
    ModSource::Aftertouch,
];
/// The amount that takes the pitch up an octave: 24 semitones times its cube.
const OCTAVE: f32 = 0.793_700_5;

#[test]
fn every_route_is_heard() {
    for source in SOURCES {
        for destination in ModDestination::ALL {
            for amount in [0.7, -0.7] {
                let plain = heard(&base(), destination);
                let moved = heard(&routed(&base(), source, destination, amount), destination);
                let difference = plain
                    .iter()
                    .zip(&moved)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                assert!(
                    difference > 0.02 * peak(&plain),
                    "{source:?} to {destination:?} by {amount}: {difference}"
                );
                assert!(peak(&moved) <= 1.0);
            }
        }
    }
}

/// A source that stands still at 1 adds its amount to the knob, for every engine.
#[test]
fn a_standing_source_does_what_the_knob_does() {
    let knobs = [
        (ModDestination::ExciterColour, ParamId::ExciterColour),
        (ModDestination::ExciterShape, ParamId::ExciterShape),
        (ModDestination::ExciterContour, ParamId::ExciterContour),
        (
            ModDestination::ResonatorStructure,
            ParamId::ResonatorStructure,
        ),
        (
            ModDestination::ResonatorBrightness,
            ParamId::ResonatorBrightness,
        ),
        (ModDestination::ResonatorDamping, ParamId::ResonatorDamping),
        (ModDestination::Level, ParamId::ResonatorLevel),
    ];
    for (exciter, resonator) in combinations() {
        for (index, (destination, id)) in knobs.into_iter().enumerate() {
            let source = STANDING[index % STANDING.len()];
            // The level can only go down from the top.
            let amount = if destination == ModDestination::Level {
                -0.3
            } else {
                0.3
            };
            let mut base = base();
            base.exciter.engine = exciter;
            base.resonator.engine = resonator;
            let mut turned = base;
            turned.set_param(id, base.param(id) + amount * knob_way(destination));
            let route = routed(&base, source, destination, amount);
            let [by_route, by_knob] = [route, turned].map(|patch| {
                let mut engine = engine(SAMPLE_RATE, &patch);
                full_controllers(&mut engine);
                engine.note_on(45, 1.0);
                render(&mut engine, 0.3)
            });
            let difference = by_route
                .iter()
                .zip(&by_knob)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(
                difference <= 0.01 * peak(&by_knob),
                "{exciter:?} {resonator:?} {source:?} to {destination:?}: {difference} of {}",
                peak(&by_knob)
            );
        }
    }
}

#[test]
fn every_source_takes_the_pitch_up_an_octave() {
    for sample_rate in SAMPLE_RATES {
        for source in SOURCES {
            let mut patch = routed(&base(), source, ModDestination::Pitch, OCTAVE);
            // At their tops for as long as the note lasts.
            patch.lfo.wave = LfoWaveform::Square;
            patch.lfo.rate = 0.0;
            patch.envelope.sustain = 1.0;
            let mut engine = engine(sample_rate, &patch);
            full_controllers(&mut engine);
            engine.note_on(57, 1.0);
            let samples = render(&mut engine, 1.0);
            let settled = &samples[(0.1 * sample_rate) as usize..];
            let cents = cents_off(settled, midi_to_hz(69), sample_rate);
            assert!(cents.abs() <= 6.0, "{source:?} at {sample_rate}: {cents}");
        }
    }
}

#[test]
fn the_envelope_drops_the_pitch_and_the_lfo_swings_it() {
    // A sine by itself, whose rising zeros count its periods.
    let mut sine = patch(ExciterEngine::Fm, ResonatorEngine::Dry);
    sine.exciter.colour = 0.0;
    sine.exciter.contour = 1.0;

    let mut drop = routed(&sine, ModSource::Envelope, ModDestination::Pitch, OCTAVE);
    drop.envelope.decay = 0.7;
    let mut engine_of_drop = engine(SAMPLE_RATE, &drop);
    engine_of_drop.note_on(69, 1.0);
    let samples = render(&mut engine_of_drop, 2.0);
    let [early, middle, late] = [960..3_360, 9_600..14_400, 72_000..96_000]
        .map(|stretch| average_hz(&samples[stretch], SAMPLE_RATE));
    assert!(early > 700.0 && early > middle && middle > 1.05 * late);
    assert!((late - 440.0).abs() < 3.0, "{late}");

    let mut swing = routed(&sine, ModSource::Lfo, ModDestination::Pitch, OCTAVE);
    swing.lfo.wave = LfoWaveform::Square;
    // A second each way.
    swing.lfo.rate = 0.36;
    let mut engine_of_swing = engine(SAMPLE_RATE, &swing);
    engine_of_swing.note_on(69, 1.0);
    let seconds = 0.5 / noctum_selkie::lfo_rate_hz(swing.lfo.rate);
    for expected in [880.0, 440.0, 880.0, 440.0] {
        let samples = render(&mut engine_of_swing, seconds);
        let hertz = average_hz(&samples[4_800..], SAMPLE_RATE);
        assert!(
            (hertz / expected - 1.0).abs() < 0.01,
            "{hertz}, not {expected}"
        );
    }
}

/// So old patches sound the same, whatever the wheel does.
#[test]
fn without_a_route_the_wheel_and_pressure_change_nothing() {
    for (exciter, resonator) in combinations() {
        let patch = patch(exciter, resonator);
        let play = |controllers: bool| {
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.note_on(45, 0.6);
            let mut samples = render(&mut engine, 0.1);
            if controllers {
                full_controllers(&mut engine);
            }
            samples.extend(render(&mut engine, 0.2));
            samples
        };
        assert_eq!(play(false), play(true), "{exciter:?} {resonator:?}");
    }
}

/// The wheel and the pressure move in steps, routes are turned on and off under
/// a held note, and amounts jump.
#[test]
fn moving_a_controller_or_a_route_does_not_click() {
    let exciters = [
        ExciterEngine::Saw,
        ExciterEngine::Fm,
        ExciterEngine::Additive,
    ];
    for (exciter, resonator) in combinations().filter(|(exciter, _)| exciters.contains(exciter)) {
        for destination in ModDestination::ALL {
            // Every mode sweeps to its new frequency, some by several octaves,
            // so the sound itself gets rough, as it does for the knob.
            if resonator == ResonatorEngine::Modal
                && destination == ModDestination::ResonatorStructure
            {
                continue;
            }
            // So does the second resonance of the filter.
            let sweeps = resonator == ResonatorEngine::Filter
                && destination == ModDestination::ResonatorStructure;
            let mut patch = patch(exciter, resonator);
            patch.exciter.colour = 0.0;
            patch.exciter.shape = 0.0;
            patch.exciter.contour = 1.0;
            patch.resonator.level = 0.8;
            let patch = routed(&patch, ModSource::ModWheel, destination, 0.0);
            let amount = MOD_SLOT_PARAMS[0][2];
            // Towards where there is room: these knobs stand at 0.
            let amount_to = match destination {
                ModDestination::ExciterColour
                | ModDestination::ExciterShape
                | ModDestination::ResonatorStructure => 1.0,
                ModDestination::Pitch => 0.4,
                _ => -0.5,
            };
            let mut engine = engine(SAMPLE_RATE, &patch);
            engine.mod_wheel(1.0);
            engine.note_on(45, 1.0);
            render(&mut engine, 1.0);
            let steps: [&dyn Fn(&mut TestEngine); 5] = [
                &|engine| engine.set_param(amount, amount_to),
                &|engine| engine.set_param(amount, 0.0),
                &|engine| engine.set_param(MOD_SLOT_PARAMS[0][0], 0.0),
                &|engine| {
                    engine.set_param(MOD_SLOT_PARAMS[0][0], 4.0);
                    engine.set_param(amount, amount_to);
                },
                &|engine| engine.mod_wheel(0.0),
            ];
            for (step, change) in steps.into_iter().enumerate() {
                let mut samples = render(&mut engine, 0.4);
                let before = roughness(&samples[14_000..]);
                let steady = steepest(&samples[14_000..]);
                let start = samples.len() - 2;
                change(&mut engine);
                samples.extend(render(&mut engine, 0.05));
                let name = || format!("{exciter:?} {resonator:?} {destination:?} step {step}");
                if sweeps {
                    assert_no_spike(&samples[start - 960..], SAMPLE_RATE, name);
                    continue;
                }
                // Another pitch wraps at another place, so only the size of
                // its steps tells.
                if destination == ModDestination::Pitch {
                    let change = steepest(&samples[start..]);
                    let own = steady.max(steepest(&render(&mut engine, 0.4)));
                    assert!(change < 2.0 * own, "{}: {change} of {own}", name());
                    continue;
                }
                let during = roughness(&samples[start..]);
                let after = roughness(&render(&mut engine, 0.4)[14_000..]);
                let limit = 1.5 * before.max(after) + 0.01 * peak(&samples);
                assert!(
                    during <= limit,
                    "{}: {during} between {before} and {after}",
                    name()
                );
            }
        }
    }
}

/// Every destination moved at once, by every source, under notes, bends and
/// controllers by chance.
#[test]
fn long_random_runs_with_every_destination_moving_do_not_blow_up() {
    let mut random = Random(5);
    for (run, (exciter, resonator)) in combinations().enumerate() {
        let sample_rate = SAMPLE_RATES[run % SAMPLE_RATES.len()];
        random_run(exciter, resonator, sample_rate, 250, &mut random);
    }
}

/// The pitch goes no further than the wheel takes the outermost notes, whose
/// delay memory there is.
#[test]
fn the_pitch_of_the_outermost_notes_stays_within_the_delay_memory() {
    for sample_rate in SAMPLE_RATES {
        for (exciter, resonator) in combinations() {
            for (note, bend, amount) in [(0, -1.0, -1.0), (127, 1.0, 1.0), (0, 0.0, 1.0)] {
                let base = patch(exciter, resonator);
                let patch = routed(&base, ModSource::Velocity, ModDestination::Pitch, amount);
                let mut engine = engine(sample_rate, &patch);
                engine.pitch_bend(bend);
                engine.note_on(note, 1.0);
                let samples = render(&mut engine, 0.3);
                assert!(peak(&samples) <= 1.0, "{exciter:?} {resonator:?} {note}");
            }
        }
    }
}

#[test]
fn messages_set_routes_by_number_and_bad_ones_are_ignored() {
    let mut engine = engine(SAMPLE_RATE, &Patch::default());
    let target = LayerTarget::Edit;
    let route = |enabled, source, destination, amount| ModulationRoute {
        enabled,
        source: ModSourceIndex(source),
        destination: ModDestinationIndex(destination),
        amount,
    };
    let set = |slot, route| ControlMessage::SetModulation {
        target,
        slot,
        route,
    };
    engine.handle_control(set(2, route(true, 4, 6, 3.0)));
    let mut expected = Patch::default();
    expected.modulation[2] = ModSlot {
        enabled: true,
        source: ModSource::ModWheel,
        destination: ModDestination::Pitch,
        amount: 1.0,
    };
    assert_eq!(engine.patch(), &expected);

    for ignored in [
        set(8, route(true, 1, 1, 0.5)),
        set(2, route(true, 8, 1, 0.5)),
        set(2, route(true, 1, 8, 0.5)),
        set(2, route(true, 1, 1, f32::NAN)),
        ControlMessage::SetModulationSource {
            target,
            slot: 2,
            source: ModSourceIndex(8),
        },
        ControlMessage::SetModulationDestination {
            target,
            slot: 2,
            destination: ModDestinationIndex(8),
        },
        ControlMessage::SetModulationAmount {
            target,
            slot: 9,
            amount: 0.5,
        },
        ControlMessage::ModWheel { value: f32::NAN },
    ] {
        engine.handle_control(ignored);
        assert_eq!(engine.patch(), &expected, "{ignored:?}");
    }

    engine.handle_control(ControlMessage::SetModulationSource {
        target,
        slot: 0,
        source: ModSourceIndex(1),
    });
    engine.handle_control(ControlMessage::SetModulationDestination {
        target,
        slot: 0,
        destination: ModDestinationIndex(3),
    });
    engine.handle_control(ControlMessage::SetModulationAmount {
        target,
        slot: 0,
        amount: -0.5,
    });
    engine.handle_control(set(2, route(false, 4, 6, 1.0)));
    expected.modulation[0] = ModSlot {
        enabled: true,
        source: ModSource::Lfo,
        destination: ModDestination::ResonatorStructure,
        amount: -0.5,
    };
    expected.modulation[2] = ModSlot {
        enabled: false,
        source: ModSource::ALL[4],
        destination: ModDestination::ALL[6],
        amount: 1.0,
    };
    assert_eq!(engine.patch(), &expected);
}

/// The messages of the wheel and of aftertouch reach their sources.
#[test]
fn the_wheel_and_pressure_messages_move_their_sources() {
    for (source, message) in [
        (ModSource::ModWheel, ControlMessage::ModWheel { value: 1.0 }),
        (
            ModSource::Aftertouch,
            ControlMessage::Pressure { value: 7.0 },
        ),
    ] {
        let patch = routed(&base(), source, ModDestination::Pitch, OCTAVE);
        let mut engine = engine(SAMPLE_RATE, &patch);
        engine.note_on(57, 1.0);
        render(&mut engine, 0.2);
        engine.handle_control(message);
        render(&mut engine, 0.1);
        let samples = render(&mut engine, 0.5);
        let cents = cents_off(&samples, midi_to_hz(69), SAMPLE_RATE);
        assert!(cents.abs() <= 6.0, "{source:?}: {cents}");
    }
}

/// A saw into a string with every macro in the middle, with room for each to
/// move both ways.
fn base() -> Patch {
    let mut patch = patch(ExciterEngine::Saw, ResonatorEngine::String);
    patch.exciter.colour = 0.5;
    patch.exciter.shape = 0.5;
    patch.exciter.contour = 0.7;
    patch.resonator.structure = 0.3;
    patch.resonator.brightness = 0.5;
    patch.resonator.damping = 0.4;
    patch.resonator.level = 0.7;
    patch.envelope.sustain = 0.5;
    patch
}

fn routed(patch: &Patch, source: ModSource, destination: ModDestination, amount: f32) -> Patch {
    let mut patch = *patch;
    patch.modulation[0] = ModSlot {
        enabled: true,
        source,
        destination,
        amount,
    };
    patch
}

/// A note that is held and let go, with each controller half way.
fn heard(patch: &Patch, destination: ModDestination) -> Vec<f32> {
    let mut patch = *patch;
    // Fast enough to be heard in the time of the note.
    patch.lfo.rate = 0.8;
    // The wave starts at zero, so a level that it moves swings from half way.
    if destination == ModDestination::Level {
        patch.lfo.wave = LfoWaveform::Triangle;
    }
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.mod_wheel(0.5);
    engine.pressure(0.5);
    engine.note_on(45, 0.5);
    let mut samples = render(&mut engine, 0.6);
    engine.note_off(45);
    samples.extend(render(&mut engine, 0.3));
    samples
}

fn full_controllers(engine: &mut TestEngine) {
    engine.mod_wheel(1.0);
    engine.pressure(1.0);
}

/// How far the knob goes for one of the offset of `destination`.
fn knob_way(destination: ModDestination) -> f32 {
    match destination {
        // The level is a share of the Resonator Level, which is 0.7.
        ModDestination::Level => 0.7,
        _ => 1.0,
    }
}

/// Notes, bends and controllers by chance, with a route to every destination.
fn random_run(
    exciter: ExciterEngine,
    resonator: ResonatorEngine,
    sample_rate: f32,
    steps: usize,
    random: &mut Random,
) {
    let mut patch = patch(exciter, resonator);
    patch.resonator.damping = 0.0;
    patch.play.damper = 0.0;
    for (slot, destination) in patch.modulation.iter_mut().zip(ModDestination::ALL) {
        *slot = ModSlot {
            enabled: true,
            source: ModSource::Lfo,
            destination,
            amount: 1.0,
        };
    }
    let mut engine = engine(sample_rate, &patch);
    for step in 0..steps {
        let note = (random.next() * 128.0) as u8;
        // Often at an end, where the most happens.
        let value = (2.0 * random.next() - 0.5).clamp(0.0, 1.0);
        let slot = MOD_SLOT_PARAMS[(random.next() * MOD_SLOT_PARAMS.len() as f32) as usize];
        match (random.next() * 9.0) as u32 {
            0..3 => engine.note_on(note, random.next()),
            3 => engine.handle_control(ControlMessage::AllNotesOff),
            4 => engine.pitch_bend(2.0 * value - 1.0),
            5 => engine.set_param(slot[0], (random.next() * 6.0).floor()),
            6 => engine.set_param(slot[2], 2.0 * value - 1.0),
            7 => {
                engine.mod_wheel(value);
                engine.pressure(random.next());
            }
            _ => {
                let id = [
                    ParamId::LfoRate,
                    ParamId::LfoWave,
                    ParamId::EnvelopeAttack,
                    ParamId::EnvelopeDecay,
                    ParamId::EnvelopeSustain,
                    ParamId::EnvelopeRelease,
                ][(random.next() * 6.0) as usize];
                let max = id.spec().max;
                engine.set_param(id, value * max);
            }
        }
        let samples = render(&mut engine, 0.05 * random.next());
        let loudest = peak(&samples);
        assert!(
            loudest <= 1.0,
            "{exciter:?} {resonator:?} at {sample_rate} Hz, step {step}: {loudest}"
        );
    }
    engine.handle_control(ControlMessage::AllNotesOff);
    engine.set_param(ParamId::PlayDamper, 1.0);
    // The envelope may hold the damping down, but not the damper.
    render(&mut engine, 3.0);
    assert!(
        !engine.is_sounding(),
        "{exciter:?} {resonator:?} still sounds"
    );
}
