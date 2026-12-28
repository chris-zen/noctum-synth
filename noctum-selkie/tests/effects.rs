//! The delay and the reverb.

mod common;

use noctum_core::ControlMessage;
use noctum_selkie::{
    DelaySync, ExciterEngine, ParamId, Patch, ResonatorEngine, SynthEngine, delay_memory_len,
    delay_time_seconds,
};

use crate::common::{
    Random, TestEngine, assert_no_spike, combinations, engine, level, patch, peak, render,
};

const SAMPLE_RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];
const SAMPLE_RATE: f32 = 48_000.0;

/// A short blow with nothing to ring.
fn click() -> Patch {
    let mut patch = patch(ExciterEngine::Mallet, ResonatorEngine::Dry);
    patch.envelope.release = 0.0;
    patch
}

fn delayed(time: f32) -> Patch {
    let mut patch = click();
    patch.delay.mix = 1.0;
    patch.delay.time = time;
    patch
}

fn play(engine: &mut TestEngine, seconds: f32) -> Vec<f32> {
    engine.note_on(48, 1.0);
    let mut samples = render(engine, 0.05);
    engine.note_off(48);
    samples.extend(render(engine, seconds - 0.05));
    samples
}

/// Where the sound starts again after at least 20 ms of near silence.
fn onsets(samples: &[f32]) -> Vec<f32> {
    let quiet = (0.02 * SAMPLE_RATE) as usize;
    let threshold = 0.02 * peak(samples);
    let mut since = quiet;
    let mut onsets = Vec::new();
    for (index, sample) in samples.iter().enumerate() {
        if sample.abs() > threshold {
            if since >= quiet {
                onsets.push(index as f32 / SAMPLE_RATE);
            }
            since = 0;
        } else {
            since += 1;
        }
    }
    onsets
}

/// With both mixes at 0 the other settings of the effects change nothing.
#[test]
fn effects_that_are_off_leave_the_sound_as_it_was() {
    for (exciter, resonator) in combinations() {
        let dry = patch(exciter, resonator);
        let mut set = dry;
        set.delay.time = 0.1;
        set.delay.feedback = 1.0;
        set.delay.tone = 1.0;
        set.reverb.decay = 1.0;
        set.reverb.tone = 1.0;
        set.clock.bpm = 200.0;
        let play = |patch| play(&mut engine(SAMPLE_RATE, patch), 0.3);
        assert_eq!(play(&dry), play(&set), "{exciter:?} {resonator:?}");
    }
}

#[test]
fn echoes_come_at_the_delay_time_and_fade() {
    let mut patch = delayed(0.6);
    patch.delay.feedback = 0.6;
    let samples = play(&mut engine(SAMPLE_RATE, &patch), 1.5);
    let seconds = delay_time_seconds(0.6);
    let heard = onsets(&samples);
    assert!(heard.len() >= 4, "{heard:?}");
    for (number, at) in heard.iter().take(4).enumerate() {
        let expected = number as f32 * seconds;
        assert!(
            (at - expected).abs() < 0.005,
            "{number}: {at} s, {expected}"
        );
    }
    let echo = |number: f32| {
        let start = (number * seconds * SAMPLE_RATE) as usize;
        peak(&samples[start..start + 2_400])
    };
    assert!(echo(1.0) > 0.3 * echo(0.0));
    assert!(echo(2.0) < 0.8 * echo(1.0));
    assert!(echo(3.0) < 0.8 * echo(2.0));
}

#[test]
fn a_synced_delay_takes_its_time_from_the_tempo() {
    for (sync, bpm, expected) in [
        (DelaySync::Quarter, 120.0, 0.5),
        (DelaySync::EighthDotted, 150.0, 0.3),
        (DelaySync::Sixteenth, 60.0, 0.25),
        // 4 s does not fit, and halves to 2.
        (DelaySync::Whole, 60.0, 2.0),
    ] {
        let mut patch = delayed(0.0);
        patch.delay.sync = sync;
        patch.clock.bpm = bpm;
        let samples = play(&mut engine(SAMPLE_RATE, &patch), 2.2);
        let heard = onsets(&samples);
        assert!(
            (heard[1] - expected).abs() < 0.005,
            "{sync:?} at {bpm}: {heard:?}"
        );
    }
}

#[test]
fn a_tail_goes_on_after_the_note_and_ends_in_silence() {
    for (delay, reverb) in [(1.0, 0.0), (0.0, 1.0), (0.5, 0.5)] {
        let mut patch = click();
        patch.delay.mix = delay;
        patch.reverb.mix = reverb;
        patch.reverb.decay = 0.3;
        let mut engine = engine(SAMPLE_RATE, &patch);
        play(&mut engine, 0.4);
        assert!(engine.is_sounding(), "{delay} {reverb}");
        let tail = render(&mut engine, 0.3);
        assert!(peak(&tail) > 2e-4, "{delay} {reverb}: {}", peak(&tail));

        let mut waited = 0;
        while engine.is_sounding() {
            render(&mut engine, 1.0);
            waited += 1;
            assert!(waited < 30, "{delay} {reverb}");
        }
        assert_eq!(peak(&render(&mut engine, 0.5)), 0.0);
        // And it starts again.
        assert!(peak(&play(&mut engine, 0.5)) > 0.01);
    }
}

