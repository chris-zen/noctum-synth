//! Real-time audio rendering on the interrupt executor.

use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m::peripheral::DWT;
use embassy_daisy::audio::{Audio, AudioResources, BLOCK_LENGTH, Block, Error as AudioError};
use embassy_executor::InterruptExecutor;
use embassy_futures::yield_now;
use embassy_stm32::interrupt;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;

#[cfg(feature = "audio-profiling")]
use synth_core::{RenderProfiler, RenderStage};
use synth_prophet::rev2::{
    ControlMessage, LayerId, LayerMode, Patch, SequencerFeedback, SynthEngineWithMemory,
};
use synth_prophet_rev2_panel::{
    PatchMirror, UiStatus,
    ui::{mirror::Feed, nav::Playback},
};

#[cfg(feature = "audio-profiling")]
use crate::profiling;
use crate::{diagnostics, indicator, patch_transition::PatchTransition, usb_audio::UsbAudioBuffer};

// Parameter traffic is isolated from performance events and coalesced by key.
pub use crate::control_budget::AdaptiveControlBudget;
pub use crate::control_queue::{CONTROL_QUEUE_CAPACITY, ControlQueue};
pub use crate::performance_queue::{PERFORMANCE_QUEUE_CAPACITY, PerformanceQueue};

pub const PATCH_QUEUE_CAPACITY: usize = 2;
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
pub type PatchQueue = Channel<CriticalSectionRawMutex, Patch, PATCH_QUEUE_CAPACITY>;

pub fn spawn(
    resources: AudioResources,
    engine: &'static mut HardwareSynth,
    controls: &'static ControlQueue,
    performance: &'static PerformanceQueue,
    patches: &'static PatchQueue,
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
        patches,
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
    patches: &'static PatchQueue,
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
    // Recording, and the step it writes next, of each layer.
    let mut recording = [None; 2];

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
        if let Ok(patch) = patches.try_receive() {
            consumed = true;
            patch_transition.enqueue(patch);
        }
        // A new program fades the output out, is applied in a silent block of
        // its own, and fades back in.
        let action = patch_transition.begin_block();
        if let Some(patch) = action.patch {
            engine.apply_patch_owned(patch);
            feed.program_changed();
            emit_playback_status(engine);
            adaptive_control_budget.reset();
        }

        if let Ok(command) = performance.try_receive() {
            consumed = true;
            let topology = is_topology_control(&command);
            feed.observe(&command);
            ui.observe(&command);
            engine.handle_control(command);
            if topology {
                emit_playback_status(engine);
            }
        } else if let Ok(command) = controls.try_receive() {
            consumed = true;
            emit_control_diagnostics(&command);
            let topology = is_topology_control(&command);
            feed.observe(&command);
            ui.observe(&command);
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
                let topology = is_topology_control(&command);
                feed.observe(&command);
                ui.observe(&command);
                engine.handle_control(command);
                if topology {
                    emit_playback_status(engine);
                }
                continue;
            }
            if let Ok(command) = controls.try_receive() {
                consumed = true;
                emit_control_diagnostics(&command);
                let topology = is_topology_control(&command);
                feed.observe(&command);
                ui.observe(&command);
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

        while let Some(feedback) = engine.pop_sequencer_feedback() {
            match feedback {
                SequencerFeedback::RecordStatus {
                    layer,
                    recording: active,
                    cursor,
                } => {
                    recorded(&mut recording, layer, active.then_some(cursor));
                    diagnostics::emit(diagnostics::Event::SequencerRecordStatus {
                        layer: u8::from(layer == LayerId::B),
                        recording: active,
                        cursor,
                    });
                }
                SequencerFeedback::StepChanged { layer, step, .. } => {
                    feed.changed();
                    // Recorded notes are part of the program.
                    ui.mark_edited();
                    diagnostics::emit(diagnostics::Event::SequencerStepChanged {
                        layer: u8::from(layer == LayerId::B),
                        step,
                    });
                }
                SequencerFeedback::RecordOverflow { layer, cursor } => {
                    diagnostics::emit(diagnostics::Event::SequencerRecordOverflow {
                        layer: u8::from(layer == LayerId::B),
                        cursor,
                    });
                }
            }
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
            let cursor = recording[usize::from(edit == LayerId::B)];
            ui.set_playback(Playback {
                running: engine.sequencer_running(edit),
                recording: cursor.is_some(),
                step: cursor.or_else(|| engine.sequencer_active_step(edit)),
                gated: engine.gated_active_steps(edit),
            });
            let patch = engine.patch();
            feed.publish(
                mirror,
                patch.layer(edit),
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

fn recorded(recording: &mut [Option<u8>; 2], layer: LayerId, cursor: Option<u8>) {
    recording[usize::from(layer == LayerId::B)] = cursor;
}

fn is_topology_control(command: &ControlMessage) -> bool {
    matches!(
        command,
        ControlMessage::SetLayerMode(_)
            | ControlMessage::SetSplitPoint(_)
            | ControlMessage::SetEditLayer(_)
    )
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
    match command {
        ControlMessage::SetParam { param, value, .. } => {
            diagnostics::emit(diagnostics::Event::Param {
                param: *param,
                value: *value,
            })
        }
        ControlMessage::SetModulationParam {
            route, parameter, ..
        } => diagnostics::emit(diagnostics::Event::ModulationParam {
            route: *route,
            parameter: *parameter,
        }),
        _ => {}
    }
}

#[cfg(not(feature = "diagnostics"))]
#[inline(always)]
fn emit_control_diagnostics(_command: &ControlMessage) {}

fn fade_stereo_to_silence(output: &mut [(f32, f32)]) {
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

fn copy_output(interleaved: &[f32; BLOCK_LENGTH * 2], output: &mut Block) {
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
