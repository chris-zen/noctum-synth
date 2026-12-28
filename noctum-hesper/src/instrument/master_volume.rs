//! The Master Volume curve, shared by MIDI, the front panel and what stores it.
//!
//! A step is a position of the control, as MIDI CC 7 sends it. The gain follows
//! the General MIDI volume curve, the square of the position, so equal turns
//! sound like similar steps.

use noctum_core::math::F32;

/// The step of full volume. Step 0 is silence.
pub const MASTER_VOLUME_STEPS: u8 = 127;

/// The gain of `step`.
pub fn master_volume_from_step(step: u8) -> f32 {
    let position = f32::from(step.min(MASTER_VOLUME_STEPS)) / f32::from(MASTER_VOLUME_STEPS);
    position * position
}

/// The step nearest to `gain`.
pub fn master_volume_step(gain: f32) -> u8 {
    let position = F32(gain.clamp(0.0, 1.0)).sqrt().as_f32();
    F32(position * f32::from(MASTER_VOLUME_STEPS))
        .round()
        .as_f32() as u8
}
