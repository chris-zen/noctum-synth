#![cfg(all(
    feature = "wide-4",
    feature = "filter-all",
    not(feature = "fast-math"),
    not(feature = "oscillator-polyblep")
))]

use synth_core::{
    ControlMessage, LayerTarget, ModDestination, ModRoute, ModSource, ParamId, SynthEngine,
    VOICE_PACKS,
};

type Engine = SynthEngine<VOICE_PACKS, 4096>;

struct Scenario {
    params: &'static [(ParamId, f32)],
    routes: &'static [(ModSource, ModDestination, f32)],
    lfo_destinations: &'static [(ParamId, ModDestination)],
}

fn render(scenario: &Scenario, divisor: u32) -> Vec<f32> {
    let mut engine = Engine::new(48_000.0);
    engine.set_control_divisor(divisor);
    for &(param, value) in scenario.params {
        engine.handle_control(ControlMessage::edit_param(param, value));
    }
    for &(param, destination) in scenario.lfo_destinations {
        engine.handle_control(ControlMessage::edit_param(
            param,
            destination.index() as f32,
        ));
    }
    for (index, &(source, destination, amount)) in scenario.routes.iter().enumerate() {
        engine.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            route: ModRoute::Free(index),
            enabled: true,
            source,
            destination,
            amount,
        });
    }

    let mut rendered = Vec::new();
    let mut render_frames = |engine: &mut Engine, frames: usize| {
        let start = rendered.len();
        rendered.resize(start + frames * 2, 0.0);
        engine.process(&mut rendered[start..]);
    };

    // Apply the configured controls before the first note event.
    engine.process(&mut vec![0.0; divisor as usize * 2]);
    engine.note_on(48, 0.82);
    render_frames(&mut engine, 1500);
    engine.note_on(55, 0.55);
    engine.note_on(64, 0.9);
    render_frames(&mut engine, 1500);
    engine.note_off(48);
    render_frames(&mut engine, 1500);
    engine.all_notes_off();
    render_frames(&mut engine, 3000);
    rendered
}

