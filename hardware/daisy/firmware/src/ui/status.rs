//! What the screen reports, written by the real-time tasks.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, Ordering};

use crate::ui::{
    nav::Playback,
    views::status_bar::{MidiLink, StatusBar, meter_segments},
};

/// Ticks of the display task that one burst of MIDI stays lit.
const ACTIVITY_TICKS: u8 = 3;
/// Ticks over which the load shown is the worst block's, so it can be read.
const LOAD_TICKS: u8 = 15;
/// No program has been loaded yet.
const NO_PROGRAM: u16 = u16::MAX;
const RUNNING: u32 = 1;
const RECORDING: u32 = 2;
/// The sounding step, plus one so that zero means none, starts at this bit.
const STEP_SHIFT: u32 = 8;

/// Lock-free state shared with the display task. Every writer only stores, so
/// none of them ever waits for the screen.
pub struct UiStatus {
    audio_streaming: AtomicBool,
    midi_connected: AtomicBool,
    midi_messages: AtomicU32,
    voices: AtomicU8,
    /// Highest left and right output peaks since the screen last looked, as the
    /// bits of a non-negative `f32`, which order like the numbers.
    peaks: [AtomicU32; 2],
    /// Highest block load since the screen last looked, in percent.
    load: AtomicU8,
    /// The sequencer of the edit layer.
    playback: AtomicU32,
    /// Bank and program playing, a byte each.
    program: AtomicU16,
}

impl UiStatus {
    pub const fn new() -> Self {
        Self {
            audio_streaming: AtomicBool::new(false),
            midi_connected: AtomicBool::new(false),
            midi_messages: AtomicU32::new(0),
            voices: AtomicU8::new(0),
            peaks: [AtomicU32::new(0), AtomicU32::new(0)],
            load: AtomicU8::new(0),
            playback: AtomicU32::new(0),
            program: AtomicU16::new(NO_PROGRAM),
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

    pub fn set_playback(&self, playback: Playback) {
        let step = playback.step.map_or(0, |step| u32::from(step) + 1);
        let mut bits = step << STEP_SHIFT;
        if playback.running {
            bits |= RUNNING;
        }
        if playback.recording {
            bits |= RECORDING;
        }
        self.playback.store(bits, Ordering::Relaxed);
    }

    pub fn playback(&self) -> Playback {
        let bits = self.playback.load(Ordering::Relaxed);
        let step = bits >> STEP_SHIFT;
        Playback {
            running: bits & RUNNING != 0,
            recording: bits & RECORDING != 0,
            step: (step > 0).then(|| (step - 1) as u8),
        }
    }

    /// The stored program now playing, both from 0.
    pub fn set_program(&self, bank: u8, program: u8) {
        self.program
            .store(u16::from_be_bytes([bank, program]), Ordering::Relaxed);
    }

    pub fn program(&self) -> Option<(u8, u8)> {
        let stored = self.program.load(Ordering::Relaxed);
        let [bank, program] = stored.to_be_bytes();
        (stored != NO_PROGRAM).then_some((bank, program))
    }

    /// Meters one block of stereo output.
    pub fn add_output(&self, frames: &[(f32, f32)]) {
        let (left, right) = frames
            .iter()
            .fold((0.0f32, 0.0f32), |(left, right), frame| {
                (left.max(frame.0.abs()), right.max(frame.1.abs()))
            });
        self.peaks[0].fetch_max(left.to_bits(), Ordering::Relaxed);
        self.peaks[1].fetch_max(right.to_bits(), Ordering::Relaxed);
    }

    /// Records the cycles one block took out of the `budget` it has.
    pub fn add_load(&self, cycles: u32, budget: u32) {
        let percent = cycles.div_ceil((budget / 100).max(1));
        self.load
            .fetch_max(percent.min(u8::MAX.into()) as u8, Ordering::Relaxed);
    }
}

impl Default for UiStatus {
    fn default() -> Self {
        Self::new()
    }
}

/// The display task's view of a [`UiStatus`], which holds the MIDI flash, the
/// falling meters and the load on show.
#[cfg_attr(
    not(any(all(target_arch = "arm", feature = "screen"), test)),
    allow(dead_code)
)]
pub(crate) struct StatusReader {
    title: &'static str,
    seen_messages: u32,
    lit_ticks: u8,
    voice_capacity: u8,
    levels: [u8; 2],
    load: u8,
    worst_load: u8,
    load_ticks: u8,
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
            levels: [0; 2],
            load: 0,
            worst_load: 0,
            load_ticks: 0,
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
        // The meters jump up and fall one segment a tick.
        for (level, peak) in self.levels.iter_mut().zip(&status.peaks) {
            let peak = f32::from_bits(peak.swap(0, Ordering::Relaxed));
            *level = meter_segments(peak).max(level.saturating_sub(1));
        }
        self.worst_load = self.worst_load.max(status.load.swap(0, Ordering::Relaxed));
        self.load_ticks += 1;
        if self.load_ticks >= LOAD_TICKS {
            self.load = self.worst_load;
            self.worst_load = 0;
            self.load_ticks = 0;
        }
        StatusBar {
            title: self.title,
            levels: self.levels,
            load: self.load,
            audio: status.audio_streaming.load(Ordering::Relaxed),
            midi,
            voices: status.voices.load(Ordering::Relaxed),
            voice_capacity: self.voice_capacity,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::{
        nav::Playback,
        status::{ACTIVITY_TICKS, LOAD_TICKS, StatusReader, UiStatus},
        views::status_bar::MidiLink,
    };

    #[test]
    fn midi_activity_lights_for_a_few_ticks() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4);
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
        let mut reader = StatusReader::new("Micro 4", 4);
        status.midi_activity();

        assert_eq!(reader.read(&status).midi, MidiLink::Disconnected);
    }

    #[test]
    fn meters_jump_up_and_fall_a_segment_a_tick() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4);
        status.add_output(&[(0.25, -1.0), (-0.5, 0.0)]);

        assert_eq!(reader.read(&status).levels, [13, 16]);
        assert_eq!(reader.read(&status).levels, [12, 15]);
    }

    #[test]
    fn load_shows_the_worst_block_of_each_window() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4);
        status.add_load(160_000, 320_000);
        status.add_load(268_800, 320_000);
        status.add_load(32_000, 320_000);

        for _ in 1..LOAD_TICKS {
            assert_eq!(reader.read(&status).load, 0);
        }
        assert_eq!(reader.read(&status).load, 84);
    }

    #[test]
    fn playback_and_program_come_back_as_stored() {
        let status = UiStatus::new();
        assert_eq!(status.playback(), Playback::default());
        assert_eq!(status.program(), None);

        let playback = Playback {
            running: true,
            recording: false,
            step: Some(63),
        };
        status.set_playback(playback);
        status.set_program(7, 127);
        assert_eq!(status.playback(), playback);
        assert_eq!(status.program(), Some((7, 127)));
    }

    #[test]
    fn reports_audio_and_voices() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4);
        status.set_audio_streaming(true);
        status.set_voices(3);

        let bar = reader.read(&status);
        assert!(bar.audio);
        assert_eq!((bar.voices, bar.voice_capacity), (3, 4));
    }
}
