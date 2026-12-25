//! Offline renders for MCP feedback.
//!
//! A render runs a private `synth-prophet` engine configured like the live app,
//! plays timed notes (and optionally the sequencers), and returns the stereo
//! output. It never touches the live audio engine or the audio device.

use std::path::PathBuf;

use synth_core::VOICE_PACKS;
use synth_parallel::ParallelEngine;
use synth_prophet::rev2::{
    ControlMessage, GlobalParam, LayerId, LayerMode, LayerTarget, Program, ProgramPatterns,
    SynthEngineWithMemory, TransportCommand,
};

use synth_desktop_core::mcp::analysis::Rendered;

use crate::{config::app_dir, mcp::bridge::RenderSnapshot};

/// Frames per engine call, like a small audio callback.
const BLOCK_FRAMES: usize = 48;
/// Effects delay memory per layer, in seconds of stereo audio.
const EFFECT_SECONDS_PER_LAYER: usize = 6;
/// The engine needs a deep stack; tokio workers do not have one.
const RENDER_STACK_BYTES: usize = 32 * 1024 * 1024;
/// WAV captures kept on disk; older ones are deleted.
const KEPT_CAPTURES: usize = 20;

type RenderEngine = SynthEngineWithMemory<Vec<f32>, { VOICE_PACKS }, 2, Box<ProgramPatterns>>;

/// A note to play during a render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderNote {
    pub note: u8,
    /// 0..1.
    pub velocity: f32,
    pub start_s: f32,
    pub length_s: f32,
}

/// What to play and for how long.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderRequest {
    pub notes: Vec<RenderNote>,
    pub duration_s: f32,
    /// Starts the sequencers of the audible layers at time zero.
    pub run_sequencer: bool,
}

/// Renders on a thread with a large stack and waits for the result.
pub async fn render_async(
    snapshot: RenderSnapshot,
    request: RenderRequest,
) -> Result<Rendered, String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("mcp-render".into())
        .stack_size(RENDER_STACK_BYTES)
        .spawn(move || {
            let _ = sender.send(render(&snapshot, &request));
        })
        .map_err(|error| format!("Could not start the render thread: {error}"))?;
    receiver
        .await
        .map_err(|_| "The render thread stopped unexpectedly".to_owned())?
}

/// Renders `request` with the sound and engine settings in `snapshot`.
pub fn render(snapshot: &RenderSnapshot, request: &RenderRequest) -> Result<Rendered, String> {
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

/// Saves `rendered` as a 32-bit float WAV under the app's captures folder.
pub fn save_wav(rendered: &Rendered, label: &str) -> Result<PathBuf, String> {
    let dir = app_dir()
        .map(|dir| dir.join("captures"))
        .ok_or("No configuration folder for captures")?;
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or_default();
    let path = dir.join(format!(
        "{stamp}-{}.wav",
        crate::patch_store::patch_filename(label)
    ));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rendered.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).map_err(|error| error.to_string())?;
    for (left, right) in rendered.left.iter().zip(&rendered.right) {
        writer
            .write_sample(*left)
            .map_err(|error| error.to_string())?;
        writer
            .write_sample(*right)
            .map_err(|error| error.to_string())?;
    }
    writer.finalize().map_err(|error| error.to_string())?;
    prune_captures(&dir);
    Ok(path)
}

fn prune_captures(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut wavs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "wav"))
        .collect();
    // Names start with a millisecond timestamp, so they sort oldest first.
    wavs.sort();
    let excess = wavs.len().saturating_sub(KEPT_CAPTURES);
    for path in &wavs[..excess] {
        let _ = std::fs::remove_file(path);
    }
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
    use synth_core::{
        MeasuredBankId,
        dsp::{BandlimitingMethod, FilterOversampling, FilterType},
    };
    use synth_prophet::rev2::{
        EnvId, EnvParam, LayerId, ParamId, Program, Rev2Param, ReverbAlgorithm, SourceEngineKind,
        VoiceParam, stress::Torture,
    };

    use crate::{
        mcp::{
            bridge::RenderSnapshot,
            render::{EventKind, RenderNote, RenderRequest, note_events, render},
        },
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
                layer.set_param(ParamId::rev2(Rev2Param::NoiseLevel), 0.5);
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
