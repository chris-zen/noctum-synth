//! Offline renders for MCP feedback: a private engine that plays timed notes.
//! It never touches the live engine or the audio device.

use serde_json::{Map, Value, json};

use noctum_core::{
    ControlMessage,
    control::{LayerIndex, LayerTarget, TransportCommand},
    sequencer::PatternBank,
};
use noctum_desktop_core::mcp::{
    analysis::Rendered,
    render::{RenderNote, RenderRequest},
};
use noctum_selkie::{Multi, Synth, delay_memory_len};

use crate::mcp::{
    answer::{values, zone_json},
    sequence,
};

/// A copy of a sound, to render it on another thread and to keep it with an attempt.
#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub program: Multi,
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
            "" => "Selkie".to_owned(),
            name => name.to_owned(),
        }
    }

    /// Plays `request` with this sound, at full volume.
    pub fn render(&self, request: &RenderRequest) -> Result<Rendered, String> {
        render(&self.program, self.sample_rate, request)
    }

    /// Choices of the engine that are no parameters, for the report of an attempt.
    pub fn engine_choices(&self) -> Map<String, Value> {
        Map::new()
    }

    /// The parameters that `after` has different, with both values. With layers, each
    /// is named with its number.
    pub fn changes_to(&self, after: &Self) -> Vec<Value> {
        let (old, new) = (&self.program, &after.program);
        let mut changes = Vec::new();
        if old.count() != new.count() {
            changes.push(json!({ "param": "layers", "from": old.count(), "to": new.count() }));
        }
        let several = old.count().max(new.count()) > 1;
        for (index, (old, new)) in old.layers().iter().zip(new.layers()).enumerate() {
            let name = |key: &str| {
                if several {
                    format!("layer {}: {key}", index + 1)
                } else {
                    key.to_owned()
                }
            };
            let new_values = values(&new.program, None);
            changes.extend(
                values(&old.program, None)
                    .into_iter()
                    .filter(|(key, from)| new_values[key] != *from)
                    .map(|(key, from)| {
                        let to = &new_values[&key];
                        json!({ "param": name(&key), "from": from, "to": to })
                    }),
            );
            if old.zone != new.zone {
                let (from, to) = (zone_json(old.zone), zone_json(new.zone));
                changes.push(json!({ "param": name("zone"), "from": from, "to": to }));
            }
            if old.program.patterns != new.program.patterns {
                let [from, to] = [old, new].map(|side| sequence::describe(&side.program));
                changes.push(json!({ "param": name("sequence"), "from": from, "to": to }));
            }
        }
        changes
    }
}

