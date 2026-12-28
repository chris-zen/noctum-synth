//! Hesper side of the audio callback.
//!
//! [`Renderer`] is what [`noctum_desktop_core::render`] runs on the audio thread:
//! it owns the synth engine, drains the control queue, and reports what plays to
//! the UI. The input mix, the capture for the analysis and the timing
//! around it are the host's.

use noctum_core::{
    VOICE_PACKS,
    dsp::{FilterOversampling, FilterType},
    midi::clock::MidiClockStatus,
};
use noctum_hesper::instrument::{GlobalParam, ProgramPatterns, SynthEngineWithMemory};
use noctum_parallel::ParallelEngine;

use noctum_desktop_core::{
    audio::{RenderSetup, log_audio},
    render::Render,
};

use crate::{
    engine::{AudioCommand, SequencerPlaybackStatus, SynthEngineAudio},
    render_threads::RenderThreads,
};

/// Effect memory of each layer, in seconds of samples.
const EFFECT_SECONDS_PER_LAYER: usize = 12;

/// Engine choices the renderer is built from at every (re)start.
#[derive(Clone, Copy)]
pub struct EngineOptions {
    pub filter_oversampling: FilterOversampling,
    pub filter_type: FilterType,
    pub render_threads: RenderThreads,
}

type Engine = SynthEngineWithMemory<Box<[f32]>, VOICE_PACKS, 2, Box<ProgramPatterns>>;

/// Renders the synth on the audio thread and reports what plays to the UI.
///
/// The callback's thread belongs to the audio system. It is the conductor of
/// the engine's workers, which take over its real-time constraint.
pub struct Renderer {
    engine_audio: SynthEngineAudio,
    engine: ParallelEngine<Engine>,
    /// Frames of the callback whose constraint the workers have; 0 before the
    /// first.
    followed_frames: usize,
    last_midi_clock_status: MidiClockStatus,
    last_layer_playback_status: noctum_hesper::instrument::LayerPlaybackStatus,
    last_sequencer_playback: [SequencerPlaybackStatus; 2],
}

impl Renderer {
    /// The engine that reads `engine_audio`, for one audio session.
    pub fn new(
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
            last_midi_clock_status,
            last_layer_playback_status,
            last_sequencer_playback: [SequencerPlaybackStatus::default(); 2],
        })
    }
}

impl Render for Renderer {
    fn prepare(&mut self, frames: usize) {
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
            AudioCommand::Changes(changes) => {
                for &message in &changes {
                    self.engine.handle_control(message);
                }
                self.engine_audio.feedback.return_changes(changes);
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
    }

    fn render(&mut self, mix: &mut [f32], channels: usize) {
        self.engine.process_interleaved(mix, channels);
    }

    fn finish(&mut self) {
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
            noctum_hesper::instrument::LayerId::A,
            noctum_hesper::instrument::LayerId::B,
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
    }
}

#[cfg(test)]
mod tests {
    use std::{thread::sleep, time::Duration};

    use rtrb::RingBuffer;

    use noctum_core::{
        dsp::{FilterOversampling, FilterType},
        sequencer::{BankEdit, PatternEdit, RowSettings},
    };
    use noctum_desktop_core::{
        allocations::{self, CountingAllocator},
        audio::{AudioBuffers, MAX_AUDIO_BUF, RenderSetup},
        library::LibraryPath,
        patches::PatchPlayer,
        render::{HostRenderer, Render, RenderBridge},
    };
    use noctum_hesper::instrument::{
        LayerId, LayerTarget, Program,
        midi::ProgramTarget,
        stress::{Torture, TortureMode},
    };

