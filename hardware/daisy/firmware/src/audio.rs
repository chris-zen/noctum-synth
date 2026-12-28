//! Real-time audio rendering on the interrupt executor.

use core::{
    mem::MaybeUninit,
    sync::atomic::{AtomicU32, Ordering},
};

use cortex_m::peripheral::DWT;
use embassy_daisy::audio::{Audio, AudioResources, BLOCK_LENGTH, Block, Error as AudioError};
use embassy_executor::InterruptExecutor;
use embassy_futures::yield_now;
use embassy_stm32::interrupt;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;

use noctum_core::midi::clock::MidiClockMode;
#[cfg(feature = "audio-profiling")]
use noctum_core::{RenderProfiler, RenderStage};
use noctum_hesper::instrument::{
    ControlMessage, LayerId, LayerMode, SynthEngineWithMemory, is_layer_setup,
};
#[cfg(feature = "diagnostics")]
use noctum_hesper::instrument::{ModulationParam, ParamId};
use noctum_hesper_panel::{
    PatchMirror, UiStatus,
    ui::{mirror::Feed, pattern::Playback},
};

#[cfg(feature = "audio-profiling")]
use crate::profiling;
use crate::{
    diagnostics, fatal, indicator,
    model::{CONTROL_DIVISOR, FILTER_OVERSAMPLING, FILTER_TYPE, REVERB, STAGED_TOPOLOGY_COMMIT},
    patch_transition::PatchTransition,
    program_queue::{NextProgram, ProgramQueue},
    usb_audio::UsbAudioBuffer,
};

// Parameter traffic is isolated from performance events and coalesced by key.
pub use crate::control_budget::AdaptiveControlBudget;
pub use crate::control_queue::{CONTROL_QUEUE_CAPACITY, ControlQueue};
pub use crate::performance_queue::{PERFORMANCE_QUEUE_CAPACITY, PerformanceQueue};

pub const SAMPLE_RATE_HZ: f32 = crate::usb_audio::SAMPLE_RATE_HZ as f32;
const FIRMWARE_MIDI_CLOCK_MODE: MidiClockMode = MidiClockMode::Off;
pub const BLOCK_CYCLE_BUDGET: u32 =
    embassy_daisy::clocks::SYSCLK_HZ / embassy_daisy::audio::SAMPLE_RATE_HZ * BLOCK_LENGTH as u32;

static EXECUTOR: InterruptExecutor = InterruptExecutor::new();

/// Raised whenever a consumer frees queue space; the USB-MIDI reader waits on it
/// instead of dropping events when a queue is full.
pub static QUEUE_SPACE: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static OVERRUNS_COUNT: AtomicU32 = AtomicU32::new(0);
static UNDERRUNS_COUNT: AtomicU32 = AtomicU32::new(0);

pub type HardwareSynth = SynthEngineWithMemory<
    &'static mut [f32],
    { crate::model::VOICE_PACKS },
    { crate::model::LAYERS },
>;

/// Builds the engine where it stays.
///
/// It is in this crate and not in the binary because each of the two compiles
/// its own copy of the generic engine code that it calls.
#[inline(never)]
pub fn init_engine(
    slot: &'static mut MaybeUninit<HardwareSynth>,
    effects_memory: &'static mut [f32],
) -> &'static mut HardwareSynth {
    // Built in place: an engine-sized temporary here would add its size to
    // the boot stack peak.
    let Ok(engine) = HardwareSynth::init_in_place(slot, SAMPLE_RATE_HZ, effects_memory) else {
        fatal("invalid synth effects-memory layout");
    };
    engine.set_filter_type(FILTER_TYPE);
    engine.set_filter_oversampling(FILTER_OVERSAMPLING);
    engine.set_midi_clock_mode(FIRMWARE_MIDI_CLOCK_MODE);
    engine.set_control_divisor(CONTROL_DIVISOR);
    engine.set_staged_topology_commit(STAGED_TOPOLOGY_COMMIT);
    engine.set_reverb_algorithm(REVERB);
    defmt::info!("reverb: {}", REVERB.name());
    engine
}

