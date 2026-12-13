//! What the screen reports, written by the real-time tasks.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use synth_micro_ui::{MidiLink, StatusBar};

/// Ticks of the display task that one burst of MIDI stays lit.
const ACTIVITY_TICKS: u8 = 3;

/// Lock-free state shared with the display task. Every writer only stores, so
/// none of them ever waits for the screen.
pub struct UiStatus {
    audio_streaming: AtomicBool,
    midi_connected: AtomicBool,
    midi_messages: AtomicU32,
    voices: AtomicU8,
}

impl UiStatus {
    pub const fn new() -> Self {
        Self {
            audio_streaming: AtomicBool::new(false),
            midi_connected: AtomicBool::new(false),
            midi_messages: AtomicU32::new(0),
            voices: AtomicU8::new(0),
        }
    }

    pub fn set_audio_streaming(&self, streaming: bool) {
        self.audio_streaming.store(streaming, Ordering::Relaxed);
    }

    pub fn set_midi_connected(&self, connected: bool) {
        self.midi_connected.store(connected, Ordering::Relaxed);
    }

    pub fn midi_activity(&self) {
        self.midi_messages.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_voices(&self, voices: usize) {
        self.voices
            .store(voices.min(u8::MAX.into()) as u8, Ordering::Relaxed);
    }
}

impl Default for UiStatus {
    fn default() -> Self {
        Self::new()
    }
}

/// The display task's view of a [`UiStatus`], which holds the MIDI flash.
#[cfg_attr(
    not(any(all(target_arch = "arm", feature = "screen"), test)),
    allow(dead_code)
)]
pub(crate) struct StatusReader {
    title: &'static str,
    seen_messages: u32,
    lit_ticks: u8,
    voice_capacity: u8,
}

#[cfg_attr(
    not(any(all(target_arch = "arm", feature = "screen"), test)),
    allow(dead_code)
)]
impl StatusReader {
    pub(crate) fn new(title: &'static str, voice_capacity: usize) -> Self {
        Self {
            title,
            seen_messages: 0,
            lit_ticks: 0,
            voice_capacity: voice_capacity.min(u8::MAX.into()) as u8,
        }
    }

    /// Call once per display tick.
    pub(crate) fn read(&mut self, status: &UiStatus) -> StatusBar {
        let messages = status.midi_messages.load(Ordering::Relaxed);
        if messages != self.seen_messages {
            self.seen_messages = messages;
            self.lit_ticks = ACTIVITY_TICKS;
        } else {
            self.lit_ticks = self.lit_ticks.saturating_sub(1);
        }
        let midi = if !status.midi_connected.load(Ordering::Relaxed) {
            MidiLink::Disconnected
        } else if self.lit_ticks > 0 {
            MidiLink::Activity
        } else {
            MidiLink::Connected
        };
        StatusBar {
            title: self.title,
            audio: status.audio_streaming.load(Ordering::Relaxed),
            midi,
            voices: status.voices.load(Ordering::Relaxed),
            voice_capacity: self.voice_capacity,
        }
    }
}

#[cfg(test)]
mod tests {
    use synth_micro_ui::MidiLink;

    use crate::ui::status::{ACTIVITY_TICKS, StatusReader, UiStatus};

    #[test]
    fn midi_activity_lights_for_a_few_ticks() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Noctum Micro 4", 4);
        status.set_midi_connected(true);
        status.midi_activity();

        for _ in 0..ACTIVITY_TICKS {
            assert_eq!(reader.read(&status).midi, MidiLink::Activity);
        }
        assert_eq!(reader.read(&status).midi, MidiLink::Connected);
    }

    #[test]
    fn a_disconnected_port_shows_no_activity() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Noctum Micro 4", 4);
        status.midi_activity();

        assert_eq!(reader.read(&status).midi, MidiLink::Disconnected);
    }

    #[test]
    fn reports_audio_and_voices() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Noctum Micro 4", 4);
        status.set_audio_streaming(true);
        status.set_voices(3);

        let bar = reader.read(&status);
        assert!(bar.audio);
        assert_eq!((bar.voices, bar.voice_capacity), (3, 4));
    }
}
