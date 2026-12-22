//! What the screen reports, written by the real-time tasks.

use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use synth_prophet::rev2::{ControlMessage, master_volume_step};

use crate::ui::{
    nav::{Loaded, Playback},
    views::status_bar::{MidiLink, StatusBar, meter_segments},
};

/// Ticks of the display task that one burst of MIDI stays lit.
const ACTIVITY_TICKS: u8 = 3;
/// Ticks over which the load shown is the worst block's, so it can be read.
const LOAD_TICKS: u8 = 15;
/// Master Volume steps up to here, -24 dB, are shown in the status bar.
const QUIET_STEP: u8 = 31;
/// No stored program is playing.
const NO_PROGRAM: u16 = u16::MAX;
/// Set once what plays differs from the stored program.
const EDITED: u32 = 1 << 31;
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
    /// The voices that sound, one bit each.
    voice_mask: AtomicU32,
    /// Highest left and right output peaks since the screen last looked, as the
    /// bits of a non-negative `f32`, which order like the numbers.
    peaks: [AtomicU32; 2],
    /// Highest block load since the screen last looked, in percent.
    load: AtomicU8,
    /// The sequencer of the edit layer.
    playback: AtomicU32,
    /// The step of each gated track, a byte each, stored as `step` is.
    gated_steps: AtomicU32,
    /// [`EDITED`], a count of the programs taken, then the bank and program
    /// playing, a byte each.
    program: AtomicU32,
    /// The bits of the Master Volume gain last sent to the engine.
    master_volume: AtomicU32,
}

impl UiStatus {
    pub const fn new() -> Self {
        Self {
            audio_streaming: AtomicBool::new(false),
            midi_connected: AtomicBool::new(false),
            midi_messages: AtomicU32::new(0),
            voices: AtomicU8::new(0),
            voice_mask: AtomicU32::new(0),
            peaks: [AtomicU32::new(0), AtomicU32::new(0)],
            load: AtomicU8::new(0),
            playback: AtomicU32::new(0),
            gated_steps: AtomicU32::new(0),
            program: AtomicU32::new(NO_PROGRAM as u32),
            // The engine starts at full volume.
            master_volume: AtomicU32::new(1.0f32.to_bits()),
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

    /// Which voices sound: bit `n` for voice slot `n`.
    pub fn set_voice_mask(&self, mask: u32) {
        self.voice_mask.store(mask, Ordering::Relaxed);
    }

    pub fn set_playback(&self, playback: Playback) {
        let mut bits = u32::from(plus_one(playback.step)) << STEP_SHIFT;
        if playback.running {
            bits |= RUNNING;
        }
        if playback.recording {
            bits |= RECORDING;
        }
        self.playback.store(bits, Ordering::Relaxed);
        let gated = playback.gated.map(plus_one);
        self.gated_steps
            .store(u32::from_le_bytes(gated), Ordering::Relaxed);
    }

    pub fn playback(&self) -> Playback {
        let bits = self.playback.load(Ordering::Relaxed);
        let step = (bits >> STEP_SHIFT) as u8;
        let gated = self.gated_steps.load(Ordering::Relaxed).to_le_bytes();
        Playback {
            running: bits & RUNNING != 0,
            recording: bits & RECORDING != 0,
            step: step.checked_sub(1),
            gated: gated.map(|step| step.checked_sub(1)),
        }
    }

    /// A stored program now plays; `bank` and `program` from 0.
    pub fn set_program(&self, bank: u8, program: u8) {
        self.replace_program(u16::from_be_bytes([bank, program]));
    }

    /// What plays came from elsewhere, such as a MIDI edit buffer.
    pub fn clear_program(&self) {
        self.replace_program(NO_PROGRAM);
    }

    /// Takes note of a command on its way to the engine. Says whether it
    /// changes the patch.
    pub fn observe(&self, command: &ControlMessage) -> bool {
        // The engine ignores what is not a number, and so does the screen.
        if let ControlMessage::SetMasterVolume(gain) = *command
            && !gain.is_nan()
        {
            self.master_volume
                .store(gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
        let changes = changes_program(command);
        if changes {
            self.mark_edited();
        }
        changes
    }

    /// The Master Volume gain, 0 to 1.
    pub fn master_volume(&self) -> f32 {
        f32::from_bits(self.master_volume.load(Ordering::Relaxed))
    }

    /// What plays no longer matches the stored program.
    pub fn mark_edited(&self) {
        self.program.fetch_or(EDITED, Ordering::Relaxed);
    }

    /// `bank` and `program` were stored over. If that one is playing, it now
    /// differs from what is stored, and its name must be read again.
    pub fn stored_over(&self, bank: u8, program: u8) {
        let id = u16::from_be_bytes([bank, program]);
        // An error means another program plays, which changes nothing.
        let _ = self
            .program
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |stored| {
                (stored as u16 == id).then(|| EDITED | next_program(stored, id))
            });
    }

    pub fn program(&self) -> Loaded {
        let stored = self.program.load(Ordering::Relaxed);
        let id = stored as u16;
        let [bank, program] = id.to_be_bytes();
        Loaded {
            count: count_of(stored),
            program: (id != NO_PROGRAM).then_some((bank, program)),
            edited: stored & EDITED != 0,
        }
    }

    fn replace_program(&self, id: u16) {
        // The closure always returns a value, so the update cannot fail.
        let _ = self
            .program
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |stored| {
                Some(next_program(stored, id))
            });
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

fn count_of(stored: u32) -> u16 {
    ((stored & !EDITED) >> 16) as u16
}

/// A step as stored: plus one, so that zero means none.
fn plus_one(step: Option<u8>) -> u8 {
    step.map_or(0, |step| step.saturating_add(1))
}

/// The word after `stored` for program `id`, as taken and not yet edited.
fn next_program(stored: u32, id: u16) -> u32 {
    let count = (count_of(stored) + 1) & count_of(u32::MAX);
    u32::from(count) << 16 | u32::from(id)
}

/// Whether `command`, from the front panel or MIDI, leaves what plays different
/// from the stored program.
fn changes_program(command: &ControlMessage) -> bool {
    match command {
        ControlMessage::SetParam { .. }
        | ControlMessage::SetUnisonChord { .. }
        | ControlMessage::SetModulation { .. }
        | ControlMessage::SetModulationParam { .. }
        | ControlMessage::SetSequence { .. }
        | ControlMessage::ClearSequence { .. }
        | ControlMessage::SetLayerMode(_)
        | ControlMessage::SetSplitPoint(_) => true,
        _ => false,
    }
}

impl Default for UiStatus {
    fn default() -> Self {
        Self::new()
    }
}

/// The display task's view of a [`UiStatus`], which holds the MIDI flash, the
/// falling meters and the load on show.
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
            // The panel knows the layer.
            layer: None,
            levels: self.levels,
            load: self.load,
            audio: status.audio_streaming.load(Ordering::Relaxed),
            midi,
            playing: status.playback().running,
            voices: status.voices.load(Ordering::Relaxed),
            voice_mask: status.voice_mask.load(Ordering::Relaxed),
            voice_capacity: self.voice_capacity,
            quiet_volume: Some(master_volume_step(status.master_volume()))
                .filter(|&step| step <= QUIET_STEP),
        }
    }
}

#[cfg(test)]
mod tests {