pub fn spawn(
    resources: AudioResources,
    engine: &'static mut HardwareSynth,
    controls: &'static ControlQueue,
    performance: &'static PerformanceQueue,
    programs: &'static ProgramQueue,
    indicator: indicator::Sender<'static>,
    usb_audio: &'static UsbAudioBuffer,
    ui: &'static UiStatus,
    mirror: &'static PatchMirror,
) -> Result<(), embassy_executor::SpawnError> {
    EXECUTOR.start(interrupt::I2C4_EV).spawn(run_task(
        resources,
        engine,
        controls,
        performance,
        programs,
        indicator,
        usb_audio,
        ui,
        mirror,
    )?);
    Ok(())
}

#[embassy_executor::task]
pub async fn run_task(
    resources: AudioResources,
    engine: &'static mut HardwareSynth,
    controls: &'static ControlQueue,
    performance: &'static PerformanceQueue,
    programs: &'static ProgramQueue,
    indicator: indicator::Sender<'static>,
    usb_audio: &'static UsbAudioBuffer,
    ui: &'static UiStatus,
    mirror: &'static PatchMirror,
) -> ! {
    let mut audio = match Audio::output(resources) {
        Ok(audio) => audio,
        Err(error) => audio_unavailable(error.category()).await,
    };
    yield_now().await;

    let mut output: Block = [(0.0, 0.0); BLOCK_LENGTH];
    let mut interleaved = [0.0f32; BLOCK_LENGTH * 2];
    #[cfg(feature = "audio-profiling")]
    let mut profiler = profiling::AudioProfiler::new(BLOCK_CYCLE_BUDGET);
    let mut perf_monitor = diagnostics::PerfMonitor::new(BLOCK_CYCLE_BUDGET);
    let mut adaptive_control_budget = AdaptiveControlBudget::new();
    let mut patch_transition = PatchTransition::default();
    let mut feed = Feed::default();

    // Render before starting the receive clock. The SAI input ring cannot
    // overrun while the first, comparatively expensive DSP block is prepared.
    engine.process_interleaved(&mut interleaved, 2);
    copy_output(&interleaved, &mut output);
    yield_now().await;

    if let Err(error) = audio.start(&output).await {
        audio_unavailable(error.category()).await;
    }

    diagnostics::emit(diagnostics::Event::AudioStarted);
    let mut unexpected_transfer_error_reported = false;

    loop {
        match audio.transfer(&output).await {
            Ok(()) => unexpected_transfer_error_reported = false,
            Err(AudioError::SaiReceive(_)) => {
                increment_overruns();
                diagnostics::emit_xrun(overruns_count(), underruns_count());
                indicator.notify_xrun();
                fade_stereo_to_silence(&mut output);
                continue;
            }
            Err(AudioError::SaiTransmit(_)) => {
                // The Embassy writable DMA ring resets its cursor on this
                // underrun, just as the readable ring does after an overrun.
                increment_underruns();
                diagnostics::emit_xrun(overruns_count(), underruns_count());
                indicator.notify_xrun();
                fade_stereo_to_silence(&mut output);
                continue;
            }
            Err(error) => {
                if !unexpected_transfer_error_reported {
                    diagnostics::emit(diagnostics::Event::AudioUnavailable {
                        reason: error.category(),
                    });
                    unexpected_transfer_error_reported = true;
                }
                increment_underruns();
                diagnostics::emit_xrun(overruns_count(), underruns_count());
                indicator.notify_xrun();
                fade_stereo_to_silence(&mut output);
                embassy_time::Timer::after_millis(1).await;
                continue;
            }
        }

        #[cfg(feature = "audio-profiling")]
        if profiler.report_due() {
            queue_profile(profiler.take_snapshot());
        }

        let work_started = DWT::cycle_count();

        #[cfg(feature = "audio-profiling")]
        {
            profiler.begin_block();
            profiler.begin(RenderStage::ControlDrain);
        }
        let mut consumed = false;
        if let Some(program) = programs.try_receive() {
            consumed = true;
            if let Some(replaced) = patch_transition.enqueue(program) {
                programs.give_back(replaced.patterns);
            }
        }
        // A new program fades the output out, is applied in a silent block of
        // its own, and fades back in.
        let action = patch_transition.begin_block();
        if let Some(NextProgram { patch, patterns }) = action.program {
            #[cfg(feature = "test-pattern")]
            crate::test_pattern::log_position(engine);
            engine.change_program_with_patterns(patch, patterns);
            feed.program_changed();
            emit_playback_status(engine);
            adaptive_control_budget.reset();
        }

        if let Ok(command) = performance.try_receive() {
            consumed = true;
            let topology = is_layer_setup(&command);
            feed.observe(command);
            ui.observe(command);
            engine.handle_control(command);
            if topology {
                emit_playback_status(engine);
            }
        } else if let Ok(command) = controls.try_receive() {
            consumed = true;
            emit_control_diagnostics(&command);
            let topology = is_layer_setup(&command);
            feed.observe(command);
            ui.observe(command);
            engine.handle_control(command);
            if topology {
                emit_playback_status(engine);
            }
        }
        let extras_started = DWT::cycle_count();
        let effective_budget = adaptive_control_budget.effective_budget(
            extras_started.wrapping_sub(work_started),
            BLOCK_CYCLE_BUDGET,
        );
        while DWT::cycle_count().wrapping_sub(extras_started) < effective_budget {
            if let Ok(command) = performance.try_receive() {
                consumed = true;
                let topology = is_layer_setup(&command);
                feed.observe(command);
                ui.observe(command);
                engine.handle_control(command);
                if topology {
                    emit_playback_status(engine);
                }
                continue;
            }
            if let Ok(command) = controls.try_receive() {
                consumed = true;
                emit_control_diagnostics(&command);
                let topology = is_layer_setup(&command);
                feed.observe(command);
                ui.observe(command);
                engine.handle_control(command);
                if topology {
                    emit_playback_status(engine);
                }
                continue;
            }
            break;
        }
        let render_started = DWT::cycle_count();
        if consumed {
            QUEUE_SPACE.signal(());
        }
        #[cfg(feature = "audio-profiling")]
        profiler.end(RenderStage::ControlDrain);

        if action.render {
            #[cfg(feature = "audio-profiling")]
            engine.process_interleaved_profiled(&mut interleaved, 2, &mut profiler);
            #[cfg(not(feature = "audio-profiling"))]
            engine.process_interleaved(&mut interleaved, 2);
        }
        patch_transition.finish_block(&mut interleaved, action.render);

        while let Some(patterns) = engine.take_used_patterns() {
            programs.give_back(patterns);
        }

        #[cfg(feature = "audio-profiling")]
        profiler.begin(RenderStage::OutputCopy);
        copy_output(&interleaved, &mut output);
        usb_audio.push_block(&output);
        ui.set_voices(engine.active_voice_count());
        ui.set_voice_mask(engine.active_voice_mask());
        if cfg!(feature = "screen") {
            ui.add_output(&output);
            let edit = engine.edit_layer();
            let patterns = engine.patterns().map(|patterns| patterns.layer(edit));
            ui.set_playback(Playback::new(
                engine.sequencer_running(edit),
                patterns,
                engine.pattern_position(edit),
            ));
            let patch = engine.patch();
            feed.publish(
                mirror,
                patch.layer(edit),
                patterns,
                patch.mode,
                patch.split_point,
                edit,
            );
        }
        #[cfg(feature = "audio-profiling")]
        {
            profiler.end(RenderStage::OutputCopy);
            profiler.end_block();
        }

        let work_finished = DWT::cycle_count();
        let work_cycles = work_finished.wrapping_sub(work_started);
        if action.render {
            adaptive_control_budget.observe_render(work_finished.wrapping_sub(render_started));
        }
        if cfg!(feature = "screen") {
            ui.add_load(work_cycles, BLOCK_CYCLE_BUDGET);
        }
        if let Some(event) = perf_monitor.observe(work_cycles) {
            diagnostics::emit(event);
        }
    }
}

