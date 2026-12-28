//! The LFO at the tempo of the patch or of MIDI clock.

mod common;

use noctum_core::midi::clock::MidiClockMode;
use noctum_selkie::{
    ClockDivision, ExciterEngine, GlobalParam, LfoSyncDivision, LfoWaveform, ModDestination,
    ModSlot, ModSource, ParamId, Patch, ResonatorEngine,
};

use crate::common::{Clocked, engine, patch, peak, render};

const SAMPLE_RATE: f32 = 48_000.0;
const KEY: u8 = 72;

/// A bowed saw that a synced square LFO, which starts high, turns on and off.
fn gated(length: LfoSyncDivision) -> Patch {
    let mut patch = patch(ExciterEngine::Saw, ResonatorEngine::Dry);
    patch.exciter.contour = 1.0;
    patch.lfo.wave = LfoWaveform::Square;
    patch.lfo.clock_sync = true;
    patch.lfo.sync_division = length;
    patch.modulation[0] = ModSlot {
        enabled: true,
        source: ModSource::Lfo,
        destination: ModDestination::Level,
        amount: 1.0,
    };
    patch
}

/// The times in seconds at which the sound comes back.
fn onsets(samples: &[f32]) -> Vec<f32> {
    const STRETCH: usize = 240;
    let peaks: Vec<f32> = samples.chunks(STRETCH).map(peak).collect();
    let half = 0.5 * peak(samples);
    peaks
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] < half && pair[1] >= half)
        .map(|(index, _)| ((index + 1) * STRETCH) as f32 / SAMPLE_RATE)
        .collect()
}

/// The mean time between onsets, without the first, which waits for the bow.
fn period(samples: &[f32]) -> f32 {
    let onsets = &onsets(samples)[1..];
    assert!(onsets.len() > 2, "{onsets:?}");
    (onsets[onsets.len() - 1] - onsets[0]) / (onsets.len() - 1) as f32
}

fn assert_period(samples: &[f32], expected: f32, name: &str) {
    let period = period(samples);
    assert!(
        (period / expected - 1.0).abs() < 0.01,
        "{name}: {period} s, not {expected}"
    );
}

#[test]
fn a_cycle_lasts_its_length_in_steps_at_the_tempo() {
    for (bpm, divide, length, expected) in [
        (120.0, ClockDivision::Eighth, LfoSyncDivision::Step1, 0.25),
        (120.0, ClockDivision::Eighth, LfoSyncDivision::Steps2, 0.5),
        (
            120.0,
            ClockDivision::Eighth,
            LfoSyncDivision::StepOneHalf,
            0.125,
        ),
        (
            90.0,
            ClockDivision::Eighth,
            LfoSyncDivision::StepsOneAndHalf,
            0.5,
        ),
        (
            120.0,
            ClockDivision::Sixteenth,
            LfoSyncDivision::Steps4,
            0.5,
        ),
        (
            100.0,
            ClockDivision::EighthTriplet,
            LfoSyncDivision::Steps3,
            0.6,
        ),
        // Swing leaves the length of the LFO alone.
        (
            120.0,
            ClockDivision::EighthSwing,
            LfoSyncDivision::Step1,
            0.25,
        ),
    ] {
        let mut patch = gated(length);
        patch.clock.bpm = bpm;
        patch.clock.divide = divide;
        let mut engine = engine(SAMPLE_RATE, &patch);
        engine.note_on(KEY, 1.0);
        let name = format!("{length:?} of {divide:?} at {bpm}");
        assert_period(&render(&mut engine, 4.0), expected, &name);
    }
}

#[test]
fn tempo_division_length_and_switch_take_effect_under_a_held_note() {
    let mut engine = engine(SAMPLE_RATE, &gated(LfoSyncDivision::Step1));
    engine.note_on(KEY, 1.0);
    assert_period(&render(&mut engine, 2.0), 0.25, "as it starts");
    for (id, value, expected) in [
        (ParamId::Bpm, 60.0, 0.5),
        (ParamId::ClockDivide, 6.0, 0.25),
        (ParamId::LfoSyncDivision, 6.0, 0.5),
        // The rate knob is for the free LFO.
        (ParamId::LfoRate, 1.0, 0.5),
        (ParamId::LfoRate, 0.5, 0.5),
    ] {
        engine.set_param(id, value);
        render(&mut engine, 0.5);
        assert_period(&render(&mut engine, 4.0), expected, &format!("{id:?}"));
    }
    engine.set_param(ParamId::LfoClockSync, 0.0);
    render(&mut engine, 1.0);
    let free = 1.0 / noctum_selkie::lfo_rate_hz(0.5);
    assert_period(&render(&mut engine, 6.0), free, "free");
}

