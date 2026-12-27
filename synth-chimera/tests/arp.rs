//! The arpeggiator, and the MIDI clock that it may run at.

mod common;

use synth_chimera::{
    ArpMode, BodyEngine, ClockDivision, ExciterEngine, GlobalParam, ParamId, Patch,
};
use synth_core::{
    ControlMessage,
    midi::clock::{MidiClockMode, MidiRealtimeEvent},
    tuning::midi_to_hz,
};

use crate::common::{TestEngine, engine, patch, peak, render};

const SAMPLE_RATE: f32 = 48_000.0;
/// An eighth at 120 BPM.
const STEP: f32 = 0.25;
const KEYS: [u8; 3] = [60, 64, 67];

fn arp_patch() -> Patch {
    let mut patch = patch(ExciterEngine::Saw, BodyEngine::Dry);
    // Bowed, so that a note sounds for as long as its step.
    patch.exciter.contour = 1.0;
    patch.arp.enabled = true;
    patch.clock.bpm = 120.0;
    patch.clock.divide = ClockDivision::Eighth;
    patch
}

fn arp_engine(patch: &Patch) -> TestEngine {
    engine(SAMPLE_RATE, patch)
}

/// The note of `candidates` whose fundamental is strongest, or `None` in
/// silence.
fn heard(samples: &[f32], candidates: &[u8]) -> Option<u8> {
    if peak(samples) < 0.01 {
        return None;
    }
    let power = |note: u8| {
        let step = std::f64::consts::TAU * f64::from(midi_to_hz(note)) / f64::from(SAMPLE_RATE);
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
    candidates
        .iter()
        .copied()
        .max_by(|a, b| power(*a).total_cmp(&power(*b)))
}

/// What sounds in each of the next `steps` steps, without their edges.
fn steps(engine: &mut TestEngine, steps: usize, candidates: &[u8]) -> Vec<Option<u8>> {
    (0..steps)
        .map(|_| {
            let samples = render(engine, STEP);
            let edge = samples.len() / 6;
            heard(&samples[edge..samples.len() - edge], candidates)
        })
        .collect()
}

fn press(engine: &mut TestEngine, keys: &[u8]) {
    for &key in keys {
        engine.note_on(key, 0.8);
    }
}

fn release(engine: &mut TestEngine, keys: &[u8]) {
    for &key in keys {
        engine.note_off(key);
    }
}

fn notes(notes: &[u8]) -> Vec<Option<u8>> {
    notes.iter().copied().map(Some).collect()
}

#[test]
fn held_keys_play_in_turn_in_the_order_of_the_mode() {
    let candidates = [60, 64, 67, 72, 76, 79];
    for (mode, range, expected) in [
        (ArpMode::Up, 1, [60, 64, 67, 60, 64, 67]),
        (ArpMode::Down, 1, [67, 64, 60, 67, 64, 60]),
        (ArpMode::UpDown, 1, [60, 64, 67, 64, 60, 64]),
        (ArpMode::Assign, 1, [64, 60, 67, 64, 60, 67]),
        (ArpMode::Up, 2, [60, 64, 67, 72, 76, 79]),
    ] {
        let mut patch = arp_patch();
        patch.arp.mode = mode;
        patch.arp.range = range;
        let mut engine = arp_engine(&patch);
        press(&mut engine, &[64, 60, 67]);
        assert_eq!(
            steps(&mut engine, 6, &candidates),
            notes(&expected),
            "{mode:?} {range}"
        );
    }
}

#[test]
fn repeats_play_each_note_again() {
    let mut patch = arp_patch();
    patch.arp.repeats = 2;
    let mut engine = arp_engine(&patch);
    press(&mut engine, &KEYS);
    assert_eq!(
        steps(&mut engine, 6, &KEYS),
        notes(&[60, 60, 64, 64, 67, 67])
    );
}

#[test]
fn it_stops_when_the_keys_are_up_unless_something_holds_them() {
    let mut engine = arp_engine(&arp_patch());
    press(&mut engine, &KEYS);
    steps(&mut engine, 3, &KEYS);
    release(&mut engine, &KEYS);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());

    // Hold plays on; turning it off stops.
    engine.set_param(ParamId::ArpHold, 1.0);
    press(&mut engine, &KEYS);
    release(&mut engine, &KEYS);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));
    engine.set_param(ParamId::ArpHold, 0.0);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());

    // So does the pedal, until it is lifted.
    engine.sustain_pedal(true);
    press(&mut engine, &KEYS);
    release(&mut engine, &KEYS);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));
    engine.sustain_pedal(false);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());
}