fn emit_playback_status(engine: &HardwareSynth) {
    let status = engine.playback_status();
    diagnostics::emit(diagnostics::Event::LayerPlayback {
        mode: match status.mode {
            LayerMode::Normal => 0,
            LayerMode::Stack => 1,
            LayerMode::Split => 2,
        },
        edit_layer: match status.edit_layer {
            LayerId::A => 0,
            LayerId::B => 1,
        },
        rendered_mask: status.rendered_mask,
        degraded: status.degraded,
    });
}

#[inline]
pub(crate) fn overruns_count() -> u32 {
    OVERRUNS_COUNT.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn underruns_count() -> u32 {
    UNDERRUNS_COUNT.load(Ordering::Relaxed)
}

async fn audio_unavailable(reason: &'static str) -> ! {
    diagnostics::emit(diagnostics::Event::AudioUnavailable { reason });
    loop {
        embassy_time::Timer::after_secs(3_600).await;
    }
}

#[cfg(feature = "diagnostics")]
fn emit_control_diagnostics(command: &ControlMessage) {
    if let ControlMessage::SetParam { param, value, .. } = *command
        && let Some(param) = ParamId::from_index(param)
    {
        diagnostics::emit(diagnostics::Event::Param { param, value });
    } else if let Some((_, route, parameter)) = ModulationParam::from_message(command) {
        diagnostics::emit(diagnostics::Event::ModulationParam { route, parameter });
    }
}

#[cfg(not(feature = "diagnostics"))]
#[inline(always)]
fn emit_control_diagnostics(_command: &ControlMessage) {}

pub(crate) fn fade_stereo_to_silence(output: &mut [(f32, f32)]) {
    let Some(&(left, right)) = output.last() else {
        return;
    };
    let length = output.len() as f32;
    for (index, frame) in output.iter_mut().enumerate() {
        let gain = 1.0 - (index + 1) as f32 / length;
        *frame = (left * gain, right * gain);
    }
}

#[cfg(feature = "audio-profiling")]
fn queue_profile(snapshot: profiling::Snapshot) {
    diagnostics::emit(diagnostics::Event::ProfileBlock {
        blocks: snapshot.blocks,
        over_budget_blocks: snapshot.overruns,
        average_cycles: snapshot.block_average,
        maximum_cycles: snapshot.block_max,
    });
    diagnostics::emit(diagnostics::Event::PerfStages {
        worst_block: false,
        cycles: snapshot.stage_average,
    });
    diagnostics::emit(diagnostics::Event::PerfStages {
        worst_block: true,
        cycles: snapshot.stage_worst_block,
    });
}

pub(crate) fn copy_output(interleaved: &[f32; BLOCK_LENGTH * 2], output: &mut Block) {
    for (frame, samples) in output.iter_mut().zip(interleaved.chunks_exact(2)) {
        *frame = (samples[0], samples[1]);
    }
}

#[inline]
fn increment_overruns() {
    OVERRUNS_COUNT.fetch_add(1, Ordering::Relaxed);
}

#[inline]
fn increment_underruns() {
    UNDERRUNS_COUNT.fetch_add(1, Ordering::Relaxed);
}

// I2C4 is not used by the Daisy BSP. Its event vector is reserved as a
// software-pended executor interrupt for deadline-critical audio work.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
unsafe extern "C" fn I2C4_EV() {
    unsafe { EXECUTOR.on_interrupt() }
}

#[cfg(test)]
mod tests {
    use super::fade_stereo_to_silence;

    #[test]
    fn recovery_block_fades_last_frame_to_zero() {
        let mut output = [(10.0, 10.0), (20.0, 20.0), (30.0, 30.0), (1.0, -1.0)];
        fade_stereo_to_silence(&mut output);

        assert_eq!(output[0], (0.75, -0.75));
        assert_eq!(output[1], (0.5, -0.5));
        assert_eq!(output[2], (0.25, -0.25));
        assert_eq!(output[3], (0.0, -0.0));
    }
}
