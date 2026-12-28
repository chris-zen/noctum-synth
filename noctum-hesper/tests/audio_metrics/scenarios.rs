//! Control sequences rendered through the public engine API.
//!
//! Scenarios only use `SynthEngine`, `ControlMessage` and `ParamId`, so the same
//! definitions run unchanged on the legacy voice blocks and on their replacement.
//! `random` marks scenarios whose sound depends on seeded random streams (noise,
//! slop, sample-and-hold); those are compared statistically, not tightly.

use noctum_core::VOICE_PACKS;
use noctum_hesper::instrument::{
    AmpParam, ControlMessage, EffectParam, EnvId, EnvParam, FilterParam, HesperParam, LayerParam,
    LfoParam, LfoSlot, ModDestination, OscParam, OscSlot, ParamId, SynthEngine, VoiceParam,
};

use crate::metrics::SAMPLE_RATE;

const CHUNK: usize = 64;

pub struct Scenario {
    pub name: &'static str,
    pub random: bool,
    pub frames: usize,
    pub setup: Vec<(ParamId, f32)>,
    pub events: Vec<Event>,
}

#[derive(Clone, Copy)]
pub enum Event {
    NoteOn {
        frame: usize,
        note: u8,
        velocity: f32,
    },
    NoteOff {
        frame: usize,
        note: u8,
    },
    Param {
        frame: usize,
        param: ParamId,
        value: f32,
    },
}

impl Event {
    fn frame(&self) -> usize {
        match *self {
            Event::NoteOn { frame, .. }
            | Event::NoteOff { frame, .. }
            | Event::Param { frame, .. } => frame,
        }
    }
}

/// Renders interleaved stereo audio at [`SAMPLE_RATE`].
pub fn render(scenario: &Scenario) -> Vec<f32> {
    // The one place that names the engine's voice-layout parameters.
    let mut engine = SynthEngine::<VOICE_PACKS, 48_000>::new(SAMPLE_RATE);
    for (param, value) in base_setup()
        .into_iter()
        .chain(scenario.setup.iter().copied())
    {
        engine.handle_control(ControlMessage::edit_param(param, value));
    }
    let mut events = scenario.events.clone();
    events.sort_by_key(Event::frame);
    let mut pending = events.into_iter().peekable();

    let mut output = vec![0.0; scenario.frames * 2];
    let mut position = 0;
    while position < scenario.frames {
        while let Some(event) = pending.next_if(|e| e.frame() <= position) {
            match event {
                Event::NoteOn { note, velocity, .. } => engine.note_on(note, velocity),
                Event::NoteOff { note, .. } => engine.note_off(note),
                Event::Param { param, value, .. } => {
                    engine.handle_control(ControlMessage::edit_param(param, value));
                }
            }
        }
        let end = (position + CHUNK).min(scenario.frames);
        engine.process_interleaved(&mut output[position * 2..end * 2], 2);
        position = end;
    }
    output
}

pub fn all() -> Vec<Scenario> {
    let mut scenarios = vec![
        single_note("saw_note", 0.0, vec![]),
        single_note(
            "sawtri_note",
            1.0,
            vec![(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.5)],
        ),
        single_note("triangle_note", 2.0, vec![]),
        single_note(
            "pulse_note",
            3.0,
            vec![(ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape), 0.3)],
        ),
        chord(
            "chord_full_poly",
            16,
            vec![(ParamId::Amp(AmpParam::PanSpread), 1.0)],
        ),
        chord(
            "chord_unison",
            4,
            vec![
                (ParamId::Voice(VoiceParam::UnisonEnabled), 1.0),
                (ParamId::Voice(VoiceParam::UnisonMode), 3.0),
                (ParamId::Voice(VoiceParam::UnisonDetune), 0.4),
            ],
        ),
        Scenario {
            name: "filter_sweep_resonant",
            random: false,
            frames: 28_800,
            setup: vec![
                (ParamId::Filter(FilterParam::Cutoff), 300.0),
                (ParamId::Filter(FilterParam::Resonance), 0.6),
            ],
            events: vec![
                note_on(0, 48),
                param(6_000, ParamId::Filter(FilterParam::Cutoff), 900.0),
                param(12_000, ParamId::Filter(FilterParam::Cutoff), 2_500.0),
                param(18_000, ParamId::Filter(FilterParam::Cutoff), 7_000.0),
                note_off(24_000, 48),
            ],
        },
        Scenario {
            name: "filter_self_oscillation",
            random: false,
            frames: 24_000,
            setup: vec![
                (ParamId::Filter(FilterParam::Cutoff), 1_200.0),
                (ParamId::Filter(FilterParam::Resonance), 1.0),
                (ParamId::Filter(FilterParam::KeyTrack), 1.0),
                (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Level), 0.05),
            ],
            events: vec![note_on(0, 60), note_off(18_000, 60)],
        },
        Scenario {
            name: "amp_envelope_shape",
            random: false,
            frames: 36_000,
            setup: vec![
                (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.12),
                (ParamId::Env(EnvId::Amp, EnvParam::Decay), 0.2),
                (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.4),
                (ParamId::Env(EnvId::Amp, EnvParam::Release), 0.25),
            ],
            events: vec![note_on(0, 55), note_off(20_000, 55)],
        },
        Scenario {
            name: "lfo_pitch_triangle",
            random: false,
            frames: 24_000,
            setup: vec![
                (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 5.0),
                (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.3),
                (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform), 0.0),
                (
                    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                    ModDestination::OscAllFrequency.index() as f32,
                ),
            ],
            events: vec![note_on(0, 57), note_off(20_000, 57)],
        },
        Scenario {
            name: "lfo_sample_hold_cutoff",
            random: true,
            frames: 48_000,
            setup: vec![
                (ParamId::Filter(FilterParam::Cutoff), 1_500.0),
                (ParamId::Filter(FilterParam::Resonance), 0.4),
                (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate), 12.0),
                (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth), 0.8),
                (ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform), 4.0),
                (
                    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
                    ModDestination::FilterCutoff.index() as f32,
                ),
            ],
            events: chord_events(16, 40_000),
        },
        Scenario {
            name: "noise_burst",
            random: true,
            frames: 48_000,
            setup: vec![
                (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Level), 0.0),
                (ParamId::hesper(HesperParam::NoiseLevel), 1.0),
                (ParamId::Filter(FilterParam::Cutoff), 6_000.0),
            ],
            events: chord_events(16, 40_000),
        },
        Scenario {
            name: "slop_detune_chord",
            random: true,
            frames: 48_000,
            setup: vec![
                (ParamId::hesper(HesperParam::Slop), 1.0),
                (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 1.0),
                (ParamId::hesper(HesperParam::Mix), 0.5),
            ],
            events: chord_events(16, 40_000),
        },
    ];
    scenarios.sort_by_key(|s| s.name);
    scenarios
}

