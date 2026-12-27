#![no_std]

#[cfg(all(test, not(target_arch = "arm")))]
extern crate std;

#[cfg(target_arch = "arm")]
pub mod audio;
#[cfg(feature = "chimera")]
pub mod chimera;
pub mod control_budget;
pub mod control_queue;
#[cfg(target_arch = "arm")]
pub mod diagnostics;
pub mod flash;
#[cfg(target_arch = "arm")]
pub mod indicator;
#[cfg(target_arch = "arm")]
pub mod memory;
#[cfg(target_arch = "arm")]
pub mod midi;
pub mod midi_control;
pub mod model;
#[cfg(target_arch = "arm")]
pub mod patch_transition;
pub mod performance_queue;
#[cfg(all(target_arch = "arm", feature = "audio-profiling"))]
pub mod profiling;
pub mod program;
pub mod program_queue;
#[cfg(target_arch = "arm")]
pub mod stack;
#[cfg(target_arch = "arm")]
mod start_up;
#[cfg(target_arch = "arm")]
pub mod synth;
#[cfg(all(target_arch = "arm", feature = "test-pattern"))]
pub mod test_pattern;
pub mod ui;
#[cfg(target_arch = "arm")]
pub mod usb_audio;
mod usb_audio_core;

#[cfg(target_arch = "arm")]
pub fn fatal(reason: &'static str) -> ! {
    defmt::error!("fatal firmware initialization failure: {=str}", reason);
    loop {
        cortex_m::asm::wfi();
    }
}
