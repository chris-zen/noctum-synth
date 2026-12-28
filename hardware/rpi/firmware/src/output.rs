//! Runtime audio output selection, owned by the audio engine.
//!
//! Any thread (a UI, a MIDI handler, a signal handler) may call
//! [`set_audio_output`]; the audio loop fades out the current output, closes it,
//! opens the new one and fades in.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioOutput {
    /// The board's own DAC (first ALSA card that isn't the USB gadget).
    Onboard,
    /// The USB audio gadget, heard by the connected host.
    Usb,
}

impl AudioOutput {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "onboard" | "external" | "dac" => Some(Self::Onboard),
            "usb" | "gadget" => Some(Self::Usb),
            _ => None,
        }
    }

    /// The word the settings file keeps; [`AudioOutput::parse`] reads it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Onboard => "onboard",
            Self::Usb => "usb",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::Onboard => Self::Usb,
            Self::Usb => Self::Onboard,
        }
    }
}

static SELECTED: AtomicU8 = AtomicU8::new(0);

/// The output the engine should be playing on (it may still be switching).
pub fn audio_output() -> AudioOutput {
    if SELECTED.load(Ordering::Relaxed) == 1 {
        AudioOutput::Usb
    } else {
        AudioOutput::Onboard
    }
}

/// Request an output; takes effect within a few audio periods, with a fade.
pub fn set_audio_output(output: AudioOutput) {
    SELECTED.store((output == AudioOutput::Usb) as u8, Ordering::Relaxed);
}
