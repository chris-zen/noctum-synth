//! Offline renders for MCP feedback.
//!
//! A render runs a private `noctum-hesper` engine configured like the live app,
//! plays timed notes (and optionally the sequencers), and returns the stereo
//! output. It never touches the live audio engine or the audio device.

use serde_json::{Map, Value, json};

use noctum_core::{
    MeasuredBankId, VOICE_PACKS,
    dsp::{BandlimitingMethod, FilterOversampling, FilterType},
};
use noctum_hesper::instrument::{
    ControlMessage, GlobalParam, LayerId, LayerMode, LayerTarget, Program, ProgramPatterns,
    ReverbAlgorithm, SourceEngineKind, SynthEngineWithMemory, TransportCommand,
};
use noctum_parallel::ParallelEngine;

use noctum_desktop_core::mcp::{
    analysis::Rendered,
    render::{RenderNote, RenderRequest},
};

use crate::{
    mcp::params::{layer_params, modulation_routes},
    patch_store::patch_filename,
    render_threads::RenderThreads,
};

/// Frames per engine call, like a small audio callback.
const BLOCK_FRAMES: usize = 48;
/// Effects delay memory per layer, in seconds of stereo audio.
const EFFECT_SECONDS_PER_LAYER: usize = 6;

type RenderEngine = SynthEngineWithMemory<Vec<f32>, { VOICE_PACKS }, 2, Box<ProgramPatterns>>;

/// Everything an offline render needs to sound like the live app.
#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub patch: Program,
    pub name: String,
    pub edit_layer: LayerId,
    pub filter_type: FilterType,
    pub filter_oversampling: FilterOversampling,
    pub reverb_algorithm: ReverbAlgorithm,
    pub source_engine: SourceEngineKind,
    pub blep_method: BandlimitingMethod,
    pub measured_bank: MeasuredBankId,
    pub sample_rate: u32,
    pub render_threads: RenderThreads,
}

impl RenderSnapshot {
    /// The name as part of a file name.
    pub fn file_name(&self) -> String {
        patch_filename(&self.name)
    }

    /// Plays `request` with this sound and these settings. The engine needs a deep
    /// stack, about 32 MB of it.
    pub fn render(&self, request: &RenderRequest) -> Result<Rendered, String> {
        render(self, request)
    }

    /// Choices of the engine that are no parameters, for the report of an attempt.
    pub fn engine_choices(&self) -> Map<String, Value> {
        let model = self.filter_type.name();
        Map::from_iter([("filter_model".to_owned(), model.into())])
    }

    /// The parameters that `after` has different, with both values.
    pub fn changes_to(&self, after: &Self) -> Vec<Value> {
        let mut changed = Vec::new();
        for (id, name) in [(LayerId::A, "A"), (LayerId::B, "B")] {
            let old_layer = self.patch.layer(id);
            let new_layer = after.patch.layer(id);
            let new = layer_params(new_layer, None);
            for (key, old) in layer_params(old_layer, None) {
                if new.get(&key) != Some(&old) {
                    changed.push(json!({
                        "layer": name, "param": key, "from": old, "to": new.get(&key),
                    }));
                }
            }
            let routes = (modulation_routes(old_layer), modulation_routes(new_layer));
            if routes.0 != routes.1 {
                changed.push(json!({
                    "layer": name, "param": "modulation", "from": routes.0, "to": routes.1,
                }));
            }
        }
        changed
    }
}