#[test]
fn lifting_the_pedal_leaves_what_hold_keeps() {
    let mut patch = arp_patch();
    patch.arp.hold = true;
    let mut engine = arp_engine(&patch);
    engine.sustain_pedal(true);
    press(&mut engine, &KEYS);
    release(&mut engine, &KEYS);
    engine.sustain_pedal(false);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));

    engine.handle_control(ControlMessage::AllNotesOff);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());
}

#[test]
fn it_takes_over_the_keys_that_are_down_and_gives_them_back() {
    for relatch in [false, true] {
        let mut patch = arp_patch();
        patch.arp.enabled = false;
        patch.arp.relatch = relatch;
        let mut engine = arp_engine(&patch);
        press(&mut engine, &KEYS);
        // The last key plays.
        assert_eq!(steps(&mut engine, 2, &KEYS), notes(&[67, 67]));

        engine.set_param(ParamId::ArpEnabled, 1.0);
        assert_eq!(
            steps(&mut engine, 4, &KEYS),
            notes(&[60, 64, 67, 60]),
            "relatch {relatch}"
        );

        engine.set_param(ParamId::ArpEnabled, 0.0);
        assert_eq!(steps(&mut engine, 3, &KEYS), notes(&[67, 67, 67]));
        release(&mut engine, &KEYS);
        render(&mut engine, 1.0);
        assert!(!engine.is_sounding());
    }
}

#[test]
fn keys_pressed_while_it_plays_stay_held_when_it_is_turned_off() {
    let mut engine = arp_engine(&arp_patch());
    press(&mut engine, &KEYS);
    steps(&mut engine, 2, &KEYS);
    release(&mut engine, &[67]);
    engine.set_param(ParamId::ArpEnabled, 0.0);
    assert_eq!(steps(&mut engine, 2, &KEYS), notes(&[64, 64]));
    release(&mut engine, &[60, 64]);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());
}

/// An engine that follows MIDI clock, and time in microseconds for its ticks.
struct Clocked {
    engine: TestEngine,
    micros: u64,
}

impl Clocked {
    fn new(patch: &Patch) -> Self {
        let mut engine = arp_engine(patch);
        engine.handle_control(GlobalParam::MidiClockMode(MidiClockMode::Slave));
        Self { engine, micros: 0 }
    }

    /// Ticks at `bpm` for `seconds`, rendering between them.
    fn run(&mut self, bpm: f32, seconds: f32) -> Vec<f32> {
        let interval = 60.0 / (24.0 * bpm);
        let ticks = (seconds / interval).round() as usize;
        let mut samples = Vec::new();
        for _ in 0..ticks {
            self.micros += (interval * 1e6) as u64;
            self.engine.handle_control(ControlMessage::MidiRealtime(
                MidiRealtimeEvent::TimingClock {
                    timestamp_micros: self.micros,
                },
            ));
            samples.extend(render(&mut self.engine, interval));
        }
        samples
    }
}

#[test]
fn midi_clock_sets_the_steps() {
    let mut clocked = Clocked::new(&arp_patch());
    clocked.run(100.0, 1.0);
    assert!((clocked.engine.tempo_bpm() - 100.0).abs() < 0.1);
    press(&mut clocked.engine, &KEYS);
    // An eighth at 100 BPM.
    let played: Vec<_> = (0..6)
        .map(|_| {
            let samples = clocked.run(100.0, 0.3);
            let edge = samples.len() / 6;
            heard(&samples[edge..samples.len() - edge], &KEYS)
        })
        .collect();
    assert_eq!(played, notes(&[60, 64, 67, 60, 64, 67]));

    // Without ticks it waits, whatever the patch's tempo is.
    let samples = render(&mut clocked.engine, 2.0);
    let halves: Vec<_> = samples
        .chunks(samples.len() / 4)
        .map(|part| heard(part, &KEYS))
        .collect();
    assert!(
        halves.windows(2).all(|pair| pair[0] == pair[1]),
        "{halves:?}"
    );

    clocked
        .engine
        .handle_control(GlobalParam::MidiClockMode(MidiClockMode::Off));
    assert_eq!(clocked.engine.tempo_bpm(), 120.0);
}

/// Ticks counted while no key was down must not all play on the next one.
#[test]
fn keys_after_a_stretch_of_clock_start_one_step_at_a_time() {
    let mut clocked = Clocked::new(&arp_patch());
    clocked.run(120.0, 5.0);
    press(&mut clocked.engine, &KEYS);
    let samples = clocked.run(120.0, STEP);
    let edge = samples.len() / 6;
    assert_eq!(heard(&samples[edge..samples.len() - edge], &KEYS), Some(60));
}