/// Plain, repeatable starting patch: one oscillator, no randomness, no effects.
fn base_setup() -> Vec<(ParamId, f32)> {
    vec![
        (ParamId::Effect(EffectParam::Enabled), 0.0),
        (ParamId::hesper(HesperParam::Slop), 0.0),
        (ParamId::Voice(VoiceParam::AnalogDrift), 0.0),
        (ParamId::hesper(HesperParam::NoiseLevel), 0.0),
        (ParamId::hesper(HesperParam::SubLevel), 0.0),
        (ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform), 0.0),
        (ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled), 0.0),
        (ParamId::hesper(HesperParam::Mix), 0.0),
        (ParamId::Filter(FilterParam::Cutoff), 4_000.0),
        (ParamId::Filter(FilterParam::Resonance), 0.0),
        (ParamId::Env(EnvId::Amp, EnvParam::Attack), 0.005),
        (ParamId::Env(EnvId::Amp, EnvParam::Decay), 0.1),
        (ParamId::Env(EnvId::Amp, EnvParam::Sustain), 0.8),
        (ParamId::Env(EnvId::Amp, EnvParam::Release), 0.1),
        (ParamId::Voice(VoiceParam::UnisonEnabled), 0.0),
        (ParamId::Layer(LayerParam::ProgramVolume), 0.8),
    ]
}

fn single_note(name: &'static str, waveform: f32, extra: Vec<(ParamId, f32)>) -> Scenario {
    let mut setup = vec![(
        ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
        waveform,
    )];
    setup.extend(extra);
    Scenario {
        name,
        random: false,
        frames: 24_000,
        setup,
        events: vec![note_on(0, 48), note_off(14_400, 48)],
    }
}

fn chord(name: &'static str, voices: u8, extra: Vec<(ParamId, f32)>) -> Scenario {
    let notes = (0..voices).map(|i| 36 + i * 3);
    Scenario {
        name,
        random: false,
        frames: 26_400,
        setup: extra,
        events: notes
            .clone()
            .map(|n| note_on(0, n))
            .chain(notes.map(|n| note_off(16_800, n)))
            .collect(),
    }
}

/// `voices` notes pressed together at frame 0 and released at `release_frame`.
/// Random scenarios use 16 voices so that every voice position exists (the random
/// streams of voices 4 and up depend on the block layout) and so that the
/// statistics average over many independent streams.
fn chord_events(voices: u8, release_frame: usize) -> Vec<Event> {
    let notes = (0..voices).map(|i| 40 + i * 4);
    notes
        .clone()
        .map(|n| note_on(0, n))
        .chain(notes.map(|n| note_off(release_frame, n)))
        .collect()
}

fn note_on(frame: usize, note: u8) -> Event {
    Event::NoteOn {
        frame,
        note,
        velocity: 0.8,
    }
}

fn note_off(frame: usize, note: u8) -> Event {
    Event::NoteOff { frame, note }
}

fn param(frame: usize, param: ParamId, value: f32) -> Event {
    Event::Param {
        frame,
        param,
        value,
    }
}
