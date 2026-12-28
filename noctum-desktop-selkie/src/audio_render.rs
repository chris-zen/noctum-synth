//! The Selkie side of the audio callback.
//!
//! [`Renderer`] is what [`noctum_desktop_core::render`] runs on the audio thread: it
//! owns the synth engine, takes what the UI and MIDI queued, and reports what plays.

use std::sync::atomic::Ordering;

use noctum_core::{
    ControlMessage,
    midi::clock::{MidiClockFollower, MidiClockStatus},
    sequencer::PatternBank,
};
use noctum_desktop_core::{
    audio::{RenderSetup, log_audio},
    render::Render,
    render_threads::RenderThreads,
    sequencer::SequencerPlaybackStatus,
};
use noctum_parallel::ParallelEngine;
use noctum_selkie::{GlobalParam, MAX_TIMBRES, SynthEngine, delay_memory_len};

use crate::engine::{EngineAudio, EngineCommand, Feedback, Playback, apply_command};

type Engine = SynthEngine<Box<[f32]>, Box<PatternBank>>;

/// Renders the synth on the audio thread.
///
/// The callback's thread belongs to the audio system. It is the conductor of
/// the engine's workers, which render voices beside it and take over its
/// real-time constraint.
pub struct Renderer {
    engine_audio: EngineAudio,
    engine: ParallelEngine<Engine>,
    /// Frames of the callback whose constraint the workers have; 0 before the
    /// first.
    followed_frames: usize,
    /// Hears the clock that the engine hears, whose own follower tells nothing but
    /// the tempo.
    clock: MidiClockFollower,
    /// The last that the UI was told.
    reported_clock: Option<MidiClockStatus>,
    reported_playback: Playback,
}

impl Renderer {
    /// The engine that reads `engine_audio`, for one audio session. It renders
    /// on the threads that the automatic choice gives the machine.
    pub fn new(engine_audio: EngineAudio, setup: &RenderSetup) -> Result<Self, String> {
        Self::with_threads(engine_audio, setup, RenderThreads::AUTO)
    }

    fn with_threads(
        engine_audio: EngineAudio,
        setup: &RenderSetup,
        threads: RenderThreads,
    ) -> Result<Self, String> {
        let sample_rate = setup.sample_rate;
        let memory = vec![0.0; delay_memory_len(sample_rate)].into_boxed_slice();
        let engine =
            Engine::with_patterns(sample_rate, memory).map_err(|error| error.to_string())?;
        let engine =
            ParallelEngine::with_pool(engine, threads.start_live_pool(setup.workgroup.clone())?);
        log_audio(format!("Render threads: {}", engine.pool().threads()));
        Ok(Self {
            engine_audio,
            engine,
            followed_frames: 0,
            clock: MidiClockFollower::new(sample_rate),
            reported_clock: None,
            reported_playback: Playback::default(),
        })
    }

    fn follow_clock(&mut self, message: &ControlMessage) {
        match *message {
            ControlMessage::MidiRealtime(event) => {
                self.clock.handle(event);
            }
            ControlMessage::SetGlobalParam { param, value } => {
                if let Some(GlobalParam::MidiClockMode(mode)) =
                    GlobalParam::from_index(param, value)
                {
                    self.clock.set_mode(mode);
                }
            }
            _ => {}
        }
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
        while let Ok(command) = self.engine_audio.commands.pop() {
            if let EngineCommand::Control(message) = &command {
                self.follow_clock(message);
            }
            apply_command(&mut self.engine, command);
            // Several programs may come in one callback.
            while let Some(used) = self.engine.take_used_patterns() {
                self.engine_audio.return_patterns(used);
            }
        }
    }

    fn render(&mut self, mix: &mut [f32], channels: usize) {
        self.engine.process_interleaved(mix, channels);
        self.clock.advance(mix.len() / channels.max(1));
    }

