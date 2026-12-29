//! Offline renders for MCP feedback: a private engine that plays timed notes.
//! It never touches the live engine or the audio device.

use serde_json::{Map, Value, json};

use noctum_core::control::TransportCommand;
use noctum_core::sequencer::PatternBank;
use noctum_desktop_core::mcp::{
    analysis::Rendered,
    render::{RenderNote, RenderRequest},
};
use noctum_talos::{Program, Synth, effects_memory_len};

use crate::mcp::{answer::values, sequence};

/// A copy of a program, to render it on another thread and to keep it with an attempt.
#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub program: Program,
    /// What the patch or buffer is called. The live one may have no name.
    pub name: String,
    pub sample_rate: u32,
}

impl RenderSnapshot {
    /// The name as part of a file name.
    pub fn file_name(&self) -> String {
        let name = self.name.chars();
        let name: String = name
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        match name.trim_matches('-') {
            "" => "Talos".to_owned(),
            name => name.to_owned(),
        }
    }

    /// Plays `request` with this kit, at full volume. Its wheel and aftertouch mean
    /// nothing to drums.
    pub fn render(&self, request: &RenderRequest) -> Result<Rendered, String> {
        render(&self.program, self.sample_rate, request)
    }

    /// Choices of the engine that are no parameters, for the report of an attempt.
    pub fn engine_choices(&self) -> Map<String, Value> {
        Map::new()
    }

    /// The parameters that `after` has different, with both values.
    pub fn changes_to(&self, after: &Self) -> Vec<Value> {
        let (old, new) = (&self.program, &after.program);
        let new_values = values(&new.kit, None);
        let mut changes: Vec<_> = values(&old.kit, None)
            .into_iter()
            .filter(|(key, from)| new_values[key] != *from)
            .map(|(key, from)| json!({ "param": key, "from": from, "to": new_values[&key] }))
            .collect();
        if old.patterns != new.patterns {
            let [from, to] = [old, new].map(sequence::describe);
            changes.push(json!({ "param": "sequence", "from": from, "to": to }));
        }
        changes
    }
}

fn render(
    program: &Program,
    sample_rate: u32,
    request: &RenderRequest,
) -> Result<Rendered, String> {
    let rate = sample_rate as f32;
    let memory = vec![0.0; effects_memory_len(rate)];
    let mut engine = Synth::<_, Box<PatternBank>>::with_patterns(rate, memory)
        .map_err(|error| format!("Could not build the render engine: {error}"))?;
    engine.set_kit(&program.kit);
    engine.set_patterns(Some(Box::new(program.patterns.clone())));
    if request.run_sequencer {
        engine.run_patterns(TransportCommand::Start);
    }

    let total = (request.duration_s.max(0.0) * rate).ceil() as usize;
    let frame = |time: f32| ((time.max(0.0) * rate).round() as usize).min(total);
    let mut hits: Vec<(usize, &RenderNote)> = request
        .notes
        .iter()
        .map(|note| (frame(note.start_s), note))
        .collect();
    hits.sort_by_key(|(at, _)| *at);

    let mut stereo = vec![0.0_f32; total * 2];
    let mut done = 0;
    let mut max_voices = 0;
    for (at, note) in hits {
        engine.process_interleaved(&mut stereo[done * 2..at * 2], 2);
        done = at;
        engine.note_on(note.note, note.velocity);
        max_voices = max_voices.max(engine.active_voice_count());
    }
    engine.process_interleaved(&mut stereo[done * 2..], 2);

    let frames = stereo.as_chunks::<2>().0.iter();
    let (left, right) = frames.map(|[left, right]| (*left, *right)).unzip();
    Ok(Rendered {
        left,
        right,
        sample_rate,
        limiter_engaged: false,
        max_voices,
        // A drum has no release, but what looks at notes wants their ends.
        releases: request
            .notes
            .iter()
            .map(|note| note.start_s + note.length_s)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use noctum_desktop_core::mcp::render::Controllers;
    use noctum_talos::{FACTORY_KITS, Model};

    use crate::test_engine::{test_engine, with_hit};

    use super::*;

    #[test]
    fn every_model_renders_what_the_engine_plays() {
        for model in Model::ALL {
            let mut program = Program::default();
            program.kit.voices[0].change_model(model);
            let rendered = render(&program, 48_000, &hits(&[36], false)).unwrap();
            assert!(peak(&rendered) > 0.02, "{model:?}: {}", peak(&rendered));
            assert_eq!(rendered.max_voices, 1);

            let mut engine = test_engine();
            engine.set_kit(&program.kit);
            engine.note_on(36, 0.8);
            let mut played = vec![0.0; rendered.left.len() * 2];
            for block in played.chunks_mut(256) {
                engine.process_interleaved(block, 2);
            }
            let left: Vec<_> = played.iter().step_by(2).copied().collect();
            assert_eq!(rendered.left, left, "{model:?}");
        }
    }

    #[test]
    fn a_render_plays_the_pattern_only_if_asked_to() {
        let program = with_hit(0, 2);
        let of = |runs| peak(&render(&program, 48_000, &hits(&[], runs)).unwrap());
        assert_eq!(of(false), 0.0);
        assert!(of(true) > 0.05);
    }

    #[test]
    fn a_change_is_listed_with_both_values() {
        let before = snapshot("Factory/Club");
        let mut after = before.clone();
        after.program.kit.voices[0].mute = true;
        let changes = before.changes_to(&after);
        assert_eq!(
            changes,
            [json!({ "param": "voice_1_mute", "from": false, "to": true })]
        );
        after.program.patterns = FACTORY_KITS[0].program().patterns;
        assert_eq!(before.changes_to(&after)[1]["param"], "sequence");
        assert_eq!(before.file_name(), "Factory-Club");
        assert_eq!(snapshot("").file_name(), "Talos");
    }

    fn snapshot(name: &str) -> RenderSnapshot {
        RenderSnapshot {
            program: Program::default(),
            name: name.to_owned(),
            sample_rate: 48_000,
        }
    }

    fn peak(rendered: &Rendered) -> f32 {
        let samples = rendered.left.iter().chain(&rendered.right);
        samples.fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
    }

    fn hits(notes: &[u8], run_sequencer: bool) -> RenderRequest {
        let notes = notes.iter().map(|&note| RenderNote {
            note,
            velocity: 0.8,
            start_s: 0.0,
            length_s: 0.1,
        });
        RenderRequest {
            notes: notes.collect(),
            duration_s: 1.0,
            run_sequencer,
            controllers: Controllers::default(),
        }
    }
}
