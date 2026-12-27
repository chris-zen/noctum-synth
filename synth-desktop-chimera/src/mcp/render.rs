//! Offline renders for MCP feedback: a private engine that plays timed notes.
//! It never touches the live engine or the audio device.

use synth_chimera::{Patch, SynthEngine, delay_memory_len};
use synth_desktop_core::mcp::analysis::Rendered;

/// A note to play during a render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderNote {
    pub note: u8,
    /// 0..1.
    pub velocity: f32,
    pub start_s: f32,
    pub length_s: f32,
}

/// Where the mod wheel and the aftertouch stand during a render, from 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controllers {
    pub mod_wheel: f32,
    pub aftertouch: f32,
}

/// Renders `patch` playing `notes`, at full volume.
pub fn render(
    patch: &Patch,
    sample_rate: u32,
    notes: &[RenderNote],
    controllers: Controllers,
    duration_s: f32,
) -> Result<Rendered, String> {
    let rate = sample_rate as f32;
    let memory = vec![0.0; delay_memory_len(rate)];
    let mut engine = SynthEngine::new(rate, memory)
        .map_err(|error| format!("Could not build the render engine: {error}"))?;
    engine.apply_patch(patch);
    engine.mod_wheel(controllers.mod_wheel);
    engine.pressure(controllers.aftertouch);

    let total = (duration_s.max(0.0) * rate).ceil() as usize;
    let frame = |time: f32| ((time.max(0.0) * rate).round() as usize).min(total);
    // (frame, velocity or `None` for a note off, note)
    let mut events: Vec<(usize, Option<f32>, u8)> = notes
        .iter()
        .flat_map(|note| {
            [
                (frame(note.start_s), Some(note.velocity), note.note),
                (frame(note.start_s + note.length_s), None, note.note),
            ]
        })
        .collect();
    // At one frame, note offs go first.
    events.sort_by_key(|event| (event.0, event.1.is_some()));

    let mut stereo = vec![0.0_f32; total * 2];
    let mut done = 0;
    for (at, velocity, note) in events {
        engine.process_interleaved(&mut stereo[done * 2..at * 2], 2);
        done = at;
        match velocity {
            Some(velocity) => engine.note_on(note, velocity),
            None => engine.note_off(note),
        }
    }
    engine.process_interleaved(&mut stereo[done * 2..], 2);

    let (left, right) = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[left, right]| (*left, *right))
        .unzip();
    Ok(Rendered {
        left,
        right,
        sample_rate,
        limiter_engaged: false,
        max_voices: 1,
        releases: notes
            .iter()
            .map(|note| note.start_s + note.length_s)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use synth_chimera::{ExciterEngine, ModDestination, ModSlot, ModSource, ResonatorEngine};

    use super::*;

    #[test]
    fn every_exciter_renders_a_sound() {
        let note = RenderNote {
            note: 48,
            velocity: 0.8,
            start_s: 0.0,
            length_s: 0.25,
        };
        for engine in ExciterEngine::ALL {
            let mut patch = Patch::default();
            patch.exciter.engine = engine;
            let rendered = render(&patch, 48_000, &[note], Controllers::default(), 0.5).unwrap();
            let peak = rendered.left.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
            assert!(peak > 0.05, "{engine:?}: {peak}");
        }
    }

    #[test]
    fn the_wheel_and_the_aftertouch_of_a_render_reach_their_routes() {
        let note = RenderNote {
            note: 48,
            velocity: 0.8,
            start_s: 0.0,
            length_s: 0.25,
        };
        for source in [ModSource::ModWheel, ModSource::Aftertouch] {
            let mut patch = Patch::default();
            patch.modulation[0] = ModSlot {
                source,
                destination: ModDestination::Level,
                amount: 1.0,
            };
            let peak = |controllers| {
                let rendered = render(&patch, 48_000, &[note], controllers, 0.3).unwrap();
                rendered.left.iter().fold(0.0_f32, |a, b| a.max(b.abs()))
            };
            let full = Controllers {
                mod_wheel: 1.0,
                aftertouch: 1.0,
            };
            assert_eq!(peak(Controllers::default()), 0.0, "{source:?}");
            assert!(peak(full) > 0.05, "{source:?}");
        }
    }

    #[test]
    fn a_render_is_what_the_engine_plays() {
        let mut patch = Patch::default();
        patch.exciter.engine = ExciterEngine::Saw;
        patch.resonator.engine = ResonatorEngine::Modal;
        patch.resonator.structure = 0.4;
        let note = RenderNote {
            note: 45,
            velocity: 0.8,
            start_s: 0.0,
            length_s: 0.25,
        };

        let rendered = render(&patch, 48_000, &[note], Controllers::default(), 0.5).unwrap();

        // The same, in callbacks as the live app makes them.
        let memory = vec![0.0; delay_memory_len(48_000.0)];
        let mut engine = SynthEngine::new(48_000.0, memory).unwrap();
        engine.apply_patch(&patch);
        engine.note_on(45, 0.8);
        let mut played = Vec::new();
        let mut block = [0.0_f32; 128 * 2];
        while played.len() < 24_000 {
            if played.len() == 12_000 {
                engine.note_off(45);
            }
            let next_event = if played.len() < 12_000 {
                12_000
            } else {
                24_000
            };
            let frames = 128.min(next_event - played.len());
            engine.process_interleaved(&mut block[..frames * 2], 2);
            played.extend(block[..frames * 2].iter().step_by(2).copied());
        }

        assert_eq!(rendered.left, played);
        assert_eq!(rendered.right, played);
        assert!(played.iter().any(|sample| sample.abs() > 0.01));
    }
}