fn render(multi: &Multi, sample_rate: u32, request: &RenderRequest) -> Result<Rendered, String> {
    let rate = sample_rate as f32;
    let memory = vec![0.0; delay_memory_len(rate)];
    let mut engine = Synth::<_, Box<PatternBank>>::with_patterns(rate, memory)
        .map_err(|error| format!("Could not build the render engine: {error}"))?;
    engine.set_timbre_count(multi.count());
    for (index, layer) in multi.layers().iter().enumerate() {
        engine.set_zone(index, layer.zone);
        engine.apply_timbre_patch(index, &layer.program);
        engine.set_timbre_patterns(index, Some(Box::new(layer.program.patterns.clone())));
    }
    engine.mod_wheel(request.controllers.mod_wheel);
    engine.pressure(request.controllers.aftertouch);

    if request.run_sequencer {
        for index in 0..multi.count() {
            engine.handle_control(ControlMessage::RunSequencer {
                target: LayerTarget::Explicit(LayerIndex(index as u8)),
                command: TransportCommand::Start,
            });
        }
    }

    let notes = &request.notes;
    let total = (request.duration_s.max(0.0) * rate).ceil() as usize;
    let frame = |time: f32| ((time.max(0.0) * rate).round() as usize).min(total);
    // (frame, velocity or `None` for a note off, note)
    let mut events: Vec<(usize, Option<f32>, u8)> = notes
        .iter()
        .flat_map(|note: &RenderNote| {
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
    let mut max_voices = 0;
    for (at, velocity, note) in events {
        engine.process_interleaved(&mut stereo[done * 2..at * 2], 2);
        done = at;
        match velocity {
            Some(velocity) => engine.note_on(note, velocity),
            None => engine.note_off(note),
        }
        max_voices = max_voices.max(engine.active_voice_count());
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
        max_voices,
        releases: notes
            .iter()
            .map(|note| note.start_s + note.length_s)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use noctum_desktop_core::mcp::render::{Controllers, RenderNote, RenderRequest};
    use noctum_selkie::{
        ExciterEngine, ModDestination, ModSlot, ModSource, Patch, ResonatorEngine, Synth,
        delay_memory_len,
    };

    use crate::{
        mcp::render::{RenderSnapshot, render},
        test_engine::with_note,
    };

    #[test]
    fn every_exciter_renders_a_sound() {
        for engine in ExciterEngine::ALL {
            let mut patch = Patch::default();
            patch.exciter.engine = engine;
            let rendered = render(&patch.into(), 48_000, &one_note(48, 0.5)).unwrap();
            let peak = rendered.left.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
            assert!(peak > 0.05, "{engine:?}: {peak}");
        }
    }

    #[test]
    fn the_wheel_and_the_aftertouch_of_a_render_reach_their_routes() {
        for source in [ModSource::ModWheel, ModSource::Aftertouch] {
            let mut patch = Patch::default();
            patch.modulation[0] = ModSlot {
                enabled: true,
                source,
                destination: ModDestination::Level,
                amount: 1.0,
            };
            let peak = |controllers| {
                let request = RenderRequest {
                    controllers,
                    ..one_note(48, 0.3)
                };
                let rendered = render(&patch.into(), 48_000, &request).unwrap();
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

        let rendered = render(&patch.into(), 48_000, &one_note(45, 0.5)).unwrap();

        // The same, in callbacks as the live app makes them.
        let memory = vec![0.0; delay_memory_len(48_000.0)];
        let mut engine = Synth::new(48_000.0, memory).unwrap();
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

    #[test]
    fn a_render_plays_the_pattern_only_if_asked_to() {
        let program = with_note(48, 2);
        let peak = |run_sequencer| {
            let request = RenderRequest {
                notes: Vec::new(),
                run_sequencer,
                ..one_note(48, 1.0)
            };
            let rendered = render(&program.clone().into(), 48_000, &request).unwrap();
            rendered.left.iter().fold(0.0_f32, |a, b| a.max(b.abs()))
        };
        assert_eq!(peak(false), 0.0);
        assert!(peak(true) > 0.05);
    }

    #[test]
    fn a_change_is_listed_with_both_values() {
        let before = snapshot("Bass/008-BASS-Round Bass");
        let mut after = before.clone();
        after.program.layer_mut(0).program.resonator.damping = 0.5;
        after.program.layer_mut(0).program.play.legato = true;
        let changes = before.changes_to(&after);
        let listed: Vec<String> = changes.iter().map(ToString::to_string).collect();
        assert_eq!(
            listed,
            [
                r#"{"from":false,"param":"play_legato","to":true}"#,
                r#"{"from":0.35,"param":"resonator_damping","to":0.5}"#,
            ]
        );
    }

    #[test]
    fn a_file_is_named_after_the_patch() {
        assert_eq!(
            snapshot("Bass/008-BASS-Round Bass").file_name(),
            "Bass-008-BASS-Round-Bass"
        );
        assert_eq!(snapshot("").file_name(), "Selkie");
    }

    fn snapshot(name: &str) -> RenderSnapshot {
        RenderSnapshot {
            program: Default::default(),
            name: name.to_owned(),
            sample_rate: 48_000,
        }
    }

    /// A note of a quarter of a second at the start.
    fn one_note(note: u8, duration_s: f32) -> RenderRequest {
        RenderRequest {
            notes: vec![RenderNote {
                note,
                velocity: 0.8,
                start_s: 0.0,
                length_s: 0.25,
            }],
            duration_s,
            run_sequencer: false,
            controllers: Controllers::default(),
        }
    }
}