#[test]
fn midi_clock_sets_the_tempo_of_the_lfo() {
    let mut clocked = Clocked::new(&gated(LfoSyncDivision::Steps2));
    clocked.run(100.0, 1.0);
    clocked.engine.note_on(KEY, 1.0);
    // A quarter note at 100 BPM, then at 150.
    assert_period(&clocked.run(100.0, 4.0), 0.6, "100 BPM");
    clocked.run(150.0, 2.0);
    assert_period(&clocked.run(150.0, 4.0), 0.4, "150 BPM");

    // The patch's tempo is back when the clock is no longer followed.
    let off = GlobalParam::MidiClockMode(MidiClockMode::Off);
    clocked.engine.handle_control(off);
    render(&mut clocked.engine, 0.5);
    assert_period(&render(&mut clocked.engine, 4.0), 0.5, "internal");
}

/// Without Retrigger the cycle goes on in silence, so that every note finds the
/// same beat.
#[test]
fn a_synced_lfo_keeps_its_place_in_the_beat_between_notes() {
    let mut patch = gated(LfoSyncDivision::Steps2);
    patch.lfo.key_sync = false;
    let mut engine = engine(SAMPLE_RATE, &patch);
    let mut samples = Vec::new();
    // The rests are long enough for the voice to fall silent.
    for note in [2.0, 2.3, 1.9] {
        engine.note_on(KEY, 1.0);
        samples.extend(render(&mut engine, note));
        engine.note_off(KEY);
        samples.extend(render(&mut engine, 1.17));
        assert!(!engine.is_sounding());
    }
    // The onsets of the LFO are a quarter apart, whichever note they are in;
    // others are those of keys.
    let on_the_beat = |onset: &&f32| {
        let beats = **onset / 0.5;
        (beats - beats.round()).abs() < 0.03
    };
    let onsets = onsets(&samples);
    let found = onsets.iter().filter(on_the_beat).count();
    assert!(found + 3 >= onsets.len() && found > 8, "{onsets:?}");
}

/// Whatever part of a control period each of many notes starts in: what a note
/// lost of it would add up.
#[test]
fn a_synced_lfo_does_not_drift_over_many_notes_with_rests() {
    let mut patch = gated(LfoSyncDivision::Step1);
    patch.lfo.key_sync = false;
    patch.clock.bpm = 110.0;
    patch.clock.divide = ClockDivision::Quarter;
    patch.play.damper = 1.0;
    let beat = 60.0 / 110.0;
    // How far after a beat the LFO opens, once some notes have been played.
    let lateness = |notes: usize| {
        let mut engine = engine(SAMPLE_RATE, &patch);
        let mut position = 0;
        for note in 1..=notes {
            engine.note_on(KEY, 1.0);
            render(&mut engine, 0.1);
            engine.note_off(KEY);
            let next = (2.0 * beat * note as f64 * f64::from(SAMPLE_RATE)) as usize;
            let rest = next - position - 4_800;
            render(&mut engine, rest as f32 / SAMPLE_RATE);
            assert!(!engine.is_sounding());
            position = next;
        }
        engine.note_on(KEY, 1.0);
        let onset = onsets(&render(&mut engine, 3.0))[2];
        f64::from(onset) % beat
    };
    let (fresh, late) = (lateness(0), lateness(200));
    assert!((late - fresh).abs() < 0.006, "{fresh} s, then {late} s");
}

/// Old sounds have it off, and then nothing of it is heard.
#[test]
fn an_lfo_that_is_not_synced_ignores_the_clock() {
    let mut free = gated(LfoSyncDivision::Step1);
    free.lfo.clock_sync = false;
    let mut other = free;
    other.lfo.sync_division = LfoSyncDivision::Steps8;
    other.clock.bpm = 77.0;
    other.clock.divide = ClockDivision::Half;
    assert!(!Patch::default().lfo.clock_sync);
    for key_sync in [true, false] {
        let play = |mut patch: Patch| {
            patch.lfo.key_sync = key_sync;
            let mut engine = engine(SAMPLE_RATE, &patch);
            let mut samples = Vec::new();
            for _ in 0..2 {
                engine.note_on(KEY, 1.0);
                samples.extend(render(&mut engine, 0.7));
                engine.note_off(KEY);
                samples.extend(render(&mut engine, 1.0));
            }
            samples
        };
        assert_eq!(play(free), play(other));
    }
}