#[test]
fn midi_clock_is_ignored_unless_asked_for() {
    let mut engine = arp_engine(&arp_patch());
    for tick in 0..48 {
        engine.handle_control(ControlMessage::MidiRealtime(
            MidiRealtimeEvent::TimingClock {
                timestamp_micros: tick * 10_000,
            },
        ));
    }
    assert_eq!(engine.tempo_bpm(), 120.0);
    press(&mut engine, &KEYS);
    // Start and Stop are for a sequencer, of which there is none.
    engine.handle_control(ControlMessage::MidiRealtime(MidiRealtimeEvent::Stop));
    assert_eq!(steps(&mut engine, 3, &KEYS), notes(&[60, 64, 67]));
}

/// The pedal and Hold each keep the notes, whatever the other does meanwhile.
#[test]
fn hold_and_the_pedal_keep_the_notes_independently() {
    // Hold turned on under the pedal outlasts it.
    let mut engine = arp_engine(&arp_patch());
    engine.sustain_pedal(true);
    press(&mut engine, &KEYS);
    release(&mut engine, &KEYS);
    engine.set_param(ParamId::ArpHold, 1.0);
    engine.sustain_pedal(false);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));

    // Hold turned off under the pedal leaves it to that, for new keys too.
    engine.sustain_pedal(true);
    engine.set_param(ParamId::ArpHold, 0.0);
    assert_eq!(steps(&mut engine, 3, &KEYS), notes(&[64, 67, 60]));
    engine.sustain_pedal(false);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());

    engine.set_param(ParamId::ArpHold, 1.0);
    engine.sustain_pedal(true);
    engine.set_param(ParamId::ArpHold, 0.0);
    press(&mut engine, &KEYS);
    release(&mut engine, &KEYS);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));
    engine.sustain_pedal(false);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());
}

#[test]
fn relatch_replaces_what_is_kept_with_the_next_chord() {
    let candidates = [60, 64, 67, 72, 76];
    for pedal in [false, true] {
        let mut patch = arp_patch();
        patch.arp.relatch = true;
        patch.arp.hold = !pedal;
        let mut engine = arp_engine(&patch);
        engine.sustain_pedal(pedal);
        // A chord, one key after another, is not replaced by its own keys.
        press(&mut engine, &KEYS);
        release(&mut engine, &KEYS);
        assert_eq!(steps(&mut engine, 4, &candidates), notes(&[60, 64, 67, 60]));
        press(&mut engine, &[72, 76]);
        release(&mut engine, &[76]);
        let mut played = steps(&mut engine, 4, &candidates);
        played.sort_unstable();
        assert_eq!(played, notes(&[72, 72, 76, 76]), "pedal {pedal}");
    }

    // Without either, the keys that are down all play.
    let mut patch = arp_patch();
    patch.arp.relatch = true;
    let mut engine = arp_engine(&patch);
    press(&mut engine, &KEYS);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));
    release(&mut engine, &[64]);
    let mut played = steps(&mut engine, 4, &KEYS);
    played.sort_unstable();
    assert_eq!(played, notes(&[60, 60, 67, 67]));
}

#[test]
fn the_pedal_goes_with_the_keys_when_it_is_turned_on_or_off() {
    let mut patch = arp_patch();
    patch.arp.enabled = false;

    // Turned on under the pedal, it keeps what the pedal did.
    let mut engine = arp_engine(&patch);
    engine.sustain_pedal(true);
    press(&mut engine, &KEYS);
    engine.set_param(ParamId::ArpEnabled, 1.0);
    release(&mut engine, &KEYS);
    assert_eq!(steps(&mut engine, 4, &KEYS), notes(&[60, 64, 67, 60]));
    engine.sustain_pedal(false);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());

    // A pedal lifted while it is on is not left down for the notes it plays.
    let mut engine = arp_engine(&patch);
    engine.sustain_pedal(true);
    engine.set_param(ParamId::ArpEnabled, 1.0);
    engine.sustain_pedal(false);
    press(&mut engine, &KEYS);
    steps(&mut engine, 3, &KEYS);
    release(&mut engine, &KEYS);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());

    // Turned off under the pedal, the pedal sustains again.
    let mut engine = arp_engine(&patch);
    engine.set_param(ParamId::ArpEnabled, 1.0);
    engine.sustain_pedal(true);
    press(&mut engine, &[60]);
    engine.set_param(ParamId::ArpEnabled, 0.0);
    release(&mut engine, &[60]);
    assert_eq!(steps(&mut engine, 3, &KEYS), notes(&[60, 60, 60]));
    engine.sustain_pedal(false);
    render(&mut engine, 1.0);
    assert!(!engine.is_sounding());
}

#[test]
fn a_new_step_length_takes_effect() {
    let mut engine = arp_engine(&arp_patch());
    let quarter = ClockDivision::Quarter.index() as f32;
    engine.set_param(ParamId::ClockDivide, quarter);
    press(&mut engine, &KEYS);
    assert_eq!(
        steps(&mut engine, 6, &KEYS),
        notes(&[60, 60, 64, 64, 67, 67])
    );
}