    fn finish(&mut self) {
        self.engine_audio
            .active_voices
            .store(self.engine.active_voice_count(), Ordering::Relaxed);
        let feedback = &mut self.engine_audio.feedback;
        for layer in 0..MAX_TIMBRES {
            while !feedback.is_full()
                && let Some(key) = self.engine.pop_timbre_recorded_key(layer)
            {
                let _ = feedback.push(Feedback::RecordedKey(layer, key));
            }
        }
        let clock = self.clock.status(self.engine.tempo_bpm());
        if self.reported_clock != Some(clock) && feedback.push(Feedback::Clock(clock)).is_ok() {
            self.reported_clock = Some(clock);
        }
        let playback: Playback = std::array::from_fn(|layer| SequencerPlaybackStatus {
            running: self.engine.timbre_sequencer_running(layer),
            pattern: self.engine.timbre_pattern_position(layer),
            recording: self.engine.timbre_pattern_recording(layer),
        });
        if self.reported_playback != playback && feedback.push(Feedback::Playback(playback)).is_ok()
        {
            self.reported_playback = playback;
        }
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use noctum_core::{
        midi::clock::{MidiClockMode, MidiClockStatus, MidiRealtimeEvent},
        sequencer::KeyEvent,
    };
    use noctum_desktop_core::{
        allocations::{self, CountingAllocator},
        audio::{AudioBuffers, MAX_AUDIO_BUF, RenderSetup},
        render::{HostRenderer, RenderBridge},
        render_threads::RenderThreads,
    };
    use noctum_selkie::{Multi, ParamId, Patch, Program};

    use crate::{
        audio_render::Renderer,
        engine::{EngineBridge, Feedback},
        test_engine::with_note,
    };

    const SAMPLE_RATE: f32 = 48_000.0;

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    #[test]
    fn a_callback_allocates_and_frees_nothing() {
        for threads in [1, 4] {
            allocates_nothing(threads);
        }
    }

    /// With `threads` rendering, the callback's own included.
    fn allocates_nothing(threads: usize) {
        let (mut renderer, bridge, host) = renderer_on(RenderThreads::fixed(threads));
        let mut output = vec![0.0_f32; (MAX_AUDIO_BUF + 100) * 2];
        let (mut input, mut captured) = RingBuffer::<f32>::new(8192);

        let mut peak = 0.0_f32;
        let mut calls = 0;
        for round in 0..40 {
            // Every parameter moves, engines included, under held notes.
            let position = (round % 5) as f32 / 4.0;
            let mut patch = Patch::default();
            for id in ParamId::ALL {
                let spec = id.spec();
                let value = spec.min + position * (spec.max - spec.min);
                patch.set_param(id, value);
                if round % 2 == 0 {
                    bridge.control.set_param(0, id, value);
                }
            }
            if round % 2 == 1 {
                bridge.control.play_patch(0, &patch);
            }
            if round % 3 == 1 {
                let mut program = with_note(48, usize::from(round % 4));
                program.patch = patch;
                bridge.control.play_program(0, &program);
                bridge.control.play_program(0, &program);
                bridge.control.record_pattern(0, round % 2 == 0);
                bridge.control.run_sequencer(0, round % 5 != 0);
            }
            // Layers come and go under the notes, with what each of them plays.
            if round % 8 == 3 {
                let mut multi = Multi::from(patch);
                multi.set_count([4, 2, 1][usize::from(round % 3)]);
                for layer in 0..multi.count() {
                    multi.layer_mut(layer).program = with_note(48, layer);
                }
                bridge.control.play_multi(&multi);
                for layer in 0..multi.count() {
                    bridge.control.run_sequencer(layer, true);
                }
            }
            bridge.control.note_on(36 + round, 0.9);
            bridge.control.note_off(35 + round);
            if round % 7 == 6 {
                bridge.control.let_go();
            }
            if round == 20 {
                bridge.control.panic();
            }
            bridge.control.set_master_volume(0.8);
            bridge.control.set_midi_clock_mode(if round % 4 < 2 {
                MidiClockMode::Slave
            } else {
                MidiClockMode::Off
            });
            for tick in 0..30 {
                bridge
                    .control
                    .midi_realtime(clock((round as u64 * 30 + tick) * 20_000));
            }
            host.set_analysis_enabled(round % 3 != 0);
            host.set_input_enabled(round % 4 < 2);
            while input.push(0.1).is_ok() {}

            let mut buffers = AudioBuffers::new(&mut output, 2, (0, 1), Some(&mut captured));
            let before = allocations::on_this_thread();
            renderer.fill(&mut buffers);
            calls += allocations::on_this_thread() - before;
            drop(bridge.take_feedback());
            peak = output
                .iter()
                .fold(peak, |peak, sample| peak.max(sample.abs()));
        }
        assert_eq!(calls, 0);
        assert!(peak > 0.11, "nothing but the input sounded");
    }

    #[test]
    fn the_clock_and_the_tempo_are_reported() {
        let (mut renderer, bridge, _host) = renderer();
        bridge.control.set_param(0, ParamId::Bpm, 97.0);
        play(&mut renderer);
        let status = last_clock(&bridge).unwrap();
        assert_eq!((status.effective_bpm, status.live), (97.0, false));
        play(&mut renderer);
        assert_eq!(last_clock(&bridge), None);

        bridge.control.set_midi_clock_mode(MidiClockMode::Slave);
        for tick in 0..6 {
            bridge.control.midi_realtime(clock(tick * 20_000));
        }
        play(&mut renderer);
        let status = last_clock(&bridge).unwrap();
        assert!(status.live);
        assert_eq!(status.learned_bpm, Some(125.0));
        assert_eq!(status.effective_bpm, 125.0);

        // The clock stops, and the tempo stays.
        for _ in 0..200 {
            play(&mut renderer);
        }
        let status = last_clock(&bridge).unwrap();
        assert_eq!((status.effective_bpm, status.live), (125.0, false));
    }

    #[test]
    fn what_the_sequencer_does_and_the_keys_it_records_are_reported() {
        let (mut renderer, bridge, _host) = renderer();
        bridge.control.play_program(0, &Program::default());
        bridge.control.play_program(0, &with_note(48, 0));
        bridge.control.record_pattern(0, true);
        bridge.control.run_sequencer(0, true);
        play(&mut renderer);
        bridge.control.note_on(50, 1.0);
        play(&mut renderer);
        let feedback = bridge.take_feedback();
        let playback = feedback.iter().rev().find_map(|message| match message {
            Feedback::Playback(status) => Some(*status),
            _ => None,
        });
        let playback = playback.unwrap();
        let playback = playback[0];
        assert!(playback.running && playback.recording && playback.pattern.is_some());
        let is_press = |message: &Feedback| {
            matches!(
                message,
                Feedback::RecordedKey(0, KeyEvent::Press { note: 50, .. })
            )
        };
        assert!(feedback.iter().any(is_press));
        let used = |message: &&Feedback| matches!(message, Feedback::UsedPatterns(_));
        assert_eq!(feedback.iter().filter(used).count(), 1);

        bridge.control.panic();
        play(&mut renderer);
        let stopped = bridge.take_feedback();
        let is_stop = |message: &Feedback| matches!(message, Feedback::Playback(status) if !status[0].running);
        assert!(stopped.iter().any(is_stop));
    }

    #[test]
    fn the_voice_is_reported_while_it_plays() {
        let (mut renderer, bridge, _host) = renderer();
        play(&mut renderer);
        assert_eq!(bridge.active_voices(), 0);
        bridge.control.note_on(48, 1.0);
        play(&mut renderer);
        assert_eq!(bridge.active_voices(), 1);
        bridge.control.panic();
        play(&mut renderer);
        assert_eq!(bridge.active_voices(), 0);
    }

    #[test]
    fn a_sample_rate_that_the_engine_cannot_run_at_is_an_error() {
        let setup = RenderSetup {
            sample_rate: 100.0,
            workgroup: None,
        };
        assert!(Renderer::new(EngineBridge::new().rebind(), &setup).is_err());
    }

    fn last_clock(bridge: &EngineBridge) -> Option<MidiClockStatus> {
        let clocks = bridge.take_feedback().into_iter();
        let mut clocks = clocks.filter_map(|message| match message {
            Feedback::Clock(status) => Some(status),
            _ => None,
        });
        clocks.next_back()
    }

    fn clock(timestamp_micros: u64) -> MidiRealtimeEvent {
        MidiRealtimeEvent::TimingClock { timestamp_micros }
    }

    fn play(renderer: &mut HostRenderer<Renderer>) {
        let mut output = [0.0_f32; 512];
        renderer.fill(&mut AudioBuffers::new(&mut output, 2, (0, 1), None));
    }

    fn renderer() -> (HostRenderer<Renderer>, EngineBridge, RenderBridge) {
        renderer_on(RenderThreads::AUTO)
    }

    fn renderer_on(threads: RenderThreads) -> (HostRenderer<Renderer>, EngineBridge, RenderBridge) {
        let (bridge, host) = (EngineBridge::new(), RenderBridge::new());
        let setup = RenderSetup {
            sample_rate: SAMPLE_RATE,
            workgroup: None,
        };
        let renderer = Renderer::with_threads(bridge.rebind(), &setup, threads).unwrap();
        let renderer = HostRenderer::new(host.rebind(), SAMPLE_RATE, renderer);
        (renderer, bridge, host)
    }
}
