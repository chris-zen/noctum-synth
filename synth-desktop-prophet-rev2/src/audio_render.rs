//! The Prophet Rev2 side of the audio callback.
//!
//! [`start_audio`] hands the device and stream handling in [`synth_desktop_core::audio`] a
//! render closure that owns the synth engine on the audio thread, drains the
//! control queue, mixes in captured input, and reports spectrum blocks and
//! timing metrics back to the UI.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use synth_core::{
    VOICE_PACKS,
    dsp::{FilterOversampling, FilterType},
    midi::clock::MidiClockStatus,
};
use synth_parallel::ParallelEngine;
use synth_prophet::rev2::{GlobalParam, ProgramPatterns, SynthEngineWithMemory};

use synth_desktop_core::audio::{
    self, AudioBuffers, RenderSetup, capture_analysis_chunks, consume_input, log_audio,
};

use crate::{
    engine::{
        AudioCommand, AudioMetrics, SequencerPlaybackStatus, SynthEngineAudio, SynthEngineBridge,
        rebind_audio_channels,
    },
    render_threads::RenderThreads,
};

/// Effect memory of each layer, in seconds of samples.
const EFFECT_SECONDS_PER_LAYER: usize = 12;

/// Engine choices the render closure is built from at every (re)start.
#[derive(Clone, Copy)]
pub struct EngineOptions {
    pub filter_oversampling: FilterOversampling,
    pub filter_type: FilterType,
    pub render_threads: RenderThreads,
}

pub type AudioConfig = audio::AudioConfig<EngineOptions>;
pub type AudioManager = audio::AudioManager<EngineOptions>;