#[test]
fn an_effect_turned_off_and_on_again_starts_empty() {
    let mut engine = engine(SAMPLE_RATE, &delayed(0.6));
    play(&mut engine, 0.1);
    for id in [ParamId::DelayMix, ParamId::ReverbMix] {
        engine.set_param(id, 0.0);
    }
    // The mixes glide down.
    render(&mut engine, 0.5);
    assert!(!engine.is_sounding());
    engine.set_param(ParamId::DelayMix, 1.0);
    assert_eq!(peak(&render(&mut engine, 1.0)), 0.0);
}

/// The reverb is the one thing that tells left from right.
#[test]
fn the_reverb_is_stereo_and_mono_takes_the_mean() {
    let mut patch = click();
    patch.reverb.mix = 1.0;
    let frames = 9_600;
    let render_channels = |channels: usize| {
        let mut engine = engine(SAMPLE_RATE, &patch);
        engine.note_on(48, 1.0);
        let mut samples = vec![0.0; frames * channels];
        engine.process_interleaved(&mut samples, channels);
        samples
    };
    let (mono, stereo, four) = (render_channels(1), render_channels(2), render_channels(4));
    assert!(
        stereo
            .as_chunks::<2>()
            .0
            .iter()
            .any(|f| (f[0] - f[1]).abs() > 0.01)
    );
    for index in 0..frames {
        let (left, right) = (stereo[2 * index], stereo[2 * index + 1]);
        let mean = 0.5 * (left + right);
        assert_eq!(mono[index], mean);
        assert_eq!(&four[4 * index..4 * index + 4], &[left, right, mean, mean]);
    }

    // The delay alone is the same on both sides.
    patch = delayed(0.3);
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(48, 1.0);
    let mut samples = vec![0.0; 2 * frames];
    engine.process_interleaved(&mut samples, 2);
    assert!(samples.as_chunks::<2>().0.iter().all(|f| f[0] == f[1]));
}

#[test]
fn turning_the_mixes_down_does_not_click() {
    let mut patch = patch(ExciterEngine::Saw, ResonatorEngine::String);
    patch.delay.mix = 1.0;
    patch.delay.time = 0.3;
    patch.reverb.mix = 1.0;
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(48, 0.8);
    let mut samples = render(&mut engine, 0.5);
    for id in [ParamId::DelayMix, ParamId::ReverbMix] {
        engine.set_param(id, 0.0);
    }
    samples.extend(render(&mut engine, 0.2));
    assert_no_spike(&samples, SAMPLE_RATE, || "mix to 0".into());
}

/// The loudest sounds into the longest delay and reverb, with their memory full
/// of rubbish at the start.
#[test]
fn the_loudest_effects_stay_within_range() {
    let mut random = Random(5);
    for sample_rate in SAMPLE_RATES {
        for (exciter, resonator) in combinations() {
            let memory = vec![f32::NAN; delay_memory_len(sample_rate)];
            let mut engine = SynthEngine::new(sample_rate, memory).unwrap();
            let mut patch = patch(exciter, resonator);
            patch.resonator.damping = 0.0;
            patch.resonator.level = 1.0;
            patch.exciter.level = 1.0;
            patch.delay.mix = 1.0;
            patch.delay.feedback = 1.0;
            patch.delay.tone = 1.0;
            patch.delay.time = 0.0;
            patch.reverb.mix = 1.0;
            patch.reverb.decay = 1.0;
            patch.reverb.tone = 1.0;
            engine.apply_patch(&patch);
            let mut loudest = 0.0_f32;
            for _ in 0..20 {
                engine.note_on(24 + (random.next() * 72.0) as u8, 1.0);
                if random.next() < 0.2 {
                    engine.set_param(ParamId::DelayTime, random.next());
                }
                let mut samples = vec![0.0; (0.05 * sample_rate) as usize * 2];
                engine.process_interleaved(&mut samples, 2);
                loudest = loudest.max(peak(&samples));
            }
            assert!(
                loudest > 0.05 && loudest <= 1.0,
                "{exciter:?} {resonator:?} {sample_rate}: {loudest}"
            );
        }
    }
}

/// A voice alone is not touched by the rounding off that the effects bring.
#[test]
fn a_little_reverb_adds_little() {
    for (exciter, resonator) in combinations() {
        let dry = patch(exciter, resonator);
        let mut wet = dry;
        wet.reverb.mix = 0.01;
        let play = |patch| play(&mut engine(SAMPLE_RATE, patch), 0.3);
        let (dry, wet) = (play(&dry), play(&wet));
        let added: Vec<f32> = dry.iter().zip(&wet).map(|(a, b)| a - b).collect();
        assert!(
            level(&added) < level(&dry) - 30.0,
            "{exciter:?} {resonator:?}: {} beside {}",
            level(&added),
            level(&dry)
        );
    }
}

#[test]
fn all_sound_off_cuts_the_voice_and_the_tails() {
    let mut patch = patch(ExciterEngine::Saw, ResonatorEngine::Modal);
    patch.delay.mix = 1.0;
    patch.delay.time = 1.0;
    patch.delay.feedback = 1.0;
    patch.reverb.mix = 1.0;
    let mut engine = engine(SAMPLE_RATE, &patch);
    engine.note_on(48, 1.0);
    render(&mut engine, 3.0);
    engine.handle_control(ControlMessage::ControlChange {
        controller: 120,
        value: 0.0,
    });
    assert!(!engine.is_sounding());
    assert_eq!(peak(&render(&mut engine, 5.0)), 0.0);
    assert!(peak(&play(&mut engine, 1.0)) > 0.05);
}
