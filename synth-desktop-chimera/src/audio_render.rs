//! The Chimera side of the audio callback.
//!
//! [`Renderer`] is what [`synth_desktop_core::render`] runs on the audio thread: it
//! owns the synth engine, takes what the UI and MIDI queued, and reports what plays.

use std::sync::atomic::Ordering;

use synth_chimera::{GlobalParam, SynthEngine, delay_memory_len};
use synth_core::{
    ControlMessage,
    midi::clock::{MidiClockFollower, MidiClockStatus},
};
use synth_desktop_core::{audio::RenderSetup, render::Render};

use crate::engine::{EngineAudio, EngineCommand};

/// Renders the synth on the audio thread.
pub struct Renderer {
    engine_audio: EngineAudio,
    engine: SynthEngine<Box<[f32]>>,
    /// Hears the clock that the engine hears, whose own follower tells nothing but
    /// the tempo.
    clock: MidiClockFollower,
    /// The last that the UI was told.
    reported_clock: Option<MidiClockStatus>,
}

impl Renderer {
    /// The engine that reads `engine_audio`, for one audio session.
    pub fn new(engine_audio: EngineAudio, setup: &RenderSetup) -> Result<Self, String> {
        let sample_rate = setup.sample_rate;
        let memory = vec![0.0; delay_memory_len(sample_rate)].into_boxed_slice();
        let engine = SynthEngine::new(sample_rate, memory).map_err(|error| error.to_string())?;
        Ok(Self {
            engine_audio,
            engine,
            clock: MidiClockFollower::new(sample_rate),
            reported_clock: None,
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
    fn prepare(&mut self, _frames: usize) {
        while let Ok(command) = self.engine_audio.commands.pop() {
            match command {
                EngineCommand::Control(message) => {
                    self.follow_clock(&message);
                    self.engine.handle_control(message);
                }
                EngineCommand::Patch(patch) => self.engine.apply_patch(&patch),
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
        let clock = self.clock.status(self.engine.tempo_bpm());
        if self.reported_clock != Some(clock) && self.engine_audio.clock.push(clock).is_ok() {
            self.reported_clock = Some(clock);
        }
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use synth_chimera::{ParamId, Patch};
    use synth_core::midi::clock::{MidiClockMode, MidiRealtimeEvent};
    use synth_desktop_core::{
        allocations::{self, CountingAllocator},
        audio::{AudioBuffers, MAX_AUDIO_BUF, RenderSetup},
        render::{HostRenderer, RenderBridge},
    };

    use crate::{audio_render::Renderer, engine::EngineBridge};

    const SAMPLE_RATE: f32 = 48_000.0;

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    #[test]
    fn a_callback_allocates_and_frees_nothing() {
        let (mut renderer, bridge, host) = renderer();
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
                    bridge.control.set_param(id, value);
                }
            }
            if round % 2 == 1 {
                bridge.control.play_patch(&patch);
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
        bridge.control.set_param(ParamId::Bpm, 97.0);
        play(&mut renderer);
        let status = bridge.take_clock().unwrap();
        assert_eq!((status.effective_bpm, status.live), (97.0, false));
        play(&mut renderer);
        assert_eq!(bridge.take_clock(), None);

        bridge.control.set_midi_clock_mode(MidiClockMode::Slave);
        for tick in 0..6 {
            bridge.control.midi_realtime(clock(tick * 20_000));
        }
        play(&mut renderer);
        let status = bridge.take_clock().unwrap();
        assert!(status.live);
        assert_eq!(status.learned_bpm, Some(125.0));
        assert_eq!(status.effective_bpm, 125.0);

        // The clock stops, and the tempo stays.
        for _ in 0..200 {
            play(&mut renderer);
        }
        let status = bridge.take_clock().unwrap();
        assert_eq!((status.effective_bpm, status.live), (125.0, false));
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

    fn clock(timestamp_micros: u64) -> MidiRealtimeEvent {
        MidiRealtimeEvent::TimingClock { timestamp_micros }
    }

    fn play(renderer: &mut HostRenderer<Renderer>) {
        let mut output = [0.0_f32; 512];
        renderer.fill(&mut AudioBuffers::new(&mut output, 2, (0, 1), None));
    }

    fn renderer() -> (HostRenderer<Renderer>, EngineBridge, RenderBridge) {
        let (bridge, host) = (EngineBridge::new(), RenderBridge::new());
        let setup = RenderSetup {
            sample_rate: SAMPLE_RATE,
            workgroup: None,
        };
        let renderer = Renderer::new(bridge.rebind(), &setup).unwrap();
        let renderer = HostRenderer::new(host.rebind(), SAMPLE_RATE, renderer);
        (renderer, bridge, host)
    }
}