fn render(snapshot: &RenderSnapshot, request: &RenderRequest) -> Result<Rendered, String> {
    let sample_rate = snapshot.sample_rate;
    let rate = sample_rate as f32;
    let effects = vec![0.0; 2 * 2 * EFFECT_SECONDS_PER_LAYER * sample_rate as usize];
    let mut engine = RenderEngine::new_with_effects_memory(rate, effects)
        .map_err(|error| format!("Could not build the render engine: {error:?}"))?;
    engine.handle_control(GlobalParam::ReverbAlgorithm(snapshot.reverb_algorithm));
    engine.set_filter_type(snapshot.filter_type);
    engine.set_filter_oversampling(snapshot.filter_oversampling);
    engine.set_source_engine(snapshot.source_engine);
    engine.set_blep_method(snapshot.blep_method);
    engine.set_measured_bank(snapshot.measured_bank);
    let Program { patch, patterns } = snapshot.patch.clone();
    engine.apply_patch_with_patterns(patch, Box::new(patterns));
    engine.handle_control(ControlMessage::SetEditLayer(snapshot.edit_layer.into()));
    // At rest they send nothing, as an instrument whose wheel nobody touched.
    if request.controllers.mod_wheel > 0.0 {
        let value = request.controllers.mod_wheel;
        engine.handle_control(ControlMessage::ModWheel { value });
    }
    if request.controllers.aftertouch > 0.0 {
        let value = request.controllers.aftertouch;
        engine.handle_control(ControlMessage::Pressure { value });
    }
    if request.run_sequencer {
        for layer in audible_layers(snapshot.patch.mode, snapshot.edit_layer) {
            engine.handle_control(ControlMessage::RunSequencer {
                target: LayerTarget::Explicit(layer.into()),
                command: TransportCommand::Start,
            });
        }
    }

    let mut engine =
        ParallelEngine::with_pool(engine, snapshot.render_threads.start_offline_pool()?);

    let total_frames = (request.duration_s.max(0.0) * rate).ceil() as usize;
    let events = note_events(&request.notes, rate);
    let mut next_event = 0;
    let mut left = Vec::with_capacity(total_frames);
    let mut right = Vec::with_capacity(total_frames);
    let mut buffer = [0.0f32; BLOCK_FRAMES * 2];
    let mut limiter_engaged = false;
    let mut max_voices = 0;
    let mut frame = 0;
    while frame < total_frames {
        while let Some(event) = events.get(next_event).filter(|event| event.frame <= frame) {
            match event.kind {
                EventKind::On(velocity) => engine.note_on(event.note, velocity),
                EventKind::Off => engine.note_off(event.note),
            }
            next_event += 1;
        }
        let frames = BLOCK_FRAMES.min(total_frames - frame);
        let block = &mut buffer[..frames * 2];
        block.fill(0.0);
        engine.process_interleaved(block, 2);
        for [sample_left, sample_right] in block.as_chunks::<2>().0 {
            left.push(*sample_left);
            right.push(*sample_right);
        }
        limiter_engaged |= engine.output_limiter_engaged();
        max_voices = max_voices.max(engine.active_voice_count());
        frame += frames;
    }
    Ok(Rendered {
        left,
        right,
        sample_rate,
        limiter_engaged,
        max_voices,
        releases: request
            .notes
            .iter()
            .map(|note| note.start_s + note.length_s)
            .collect(),
    })
}

#[derive(Debug, Clone, Copy)]
enum EventKind {
    On(f32),
    Off,
}

#[derive(Debug, Clone, Copy)]
struct NoteEvent {
    frame: usize,
    note: u8,
    kind: EventKind,
}

/// Note-ons and note-offs in time order; at equal times offs come first so a
/// repeated note retriggers.
fn note_events(notes: &[RenderNote], rate: f32) -> Vec<NoteEvent> {
    let to_frame = |seconds: f32| (seconds.max(0.0) * rate).round() as usize;
    let mut events: Vec<NoteEvent> = notes
        .iter()
        .flat_map(|note| {
            [
                NoteEvent {
                    frame: to_frame(note.start_s),
                    note: note.note,
                    kind: EventKind::On(note.velocity.clamp(0.01, 1.0)),
                },
                NoteEvent {
                    frame: to_frame(note.start_s + note.length_s.max(0.0)),
                    note: note.note,
                    kind: EventKind::Off,
                },
            ]
        })
        .collect();
    events.sort_by_key(|event| (event.frame, matches!(event.kind, EventKind::On(_))));
    events
}

