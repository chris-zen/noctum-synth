//! The Chimera side of the audio callback.

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use synth_chimera::{SynthEngine, delay_memory_len};
use synth_desktop_core::{
    audio::{self, AudioBuffers, RenderSetup, capture_analysis_chunks},
    config::DesktopSettings,
};

use crate::engine::{EngineAudio, EngineBridge};

pub type AudioManager = audio::AudioManager<()>;

/// The shared audio settings without their input. Chimera plays none, and a
/// missing one would keep the output from starting.
pub fn audio_config(desktop: &DesktopSettings) -> audio::AudioConfig<()> {
    audio::AudioConfig {
        input_device: None,
        ..desktop.audio_config(())
    }
}

/// Starts the audio thread with the Chimera engine as its render closure.
pub fn start_audio(
    bridge: EngineBridge,
    engine_audio: EngineAudio,
    initial: audio::AudioConfig<()>,
) -> AudioManager {
    AudioManager::start(
        engine_audio,
        initial,
        move || bridge.rebind(),
        |engine_audio, setup, ()| {
            let mut renderer = Renderer::new(engine_audio, setup)?;
            Ok(move |buffers: &mut AudioBuffers<'_>| renderer.render(buffers))
        },
    )
}

struct Renderer {
    engine_audio: EngineAudio,
    engine: SynthEngine<Box<[f32]>>,
    sample_rate: f32,
    frame_position: u64,
}

impl Renderer {
    fn new(engine_audio: EngineAudio, setup: &RenderSetup) -> Result<Self, String> {
        let sample_rate = setup.sample_rate;
        let memory = vec![0.0; delay_memory_len(sample_rate)].into_boxed_slice();
        let engine = SynthEngine::new(sample_rate, memory).map_err(|error| error.to_string())?;
        Ok(Self {
            engine_audio,
            engine,
            sample_rate,
            frame_position: 0,
        })
    }

    /// Fills one output buffer. Nothing here may allocate, lock or block.
    fn render(&mut self, buffers: &mut AudioBuffers<'_>) {
        let start = Instant::now();
        let frames = buffers.frames();
        while let Ok(message) = self.engine_audio.control.pop() {
            self.engine.handle_control(message);
        }

        let mix_channels = buffers.mix_channels();
        let (mix, input) = buffers.mix_and_input();
        self.engine.process_interleaved(mix, mix_channels);
        self.engine_audio
            .tempo_bpm
            .store(self.engine.tempo_bpm().to_bits(), Ordering::Relaxed);
        // The app does not play the input; capturing it only shows its level.
        capture_analysis_chunks(
            mix,
            input,
            mix_channels,
            frames,
            false,
            self.frame_position,
            |block| {
                // A UI that lags behind misses blocks of its meters.
                let _ = self.engine_audio.analysis.push(block);
            },
        );
        buffers.route_output();
        self.frame_position = self.frame_position.wrapping_add(frames as u64);

        if start.elapsed() > Duration::from_secs_f64(frames as f64 / f64::from(self.sample_rate)) {
            self.engine_audio.overruns.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
    };

    use synth_chimera::ParamId;
    use synth_core::midi::clock::{MidiClockMode, MidiRealtimeEvent};
    use synth_desktop_core::audio::MAX_AUDIO_BUF;

    use super::*;
    use crate::engine::create_engine_bridge;

    #[test]
    fn the_input_of_another_app_is_not_opened() {
        let desktop = DesktopSettings {
            audio_input: Some("A device that is not there".to_owned()),
            ..DesktopSettings::default()
        };
        assert_eq!(audio_config(&desktop).input_device, None);
    }

    thread_local! {
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    }

    /// The system allocator, counting what each thread asks of it.
    struct Counting;

    // SAFETY: every call goes on to the system allocator unchanged.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCATIONS.with(|count| count.set(count.get() + 1));
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            ALLOCATIONS.with(|count| count.set(count.get() + 1));
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    fn renderer() -> (Renderer, EngineBridge) {
        let (audio, bridge) = create_engine_bridge();
        let setup = RenderSetup {
            sample_rate: 48_000.0,
            workgroup: None,
        };
        (Renderer::new(audio, &setup).unwrap(), bridge)
    }

    #[test]
    fn a_callback_allocates_and_frees_nothing() {
        let (mut renderer, bridge) = renderer();
        let mut output = vec![0.0_f32; (MAX_AUDIO_BUF + 100) * 2];
        let (mut input, mut captured) = rtrb::RingBuffer::<f32>::new(8192);
        while input.push(0.1).is_ok() {}

        let mut peak = 0.0_f32;
        let mut allocations = 0;
        for round in 0..40 {
            // Every parameter moves, engines included, under held notes.
            for id in ParamId::ALL {
                let spec = id.spec();
                let position = (round % 5) as f32 / 4.0;
                bridge
                    .control
                    .set_param(id, spec.min + position * (spec.max - spec.min));
            }
            bridge.control.note_on(36 + round, 0.9);
            bridge.control.sustain_pedal(round % 2 == 0);
            bridge.control.note_off(35 + round);
            bridge.control.set_master_volume(0.8);
            bridge.control.set_midi_clock_mode(if round % 4 < 2 {
                MidiClockMode::Slave
            } else {
                MidiClockMode::Off
            });
            for tick in 0..30 {
                bridge
                    .control
                    .midi_realtime(MidiRealtimeEvent::TimingClock {
                        timestamp_micros: (round as u64 * 30 + tick) * 20_000,
                    });
            }

            let before = ALLOCATIONS.with(Cell::get);
            renderer.render(&mut AudioBuffers::new(
                &mut output,
                2,
                (0, 1),
                Some(&mut captured),
            ));
            allocations += ALLOCATIONS.with(Cell::get) - before;
            peak = output
                .iter()
                .fold(peak, |peak, sample| peak.max(sample.abs()));
            // Full queues are part of the test, so only some blocks are taken.
            if round % 3 == 0 {
                bridge.drain_audio_blocks(drop);
            }
        }
        assert_eq!(allocations, 0);
        assert!(peak > 0.01, "nothing sounded");
    }

    #[test]
    fn a_callback_publishes_the_tempo() {
        let (mut renderer, bridge) = renderer();
        bridge.control.set_param(ParamId::Bpm, 97.0);
        let mut output = vec![0.0_f32; 512];
        renderer.render(&mut AudioBuffers::new(&mut output, 2, (0, 1), None));
        assert_eq!(bridge.tempo_bpm(), 97.0);
    }

    #[test]
    fn audio_blocks_carry_what_was_played() {
        let (mut renderer, bridge) = renderer();
        bridge.control.note_on(48, 1.0);
        let mut output = vec![0.0_f32; 512];
        renderer.render(&mut AudioBuffers::new(&mut output, 2, (0, 1), None));

        let mut blocks = Vec::new();
        bridge.drain_audio_blocks(|block| blocks.push(block));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].output_left[..256], {
            let mut left = [0.0; 256];
            for (sample, frame) in left.iter_mut().zip(output.as_chunks::<2>().0) {
                *sample = frame[0];
            }
            left
        });
    }
}