    use synth_prophet::rev2::{ControlMessage, master_volume_from_step};

    use crate::ui::{
        nav::{Loaded, Playback},
        status::{ACTIVITY_TICKS, LOAD_TICKS, StatusReader, UiStatus},
        views::status_bar::MidiLink,
    };

    #[test]
    fn only_a_very_low_master_volume_is_shown() {
        let status = UiStatus::new();
        let mut reader = StatusReader::new("Micro 4", 4);
        assert_eq!(reader.read(&status).quiet_volume, None);
        for (step, shown) in [(32, None), (31, Some(31)), (0, Some(0)), (127, None)] {
            let gain = master_volume_from_step(step);
            status.observe(&ControlMessage::SetMasterVolume(gain));
            assert_eq!(reader.read(&status).quiet_volume, shown, "step {step}");
        }
    }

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
        assert_eq!(status.program(), Loaded::default());

        let playback = Playback {
            running: true,
            recording: false,
            step: Some(63),
            gated: [Some(0), None, Some(15), Some(7)],
        };
        status.set_playback(playback);
        status.set_program(7, 127);
        assert_eq!(status.playback(), playback);
        assert_eq!(status.program().program, Some((7, 127)));

        // Loading the same program again is still news.
        let first = status.program();
        status.set_program(7, 127);
        assert_ne!(status.program(), first);
        status.clear_program();
        assert_eq!(status.program().program, None);
    }

    #[test]
    fn storing_over_the_program_playing_marks_it() {
        let status = UiStatus::new();
        status.set_program(1, 2);
        let taken = status.program();

        status.stored_over(1, 3);
        assert_eq!(status.program(), taken);

        status.stored_over(1, 2);
        assert!(status.program().edited);
        assert_eq!(status.program().program, Some((1, 2)));
        // The count moved, so the name is read again.
        assert_ne!(status.program().count, taken.count);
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
        assert!(!bar.playing);

        status.set_playback(Playback {
            running: true,
            ..Playback::default()
        });
        assert!(reader.read(&status).playing);
    }
}