/// Starts the audio thread with the Rev2 engine as its render closure.
pub fn start_audio(
    bridge: SynthEngineBridge,
    engine_audio: SynthEngineAudio,
    initial: AudioConfig,
) -> AudioManager {
    AudioManager::start(
        engine_audio,
        initial,
        move || rebind_audio_channels(&bridge),
        |engine_audio, setup, options| {
            let mut renderer = Renderer::new(engine_audio, setup, options)?;
            Ok(move |buffers: &mut AudioBuffers<'_>| renderer.render(buffers))
        },
    )
}

type Engine = SynthEngineWithMemory<Box<[f32]>, VOICE_PACKS, 2, Box<ProgramPatterns>>;

/// Renders the synth on the audio thread, mixes in captured input, and reports
/// spectrum blocks and timing metrics back to the UI.
///
/// The callback's thread belongs to the audio system. It is the conductor of
/// the engine's workers, which take over its real-time constraint.
struct Renderer {
    engine_audio: SynthEngineAudio,
    engine: ParallelEngine<Engine>,
    /// Frames of the callback whose constraint the workers have; 0 before the
    /// first.
    followed_frames: usize,
    timing: AudioTiming,
    input_enabled: Arc<AtomicBool>,
    analysis_enabled: Arc<AtomicBool>,
    sample_rate: f32,
    last_midi_clock_status: MidiClockStatus,
    last_layer_playback_status: synth_prophet::rev2::LayerPlaybackStatus,
    last_sequencer_playback: [SequencerPlaybackStatus; 2],
    analysis_frame_position: u64,
}

impl Renderer {
    fn new(
        engine_audio: SynthEngineAudio,
        setup: &RenderSetup,
        EngineOptions {
            filter_oversampling,
            filter_type,
            render_threads,
        }: &EngineOptions,
    ) -> Result<Self, String> {
        let sample_rate = setup.sample_rate;
        let (filter_oversampling, filter_type) = (*filter_oversampling, *filter_type);
        let input_enabled = engine_audio.input_enabled.clone();
        let analysis_enabled = engine_audio.analysis_enabled.clone();
        // The effects use two seconds per layer; the rest is room for the
        // convolution reverb's response. Heap storage avoids a large
        // audio-thread stack object at high host sample rates.
        let effects_memory =
            vec![0.0; sample_rate.max(1.0) as usize * 2 * EFFECT_SECONDS_PER_LAYER]
                .into_boxed_slice();
        let mut engine = Engine::new_with_effects_memory(sample_rate, effects_memory)
            .map_err(|error| format!("Invalid synth effects-memory layout: {error:?}"))?;
        engine.set_filter_oversampling(filter_oversampling);
        engine.set_filter_type(filter_type);
        log_audio(format!(
            "Filter oversampling: {:?} ({}x)",
            filter_oversampling,
            filter_oversampling.factor(sample_rate)
        ));
        let engine = ParallelEngine::with_pool(
            engine,
            render_threads.start_live_pool(setup.workgroup.clone())?,
        );
        log_audio(format!("Render threads: {}", engine.pool().threads()));
        let last_midi_clock_status = engine.midi_clock_status();
        let last_layer_playback_status = engine.playback_status();
        Ok(Self {
            engine_audio,
            engine,
            followed_frames: 0,
            timing: AudioTiming::default(),
            input_enabled,
            analysis_enabled,
            sample_rate,
            last_midi_clock_status,
            last_layer_playback_status,
            last_sequencer_playback: [SequencerPlaybackStatus::default(); 2],
            analysis_frame_position: 0,
        })
    }

    /// Fills one interleaved output buffer: drains control messages, renders the
    /// synth, mixes in any input, plays the result on the selected output pair,
    /// and publishes spectrum/timing feedback.
    fn render(&mut self, buffers: &mut AudioBuffers<'_>) {
        let callback_start = Instant::now();
        let frames = buffers.frames();
        let deadline = Duration::from_secs_f64(frames as f64 / self.sample_rate as f64);

        // The constraint is sized to the callback, so a new size brings a new
        // one. Should the system refuse, the workers render as they are.
        if frames != self.followed_frames {
            let _ = self.engine.follow_conductor();
            self.followed_frames = frames;
        }

        // Oversampling can be changed from the settings UI in bursts. Apply
        // only the last requested mode per callback so the audio thread does
        // not repeatedly clear decimator state while rendering.
        let mut pending_oversampling = None;
        let mut pending_filter_type = None;

        self.engine_audio.control.drain(|command| match command {
            AudioCommand::Program(patch, patterns) => {
                self.engine.change_program_with_patterns(patch, patterns);
                // Several changes may come in one callback.
                while let Some(used) = self.engine.take_used_patterns() {
                    self.engine_audio.feedback.return_patterns(used);
                }
            }
            AudioCommand::LayerProgram(layer, patch, patterns) => {
                self.engine.change_layer_program(layer, &patch, patterns);
                while let Some(used) = self.engine.take_used_patterns() {
                    self.engine_audio.feedback.return_patterns(used);
                }
            }
            AudioCommand::Control(message) => match GlobalParam::from_message(&message) {
                Some(GlobalParam::FilterOversampling(oversampling)) => {
                    pending_oversampling = Some(oversampling);
                }
                Some(GlobalParam::FilterType(filter_type)) => {
                    pending_filter_type = Some(filter_type);
                }
                _ => self.engine.handle_control(message),
            },
            AudioCommand::OnChannel(channel, message) => {
                self.engine.handle_channel_control(channel, message);
            }
        });

        if let Some(oversampling) = pending_oversampling {
            self.engine.set_filter_oversampling(oversampling);
        }
        if let Some(filter_type) = pending_filter_type {
            self.engine.set_filter_type(filter_type);
        }

        let render_start = Instant::now();
        // The mix is rendered at the front of the buffer, then spread onto the
        // device's channels.
        let mix_channels = buffers.mix_channels();
        let (mix, input) = buffers.mix_and_input();
        self.engine.process_interleaved(mix, mix_channels);
        let analysis_enabled = self.analysis_enabled.load(Ordering::Relaxed);
        if analysis_enabled {
            capture_analysis_chunks(
                mix,
                input,
                mix_channels,
                frames,
                self.input_enabled.load(Ordering::Relaxed),
                self.analysis_frame_position,
                |block| self.engine_audio.feedback.push_audio_block(block),
            );
        } else if let Some(consumer) = input {
            consume_input(
                mix,
                consumer,
                mix_channels,
                frames,
                self.input_enabled.load(Ordering::Relaxed),
                None,
            );
        }
        buffers.route_output();
        self.analysis_frame_position = self.analysis_frame_position.wrapping_add(frames as u64);
        let render_elapsed = render_start.elapsed();

        self.engine_audio
            .feedback
            .set_active_voices(self.engine.active_voice_count());

        while let Some(used) = self.engine.take_used_patterns() {
            self.engine_audio.feedback.return_patterns(used);
        }

        while let Some(key) = self.engine.pop_recorded_key() {
            if !self.engine_audio.feedback.push_recorded_key(key) {
                break;
            }
        }

        let clock_status = self.engine.midi_clock_status();
        if clock_status != self.last_midi_clock_status
            && self.engine_audio.feedback.push_midi_clock(clock_status)
        {
            self.last_midi_clock_status = clock_status;
        }

        let layer_playback_status = self.engine.playback_status();
        if layer_playback_status != self.last_layer_playback_status
            && self
                .engine_audio
                .feedback
                .push_layer_playback(layer_playback_status)
        {
            self.last_layer_playback_status = layer_playback_status;
        }

        for (index, layer) in [
            synth_prophet::rev2::LayerId::A,
            synth_prophet::rev2::LayerId::B,
        ]
        .into_iter()
        .enumerate()
        {
            let status = SequencerPlaybackStatus {
                running: self.engine.sequencer_running(layer),
                pattern: self.engine.pattern_position(layer),
                recording: self.engine.pattern_recording(layer),
            };
            if status != self.last_sequencer_playback[index]
                && self
                    .engine_audio
                    .feedback
                    .push_sequencer_playback(layer, status)
            {
                self.last_sequencer_playback[index] = status;
            }
        }

        if let Some(metrics) =
            self.timing
                .record(callback_start.elapsed(), render_elapsed, deadline)
        {
            self.engine_audio.feedback.push_metrics(metrics);
        }
    }
}

/// Accumulates callback/render timing and emits an [`AudioMetrics`] snapshot
/// roughly once per second.
#[derive(Default)]
struct AudioTiming {
    callbacks: u64,
    overruns: u64,
    render_overruns: u64,
    callback_total: Duration,
    render_total: Duration,
    callback_max: Duration,
    render_max: Duration,
    last_report: Option<Instant>,
}

impl AudioTiming {
    fn record(
        &mut self,
        callback_elapsed: Duration,
        render_elapsed: Duration,
        deadline: Duration,
    ) -> Option<AudioMetrics> {
        self.callbacks += 1;
        self.callback_total += callback_elapsed;
        self.render_total += render_elapsed;
        self.callback_max = self.callback_max.max(callback_elapsed);
        self.render_max = self.render_max.max(render_elapsed);

        if callback_elapsed > deadline {
            self.overruns += 1;
        }
        if render_elapsed > deadline {
            self.render_overruns += 1;
        }

        let now = Instant::now();
        let last_report = self.last_report.get_or_insert(now);
        if now.duration_since(*last_report) < Duration::from_secs(1) {
            return None;
        }

        let callbacks = self.callbacks.max(1);
        let metrics = AudioMetrics {
            deadline_ms: deadline.as_secs_f64() * 1_000.0,
            callback_avg_ms: self.callback_total.as_secs_f64() * 1_000.0 / callbacks as f64,
            callback_max_ms: self.callback_max.as_secs_f64() * 1_000.0,
            render_avg_ms: self.render_total.as_secs_f64() * 1_000.0 / callbacks as f64,
            render_max_ms: self.render_max.as_secs_f64() * 1_000.0,
            overruns: self.overruns,
            render_overruns: self.render_overruns,
            callbacks,
        };

        *self = Self {
            last_report: Some(now),
            ..Self::default()
        };

        Some(metrics)
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use synth_core::dsp::{FilterOversampling, FilterType};
    use synth_desktop_core::{
        audio::{AudioBuffers, MAX_AUDIO_BUF, RenderSetup},
        library::LibraryPath,
    };
    use synth_prophet::rev2::{
        LayerId, Program,
        midi::ProgramTarget,
        stress::{Torture, TortureMode},
    };

    use crate::{
        audio_render::{EngineOptions, Renderer},
        engine::{MidiProgram, create_synth_engine_bridge},
        render_threads::RenderThreads,
    };

    fn setup() -> RenderSetup {
        RenderSetup {
            sample_rate: 48_000.0,
            workgroup: None,
        }
    }

    fn options() -> EngineOptions {
        EngineOptions {
            filter_oversampling: FilterOversampling::Off,
            filter_type: FilterType::default(),
            render_threads: RenderThreads::AUTO,
        }
    }

    /// Runs one callback on a device with `channels` channels, as the stream does.
    fn render(
        renderer: &mut Renderer,
        data: &mut [f32],
        channels: usize,
        output_pair: (usize, usize),
        input: Option<&mut rtrb::Consumer<f32>>,
    ) {
        renderer.render(&mut AudioBuffers::new(data, channels, output_pair, input));
    }

    #[test]
    fn renderer_plays_only_on_the_selected_output_pair() {
        let (audio, _bridge) = create_synth_engine_bridge(16);
        let (mut producer, mut consumer) = RingBuffer::<f32>::new(4);
        producer.push(0.25).unwrap();
        producer.push(-0.5).unwrap();
        let mut renderer = Renderer::new(audio, &setup(), &options()).unwrap();
        let mut output = [0.9_f32; 8];

        render(&mut renderer, &mut output, 8, (4, 5), Some(&mut consumer));

        assert_eq!(output, [0.0, 0.0, 0.0, 0.0, 0.25, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn every_thread_count_renders_the_serial_samples() {
        let torture = Torture::for_build().with_mode(TortureMode::Stack);
        let play = |threads| {
            let (audio, bridge) = create_synth_engine_bridge(16);
            let options = EngineOptions {
                render_threads: RenderThreads::fixed(threads),
                ..options()
            };
            let mut renderer = Renderer::new(audio, &setup(), &options).unwrap();
            assert_eq!(
                renderer.engine.pool().threads(),
                threads.min(std::thread::available_parallelism().unwrap().get())
            );
            renderer.engine.apply_patch_owned(torture.patch());
            torture.setup(|message| renderer.engine.handle_control(message));
            let mut heard = Vec::new();
            // Callback sizes a device may use, one of them not whole slices.
            for (period, frames) in [512, 441, 64, 1024]
                .into_iter()
                .cycle()
                .take(12)
                .enumerate()
            {
                torture.motion(period as u32, |message| {
                    renderer.engine.handle_control(message)
                });
                let mut output = vec![0.0_f32; frames * 2];
                render(&mut renderer, &mut output, 2, (0, 1), None);
                heard.extend(output.iter().map(|sample| sample.to_bits()));
            }
            drop(bridge);
            heard
        };

        let serial = play(1);
        assert!(serial.iter().any(|bits| f32::from_bits(*bits).abs() > 0.01));
        for threads in 2..=4 {
            assert!(play(threads) == serial, "{threads} threads");
        }
    }

    #[test]
    fn a_layer_program_returns_its_patterns_and_leaves_the_other_layer() {
        let (audio, bridge) = create_synth_engine_bridge(16);
        let mut renderer = Renderer::new(audio, &setup(), &options()).unwrap();
        let mut output = [0.0_f32; 96];
        let mut start = Program::default();
        start.layer_a.filter.resonance = 0.3;
        bridge.control.load_program_unsent(&start);
        render(&mut renderer, &mut output, 2, (0, 1), None);

        let mut program = Program::default();
        program.layer_a.filter.resonance = 0.9;
        bridge.control.load_midi_program(MidiProgram {
            target: ProgramTarget::Layer(LayerId::B),
            path: LibraryPath::root(),
            program,
        });
        render(&mut renderer, &mut output, 2, (0, 1), None);

        let patch = renderer.engine.patch();
        assert_eq!(patch.layer_a.filter.resonance, 0.3);
        assert_eq!(patch.layer_b.filter.resonance, 0.9);
        assert!(renderer.engine.take_used_patterns().is_none());
    }

    #[test]
    fn renderer_publishes_audio_blocks_only_while_analysis_is_enabled() {
        let (audio, bridge) = create_synth_engine_bridge(16);
        let mut renderer = Renderer::new(audio, &setup(), &options()).unwrap();
        let mut output = [0.0_f32; 96];

        render(&mut renderer, &mut output, 2, (0, 1), None);
        bridge.view.drain_feedback();
        assert!(bridge.view.drain_audio_blocks().is_empty());

        bridge.control.set_analysis_enabled(true);
        render(&mut renderer, &mut output, 2, (0, 1), None);
        bridge.view.drain_feedback();
        assert_eq!(bridge.view.drain_audio_blocks().len(), 1);
    }

    #[test]
    fn renderer_chunks_callbacks_larger_than_max_audio_buf() {
        let (audio, bridge) = create_synth_engine_bridge(16);
        let mut renderer = Renderer::new(audio, &setup(), &options()).unwrap();
        bridge.control.set_analysis_enabled(true);

        let frames = MAX_AUDIO_BUF + 200;
        let mut output = vec![0.0_f32; frames * 2];
        for (i, frame) in output.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let sample = (i as f32) * 0.001;
            frame[0] = sample;
            frame[1] = -sample;
        }

        // Render overwrites with silence/synth; just check block count and total frames.
        render(&mut renderer, &mut output, 2, (0, 1), None);
        bridge.view.drain_feedback();
        let blocks = bridge.view.drain_audio_blocks();
        assert_eq!(blocks.len(), 2);
        let total: usize = blocks.iter().map(|b| b.len as usize).sum();
        assert_eq!(total, frames);
        assert_eq!(blocks[0].len as usize, MAX_AUDIO_BUF);
        assert_eq!(blocks[1].len as usize, 200);
        assert_eq!(blocks[0].start_frame, 0);
        assert_eq!(blocks[1].start_frame, MAX_AUDIO_BUF as u64);
    }
}