fn audible_layers(mode: LayerMode, edit_layer: LayerId) -> Vec<LayerId> {
    match mode {
        LayerMode::Normal => vec![edit_layer],
        LayerMode::Stack | LayerMode::Split => vec![LayerId::A, LayerId::B],
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::{
        MeasuredBankId,
        dsp::{BandlimitingMethod, FilterOversampling, FilterType},
    };
    use noctum_hesper::instrument::{
        EnvId, EnvParam, HesperParam, LayerId, ParamId, Program, ReverbAlgorithm, SourceEngineKind,
        VoiceParam, stress::Torture,
    };

    use noctum_desktop_core::mcp::render::{Controllers, RenderNote, RenderRequest};

    use crate::{
        mcp::render::{EventKind, RenderSnapshot, note_events, render},
        render_threads::RenderThreads,
    };

    #[test]
    fn default_patch_renders_sound_then_silence() {
        let mut short_release = snapshot();
        short_release
            .patch
            .layer_a
            .set_param(ParamId::Env(EnvId::Amp, EnvParam::Release), 0.05);
        let rendered = run_on_big_stack(move || {
            render(
                &short_release,
                &RenderRequest {
                    notes: vec![RenderNote {
                        note: 60,
                        velocity: 0.8,
                        start_s: 0.0,
                        length_s: 0.3,
                    }],
                    duration_s: 1.5,
                    run_sequencer: false,
                    controllers: Controllers::default(),
                },
            )
            .unwrap()
        });
        assert_eq!(rendered.left.len(), 72_000);
        assert!(rendered.left.iter().all(|sample| sample.is_finite()));
        let early = rms(&rendered.left[4_800..14_400]);
        let late = rms(&rendered.left[67_200..]);
        assert!(early > 0.01, "note is audible: {early}");
        assert!(late < early * 0.1, "release decays: {late} vs {early}");
        assert!(rendered.max_voices >= 1);
    }

    #[test]
    fn the_same_request_renders_the_same_samples() {
        let render_once = || {
            run_on_big_stack(|| {
                let mut noisy = snapshot();
                let layer = &mut noisy.patch.layer_a;
                layer.set_param(ParamId::hesper(HesperParam::NoiseLevel), 0.5);
                layer.set_param(ParamId::Voice(VoiceParam::UnisonEnabled), 1.0);
                render(
                    &noisy,
                    &RenderRequest {
                        notes: vec![RenderNote {
                            note: 48,
                            velocity: 0.8,
                            start_s: 0.0,
                            length_s: 0.4,
                        }],
                        duration_s: 0.6,
                        run_sequencer: false,
                        controllers: Controllers::default(),
                    },
                )
                .unwrap()
            })
        };
        let (first, second) = (render_once(), render_once());
        assert_eq!(first.left, second.left);
        assert_eq!(first.right, second.right);
    }

    #[test]
    fn every_thread_count_renders_the_serial_samples() {
        let play = |threads| {
            run_on_big_stack(move || {
                let torture = Torture::for_build();
                let mut snapshot = snapshot();
                snapshot.patch = torture.patch().into();
                snapshot.filter_type = torture.filter;
                snapshot.reverb_algorithm = torture.reverb;
                snapshot.render_threads = RenderThreads::fixed(threads);
                let notes = (0..8)
                    .map(|index| RenderNote {
                        note: 40 + 3 * index,
                        velocity: 0.8,
                        start_s: 0.0,
                        length_s: 0.2,
                    })
                    .collect();
                render(
                    &snapshot,
                    &RenderRequest {
                        notes,
                        duration_s: 0.4,
                        run_sequencer: true,
                        controllers: Controllers::default(),
                    },
                )
                .unwrap()
            })
        };

        let serial = play(1);
        assert!(rms(&serial.left) > 0.001);
        for threads in 2..=4 {
            let parallel = play(threads);
            assert!(parallel.left == serial.left, "{threads} threads, left");
            assert!(parallel.right == serial.right, "{threads} threads, right");
        }
    }

    #[test]
    fn note_offs_sort_before_ons_at_the_same_time() {
        let notes = [
            RenderNote {
                note: 60,
                velocity: 1.0,
                start_s: 0.0,
                length_s: 0.5,
            },
            RenderNote {
                note: 60,
                velocity: 1.0,
                start_s: 0.5,
                length_s: 0.5,
            },
        ];
        let events = note_events(&notes, 1000.0);
        let frames: Vec<usize> = events.iter().map(|event| event.frame).collect();
        assert_eq!(frames, vec![0, 500, 500, 1000]);
        assert!(matches!(events[1].kind, EventKind::Off));
    }

    fn snapshot() -> RenderSnapshot {
        RenderSnapshot {
            reverb_algorithm: ReverbAlgorithm::default(),
            patch: Program::default(),
            name: "test".into(),
            edit_layer: LayerId::A,
            filter_type: FilterType::default(),
            filter_oversampling: FilterOversampling::Auto,
            source_engine: SourceEngineKind::default_engine(),
            blep_method: BandlimitingMethod::ALL[0],
            measured_bank: MeasuredBankId::ALL[0].1,
            sample_rate: 48_000,
            render_threads: RenderThreads::AUTO,
        }
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32).sqrt()
    }

    fn run_on_big_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(work)
            .unwrap()
            .join()
            .unwrap()
    }
}