    use crate::{
        audio_render::{EngineOptions, Renderer},
        engine::{MidiProgram, SynthEngineBridge, create_synth_engine_bridge},
        patch_player::HesperPlayer,
        render_threads::RenderThreads,
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    #[test]
    fn a_callback_allocates_and_frees_nothing() {
        // On one thread everything the engine does is counted; on two, what it
        // takes to share the work.
        for threads in [1, 2] {
            let torture = Torture::for_build().with_mode(TortureMode::Stack);
            let (audio, bridge) = create_synth_engine_bridge(16);
            let host = RenderBridge::new();
            let options = EngineOptions {
                render_threads: RenderThreads::fixed(threads),
                ..options()
            };
            let instrument = Renderer::new(audio, &setup(), &options).unwrap();
            let mut renderer = HostRenderer::new(host.rebind(), SAMPLE_RATE, instrument);
            let (mut input, mut captured) = RingBuffer::<f32>::new(8192);
            // More than one block, and small enough to be a usual callback.
            let mut large = vec![0.0_f32; (MAX_AUDIO_BUF + 100) * 2];
            let mut small = vec![0.0_f32; 128 * 2];

            let mut peak = 0.0_f32;
            let mut calls = 0;
            for round in 0..24_u32 {
                match round % 8 {
                    0 => bridge.control.load_program_unsent(&Program {
                        patch: torture.patch(),
                        ..Program::default()
                    }),
                    2 => {
                        let mut to = Program::default();
                        to.patterns.layer_a.apply(insert_row(0));
                        to.layer_a.filter.resonance = 0.5;
                        HesperPlayer {
                            engine: &bridge.control,
                            edit_layer: &mut LayerId::A.clone(),
                            muted: false,
                        }
                        .restore(&Program::default(), &to);
                    }
                    4 => bridge.control.load_midi_program(MidiProgram {
                        target: ProgramTarget::Layer(LayerId::B),
                        path: LibraryPath::root(),
                        program: Program::default(),
                    }),
                    _ => {}
                }
                bridge.control.note_on(36 + round as u8, 0.9);
                bridge.control.note_off(35 + round as u8);
                bridge.control.set_filter_oversampling(if round % 2 == 0 {
                    FilterOversampling::Off
                } else {
                    FilterOversampling::X2
                });
                host.set_analysis_enabled(round % 3 != 0);
                host.set_input_enabled(round % 4 < 2);
                while input.push(0.1).is_ok() {}
                if round == 20 {
                    // Long enough for the times to be reported.
                    sleep(Duration::from_millis(1_050));
                }

                let output = if round % 5 == 0 {
                    &mut large
                } else {
                    &mut small
                };
                let mut buffers = AudioBuffers::new(output, 2, (0, 1), Some(&mut captured));
                let before = allocations::on_this_thread();
                renderer.fill(&mut buffers);
                calls += allocations::on_this_thread() - before;
                peak = output
                    .iter()
                    .fold(peak, |peak, sample| peak.max(sample.abs()));
            }
            assert_eq!(calls, 0, "{threads} threads");
            assert!(peak > 0.11, "nothing but the input sounded");
            assert!(!host.drain_audio_blocks().is_empty());
            assert!(host.metrics().is_some());
        }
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
                render(&mut renderer, &mut output);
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
        render(&mut renderer, &mut output);

        let mut program = Program::default();
        program.layer_a.filter.resonance = 0.9;
        bridge.control.load_midi_program(MidiProgram {
            target: ProgramTarget::Layer(LayerId::B),
            path: LibraryPath::root(),
            program,
        });
        render(&mut renderer, &mut output);

        let patch = renderer.engine.patch();
        assert_eq!(patch.layer_a.filter.resonance, 0.3);
        assert_eq!(patch.layer_b.filter.resonance, 0.9);
        assert!(renderer.engine.take_used_patterns().is_none());
    }

    #[test]
    fn a_pattern_plays_on_through_undo_and_redo() {
        for layer in [LayerId::A, LayerId::B] {
            let mut played = Played::new(layer);
            let before = sequenced(layer);
            let mut knob = before.clone();
            knob.layer_mut(layer).filter.resonance = 0.7;
            let mut both = knob.clone();
            both.layer_mut(layer).filter.cutoff = 500.0;
            both.patterns.layer_mut(layer).apply(insert_row(1));
            played.start(&before);

            // A knob, then a knob and a pattern edit, then both undone.
            let steps = [
                (&before, &knob),
                (&knob, &both),
                (&both, &knob),
                (&knob, &before),
            ];
            for (from, to) in steps {
                let step = played.step(layer);
                played.restore(layer, from, to);
                assert!(played.step(layer) >= step, "{layer:?} started again");
                assert!(played.step(layer) > Some(0));
                let engine = &played.renderer.engine;
                assert_eq!(
                    engine.patch().layer(layer).filter.cutoff,
                    to.layer(layer).filter.cutoff
                );
                assert_eq!(
                    engine.patch().layer(layer).filter.resonance,
                    to.layer(layer).filter.resonance
                );
                assert_eq!(engine.patterns(), Some(&to.patterns));
                played.run(6_000);
            }

            // A load selects layer A.
            played.bridge.control.load_program_unsent(&before);
            played.run(64);
            if layer == LayerId::A {
                assert_eq!(played.step(layer), Some(0), "a load starts it again");
            }
        }
    }

    /// A renderer with the app's side of its queues.
    struct Played {
        renderer: Renderer,
        bridge: SynthEngineBridge,
        edit_layer: LayerId,
    }

    impl Played {
        fn new(edit_layer: LayerId) -> Self {
            let (audio, bridge) = create_synth_engine_bridge(16);
            Self {
                renderer: Renderer::new(audio, &setup(), &options()).unwrap(),
                bridge,
                edit_layer,
            }
        }

        fn start(&mut self, program: &Program) {
            self.bridge
                .control
                .reload_program_preserving_edit(program, self.edit_layer, false);
            // Layer B takes over once the layers are set up for it.
            self.run(9_000);
            self.bridge
                .control
                .set_sequencer_running(LayerTarget::Explicit(self.edit_layer.into()), true);
            self.run(9_000);
        }

        fn restore(&mut self, layer: LayerId, from: &Program, to: &Program) {
            let mut edit_layer = layer;
            HesperPlayer {
                engine: &self.bridge.control,
                edit_layer: &mut edit_layer,
                muted: false,
            }
            .restore(from, to);
            self.run(64);
        }

        fn run(&mut self, frames: usize) {
            for _ in 0..frames.div_ceil(64) {
                render(&mut self.renderer, &mut [0.0; 128]);
            }
            self.bridge.view.drain_feedback();
        }

        fn step(&self, layer: LayerId) -> Option<usize> {
            let position = self.renderer.engine.pattern_position(layer)?;
            position.steps[0].map(usize::from)
        }
    }

    fn insert_row(row: u8) -> BankEdit {
        BankEdit::Pattern {
            pattern: 0,
            edit: PatternEdit::InsertRow {
                row,
                settings: RowSettings::default(),
            },
        }
    }

    fn sequenced(layer: LayerId) -> Program {
        let mut program = Program::default();
        program.patterns.layer_mut(layer).apply(insert_row(0));
        program
    }

    fn setup() -> RenderSetup {
        RenderSetup {
            sample_rate: SAMPLE_RATE,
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

    /// Runs one stereo callback, without the host's part.
    fn render(renderer: &mut Renderer, output: &mut [f32]) {
        renderer.prepare(output.len() / 2);
        renderer.render(output, 2);
        renderer.finish();
    }
}