fn digest(samples: &[f32]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for sample in samples {
        for byte in sample.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

const BASE: &[(ParamId, f32)] = &[
    (ParamId::Osc1Enabled, 1.0),
    (ParamId::Osc2Enabled, 1.0),
    (ParamId::Osc1Waveform, 0.0),
    (ParamId::Osc2Waveform, 3.0),
    (ParamId::Osc2FineTune, 6.0),
    (ParamId::OscMix, 0.4),
    (ParamId::SubOscLevel, 0.2),
    (ParamId::NoiseLevel, 0.05),
    (ParamId::FilterCutoff, 1_800.0),
    (ParamId::FilterResonance, 0.35),
    (ParamId::AmpEgAttack, 0.01),
    (ParamId::AmpEgDecay, 0.2),
    (ParamId::AmpEgSustain, 0.6),
    (ParamId::AmpEgRelease, 0.15),
];

macro_rules! params {
    ($($extra:expr),* $(,)?) => {{
        const EXTRA: &[(ParamId, f32)] = &[$($extra),*];
        const ALL: [(ParamId, f32); BASE.len() + EXTRA.len()] = {
            let mut all = [(ParamId::Osc1Enabled, 0.0); BASE.len() + EXTRA.len()];
            let mut index = 0;
            while index < BASE.len() {
                all[index] = BASE[index];
                index += 1;
            }
            let mut extra = 0;
            while extra < EXTRA.len() {
                all[index + extra] = EXTRA[extra];
                extra += 1;
            }
            all
        };
        &ALL as &'static [(ParamId, f32)]
    }};
}

fn scenarios() -> Vec<(&'static str, Scenario)> {
    vec![
        (
            "filter envelope, key track and velocity",
            Scenario {
                params: params![
                    (ParamId::FilterEnvAmount, 0.7),
                    (ParamId::FilterVelocity, 0.4),
                    (ParamId::FilterKeyTrack, 1.0),
                    (ParamId::FilterEgAttack, 0.02),
                    (ParamId::FilterEgDecay, 0.3),
                    (ParamId::FilterEgSustain, 0.3),
                ],
                routes: &[],
                lfo_destinations: &[],
            },
        ),
        (
            "audio mod and resonance",
            Scenario {
                params: params![
                    (ParamId::FilterAudioMod, 0.45),
                    (ParamId::FilterResonance, 0.8),
                ],
                routes: &[],
                lfo_destinations: &[],
            },
        ),
        (
            "lfo to cutoff single route",
            Scenario {
                params: params![(ParamId::Lfo1Rate, 5.5), (ParamId::Lfo1Depth, 0.5)],
                routes: &[],
                lfo_destinations: &[(ParamId::Lfo1Destination, ModDestination::FilterCutoff)],
            },
        ),
        (
            "lfo to pwm and pitch",
            Scenario {
                params: params![
                    (ParamId::Lfo1Rate, 3.0),
                    (ParamId::Lfo1Depth, 0.4),
                    (ParamId::Lfo2Rate, 6.5),
                    (ParamId::Lfo2Depth, 0.2),
                    (ParamId::Osc1Waveform, 3.0),
                ],
                routes: &[],
                lfo_destinations: &[
                    (ParamId::Lfo1Destination, ModDestination::Osc1ShapeMod),
                    (ParamId::Lfo2Destination, ModDestination::OscAllFrequency),
                ],
            },
        ),
        (
            "matrix routes to vca pan resonance and cutoff",
            Scenario {
                params: params![
                    (ParamId::PanSpread, 0.6),
                    (ParamId::Lfo3Rate, 2.0),
                    (ParamId::Lfo3Depth, 0.7),
                    (ParamId::AmpVelocity, 0.5),
                ],
                routes: &[
                    (ModSource::Lfo3, ModDestination::Pan, 0.5),
                    (ModSource::Velocity, ModDestination::FilterCutoff, 0.3),
                    (ModSource::Lfo3, ModDestination::FilterResonance, 0.2),
                    (ModSource::Lfo3, ModDestination::Vca, 0.2),
                ],
                lfo_destinations: &[],
            },
        ),
        (
            "aux envelope to pitch and filter env time",
            Scenario {
                params: params![
                    (ParamId::AuxEgAmount, 0.5),
                    (ParamId::AuxEgAttack, 0.05),
                    (ParamId::AuxEgDecay, 0.3),
                    (ParamId::AuxEgSustain, 0.2),
                    (ParamId::FilterEnvAmount, 0.5),
                ],
                routes: &[(ModSource::Dc, ModDestination::Env3Attack, 0.4)],
                lfo_destinations: &[(ParamId::AuxEgDestination, ModDestination::Osc2Frequency)],
            },
        ),
        (
            "glide with key track and vca bias",
            Scenario {
                params: params![
                    (ParamId::GlideEnabled, 1.0),
                    (ParamId::GlideMode, 0.0),
                    (ParamId::Osc1Glide, 60.0),
                    (ParamId::Osc2Glide, 60.0),
                    (ParamId::FilterKeyTrack, 1.0),
                    (ParamId::VcaInitialLevel, 0.1),
                ],
                routes: &[],
                lfo_destinations: &[],
            },
        ),
    ]
}

// Captured after applying setup controls before the first note. Five cases
// match the previous implementation bit-for-bit. Pitch-modulated note changes
// now resolve final pitch once, eliminating the old intermediate unmodulated
// correction transition (verified against the previous renderer: maximum
// differences 5.98e-5 for LFO pitch/PWM and 2.27e-4 for auxiliary pitch).
// Re-baselined when white-noise seeds became a function of the global voice index
// (voice migration, M2.3): with `NoiseLevel` at 0 all seven digests equal the
// previous ones, so only the noise stream changed. Unchanged by the move to eight
// voices per block (M2.7): these scenarios sound one voice, so no sum changes.
// "audio mod and resonance" re-baselined when the Distributed Newton filter moved
// to one feedback law across its self-oscillation threshold (resonance 0.8).
// All re-baselined when the desktop default filter became the Analog OTA Cascade
// and oversampling moved to the half-band resampler.
const DIVISOR_ONE_DIGESTS: [u64; 7] = [
    0xfff20cd44856e6fd,
    0x4535b7717674a4e5,
    0x557b7228dc399c35,
    0x9aa9cdcf3020d6a1,
    0x8dc7ea0edee12bb2,
    0xac06dfde034fd6c5,
    0x2fba8349af30ee35,
];

#[test]
fn divisor_one_renders_match_the_explicit_control_tick_reference() {
    for ((name, scenario), expected) in scenarios().iter().zip(DIVISOR_ONE_DIGESTS) {
        let samples = render(scenario, 1);
        let peak = samples
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
        assert!(peak > 0.01, "{name} rendered silence");
        assert_eq!(
            digest(&samples),
            expected,
            "{name}: {:#018x}",
            digest(&samples)
        );
    }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
}

#[test]
fn divided_control_rates_render_the_same_program_material() {
    for (name, scenario) in scenarios() {
        let reference = rms(&render(&scenario, 1));
        for divisor in [2, 4, 8, 16] {
            let samples = render(&scenario, divisor);
            assert!(
                samples.iter().all(|sample| sample.is_finite()),
                "{name} divisor {divisor} produced a non-finite sample"
            );
            let level = rms(&samples);
            assert!(
                level > reference * 0.7 && level < reference * 1.4,
                "{name} divisor {divisor}: rms {level} vs {reference}"
            );
        }
    }
}

#[test]
fn control_divisor_survives_engine_reset_and_clamps() {
    let mut engine = Engine::new(48_000.0);
    engine.set_control_divisor(0);
    assert_eq!(engine.control_divisor(), 1);
    engine.set_control_divisor(1_000);
    assert_eq!(engine.control_divisor(), synth_core::MAX_CONTROL_DIVISOR);
    engine.set_control_divisor(4);
    engine.note_on(60, 0.8);
    let mut buffer = vec![0.0f32; 4096];
    engine.process(&mut buffer);
    assert_eq!(engine.control_divisor(), 4);
    assert!(buffer.iter().any(|sample| sample.abs() > 0.001));
}
