use rand_core::Rng;
use rand_core::SeedableRng;
use rand_pcg::Pcg32;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::{
    pressed_keys::PressedKeys,
    step_clock::{StepClock, StepClockEvent},
    tempo::ClockDivision,
};

/// Most held keys the arpeggiator plays. Further keys stay held, and the
/// pattern uses the most recently pressed [`MAX_ARP_NOTES`] of them.
pub const MAX_ARP_NOTES: usize = 16;
/// One pass over the held notes: up-down plays every note but the two ends twice.
const MAX_ARP_PATTERN_NOTES: usize = MAX_ARP_NOTES * 2;
pub const MAX_ARP_STEPS: usize = MAX_ARP_PATTERN_NOTES * 3 * 3;

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArpMode {
    #[default]
    Up,
    Down,
    UpDown,
    Assign,
    Random,
}

impl ArpMode {
    pub const ALL: [Self; 5] = [
        Self::Up,
        Self::Down,
        Self::UpDown,
        Self::Random,
        Self::Assign,
    ];

    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Down,
            2 => Self::UpDown,
            3 => Self::Assign,
            4 => Self::Random,
            _ => Self::Up,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Up => 0,
            Self::Down => 1,
            Self::UpDown => 2,
            Self::Assign => 3,
            Self::Random => 4,
        }
    }
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArpSustainMode {
    ArpHold,
    #[default]
    Sustain,
    ArpHoldMom,
}

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArpParams {
    pub enabled: bool,
    pub mode: ArpMode,
    pub range: u8,
    pub repeats: u8,
    pub relatch: bool,
    pub hold: bool,
    pub beat_sync: bool,
    pub sustain_mode: ArpSustainMode,
}

impl Default for ArpParams {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: ArpMode::Up,
            range: 1,
            repeats: 1,
            relatch: false,
            hold: false,
            beat_sync: false,
            sustain_mode: ArpSustainMode::default(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ArpStep {
    note: u8,
    velocity: f32,
}

/// What the arpeggiator asks its owner to do after an advance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArpEvent {
    Step(u8),
    Release(u8),
}

/// The arpeggiator: turns held notes into a stepped sequence of note events.
pub struct ArpEngine {
    params: ArpParams,
    held_notes: PressedKeys,
    /// Those of `held_notes` whose key is up, one bit each: they play only as
    /// long as hold or the pedal keeps them.
    released_notes: u128,
    pending_notes: PressedKeys,
    sequence: heapless::Vec<ArpStep, MAX_ARP_STEPS>,
    step: usize,
    current_note: Option<u8>,
    current_velocity: f32,
    clock: StepClock,
    sustain_pedal: bool,
    /// Whether it is the pedal that has turned hold on, until it is lifted.
    pedal_holds: bool,
    cycle_count: u32,
    needs_rebuild: bool,
}

impl ArpEngine {
    /// Creates an arpeggiator that runs at `sample_rate`.
    pub fn new(sample_rate: f32) -> Self {
        Self {
            params: ArpParams::default(),
            held_notes: PressedKeys::default(),
            released_notes: 0,
            pending_notes: PressedKeys::default(),
            sequence: heapless::Vec::new(),
            step: 0,
            current_note: None,
            current_velocity: 0.0,
            clock: StepClock::new(sample_rate),
            sustain_pedal: false,
            pedal_holds: false,
            cycle_count: 0,
            needs_rebuild: false,
        }
    }

    /// The current settings.
    pub fn params(&self) -> &ArpParams {
        &self.params
    }

    /// Replaces the settings. Turning the arpeggiator off forgets its notes, as
    /// [`Self::set_enabled`] does.
    pub fn set_params(&mut self, params: &ArpParams) {
        self.set_enabled(params.enabled);
        self.params = params.clone();
        self.params.hold |= self.pedal_holds;
        self.drop_released_notes();
        self.rebuild_sequence();
    }

    /// Turns the arpeggiator on or off.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.params.enabled == enabled {
            return;
        }
        self.params.enabled = enabled;
        if !enabled {
            self.clear();
        } else if !self.held_notes.is_empty() {
            self.rebuild_sequence();
        }
    }

    /// Sets the internal tempo in beats per minute.
    pub fn set_tempo_bpm(&mut self, tempo_bpm: f32) {
        self.clock.set_tempo_bpm(tempo_bpm);
    }

    /// Sets how many steps make up a beat.
    pub fn set_clock_division(&mut self, division: ClockDivision) {
        self.clock.set_division(division);
    }

    /// Chooses whether steps follow external MIDI clock ticks.
    pub fn set_external_clock(&mut self, external: bool) {
        self.clock.set_external(external);
    }

    /// Feeds one external MIDI clock tick.
    pub fn midi_clock_tick(&mut self) {
        self.clock.midi_tick();
    }

    /// Forgets the steps that are due while there is nothing to play: those that
    /// the MIDI clock counted, and the first ones of keys that went up before they
    /// played. Otherwise they all play at once on the next key. Call it after
    /// [`Self::midi_clock_tick`] and [`Self::note_off`]; with notes to play it does
    /// nothing.
    pub fn drop_missed_steps(&mut self) {
        if self.sequence.is_empty() {
            self.clock.drop_pending();
        }
    }

    /// Adds a held note.
    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        if self.params.relatch && !self.params.hold {
            self.held_notes.clear();
            self.released_notes = 0;
        }
        self.released_notes &= !(1 << note);
        if self.params.beat_sync && self.current_note.is_some() {
            self.pending_notes.press(note, velocity);
            return;
        }
        self.held_notes.press(note, velocity);
        self.rebuild_sequence();
    }

    /// Adds a held note in place of those that hold or the pedal keeps after
    /// their key is up; keys that are down stay. For an owner that relatches
    /// itself, with [`ArpParams::relatch`] off.
    pub fn relatch_note_on(&mut self, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        // No rebuild in between: an empty pattern would start a step at once.
        self.forget_released_notes();
        self.note_on(note, velocity);
    }

    /// Releases a note.
    pub fn note_off(&mut self, note: u8) {
        if note >= 128 {
            return;
        }
        self.pending_notes.release(note);
        if self.keeps_released_notes() {
            self.released_notes |= 1 << note;
        } else {
            self.held_notes.release(note);
            self.rebuild_sequence();
        }
    }

    /// Releases every note.
    pub fn all_notes_off(&mut self) {
        self.held_notes.clear();
        self.released_notes = 0;
        self.pending_notes.clear();
        self.sequence.clear();
        self.step = 0;
        self.current_note = None;
        self.clock.reset();
        self.cycle_count = 0;
        self.needs_rebuild = false;
    }

    /// Presses or releases the sustain pedal.
    pub fn set_sustain_pedal(&mut self, pressed: bool) {
        let was_pressed = self.sustain_pedal;
        self.sustain_pedal = pressed;
        if !pressed && core::mem::take(&mut self.pedal_holds) {
            self.params.hold = false;
        }

        match self.params.sustain_mode {
            ArpSustainMode::ArpHold => {
                if !was_pressed && pressed {
                    self.params.hold = !self.params.hold;
                }
            }
            ArpSustainMode::ArpHoldMom => {
                if !pressed && !self.params.hold {
                    self.held_notes.clear();
                }
            }
            ArpSustainMode::Sustain => {
                if !was_pressed && pressed {
                    self.params.hold = true;
                    self.pedal_holds = true;
                }
            }
        }
        self.drop_released_notes();
        self.rebuild_sequence();
    }

    /// Whether notes keep playing after their key is up.
    fn keeps_released_notes(&self) -> bool {
        let momentary = matches!(self.params.sustain_mode, ArpSustainMode::ArpHoldMom);
        self.params.hold || (self.sustain_pedal && momentary)
    }

    /// Ends the notes whose key is up, unless something still keeps them.
    fn drop_released_notes(&mut self) {
        if !self.keeps_released_notes() {
            self.forget_released_notes();
        }
    }

    /// Takes the notes whose key is up out of the held ones.
    fn forget_released_notes(&mut self) {
        let released = core::mem::take(&mut self.released_notes);
        for note in (0..128).filter(|note| released & (1 << note) != 0) {
            self.held_notes.release(note);
        }
    }

    /// Whether the sustain pedal is holding released notes in the pattern.
    pub fn sustain_forward(&self) -> bool {
        match self.params.sustain_mode {
            ArpSustainMode::ArpHold | ArpSustainMode::ArpHoldMom => false,
            ArpSustainMode::Sustain => true,
        }
    }

    /// Advances by `samples` frames and returns the event that falls in them, if any.
    pub fn advance(&mut self, samples: usize) -> Option<ArpEvent> {
        if self.needs_rebuild {
            self.needs_rebuild = false;
            self.rebuild_sequence();
        }

        if self.sequence.is_empty() {
            return self.current_note.take().map(ArpEvent::Release);
        }

        if self.clock.advance(samples) != Some(StepClockEvent::Boundary) {
            return None;
        }

        if self.step >= self.sequence.len() {
            if self.params.mode == ArpMode::Random {
                self.cycle_count = self.cycle_count.wrapping_add(1);
                self.rebuild_sequence();
            }
            self.step = 0;

            // At a cycle boundary (step just reset to 0), transfer any
            // beat-sync queued notes into held_notes by merging them in
            // (not replacing — notes held throughout the cycle must be
            // preserved).
            if self.params.beat_sync && !self.pending_notes.is_empty() {
                let pending = core::mem::take(&mut self.pending_notes);
                for (note, velocity) in pending.iter() {
                    self.held_notes.press(note, velocity);
                }
                self.rebuild_sequence();
                if self.sequence.is_empty() {
                    return self.current_note.take().map(ArpEvent::Release);
                }
            }
        }

        let step_note = self.sequence[self.step];
        self.step += 1;
        self.current_note = Some(step_note.note);
        self.current_velocity = step_note.velocity;
        Some(ArpEvent::Step(step_note.note))
    }

    /// The note currently sounding, if any.
    pub fn current_note(&self) -> Option<u8> {
        self.current_note
    }

    /// The velocity of the note currently sounding.
    pub fn current_velocity(&self) -> f32 {
        self.current_velocity
    }

    fn rebuild_sequence(&mut self) {
        let was_empty = self.sequence.is_empty();
        self.sequence.clear();

        if self.held_notes.is_empty() {
            self.step = 0;
            return;
        }

        // `held_notes` can hold every MIDI key (128 with hold or the pedal), so
        // this must not collect: `heapless` panics when a collect overflows.
        let surplus = self.held_notes.iter().count().saturating_sub(MAX_ARP_NOTES);
        let mut held: heapless::Vec<(u8, f32), MAX_ARP_NOTES> = heapless::Vec::new();
        for entry in self.held_notes.iter().skip(surplus) {
            let _ = held.push(entry);
        }

        match self.params.mode {
            ArpMode::Up | ArpMode::UpDown => sort_by_note(&mut held),
            ArpMode::Down => {
                sort_by_note(&mut held);
                held.reverse();
            }
            ArpMode::Random => {
                let seed = (self.cycle_count as u64)
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let mut rng = Pcg32::seed_from_u64(seed);
                for i in (1..held.len()).rev() {
                    let j = (rng.next_u32() as usize) % (i + 1);
                    held.swap(i, j);
                }
            }
            ArpMode::Assign => {}
        }

        let mut notes: heapless::Vec<(u8, f32), MAX_ARP_PATTERN_NOTES> = heapless::Vec::new();
        for item in &held {
            let _ = notes.push(*item);
        }
        if self.params.mode == ArpMode::UpDown && held.len() > 2 {
            // The way back down, without repeating the top or bottom note.
            for item in held.iter().rev().skip(1).take(held.len() - 2) {
                let _ = notes.push(*item);
            }
        }

        let range = self.params.range.clamp(1, 3) as usize;
        let repeats = self.params.repeats.clamp(1, 3) as usize;

        for octave in 0..range {
            let offset = (octave * 12) as u8;
            for (note, velocity) in &notes {
                let transposed = note.saturating_add(offset);
                if transposed > 127 {
                    continue;
                }
                for _ in 0..repeats {
                    let _ = self.sequence.push(ArpStep {
                        note: transposed,
                        velocity: *velocity,
                    });
                }
            }
        }

        if self.step >= self.sequence.len() {
            self.step = 0;
        }
        if was_empty {
            self.clock.trigger_immediate();
        }
    }

    fn clear(&mut self) {
        self.held_notes.clear();
        self.released_notes = 0;
        self.pending_notes.clear();
        self.sequence.clear();
        self.step = 0;
        self.current_note = None;
        self.current_velocity = 0.0;
        self.clock.reset();
        self.cycle_count = 0;
        self.needs_rebuild = false;
    }
}

/// Sorts held notes from low to high.
///
/// An insertion sort: there are at most [`MAX_ARP_NOTES`], and `slice::sort`
/// adds several kilobytes to the firmware image.
fn sort_by_note(notes: &mut [(u8, f32)]) {
    for end in 1..notes.len() {
        let mut index = end;
        while index > 0 && notes[index - 1].0 > notes[index].0 {
            notes.swap(index - 1, index);
            index -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    fn next_note(arp: &mut ArpEngine) -> u8 {
        loop {
            match arp.advance(1) {
                Some(ArpEvent::Step(note)) => return note,
                Some(ArpEvent::Release(_)) => continue,
                None => {}
            }
        }
    }

    #[test]
    fn arp_disabled_passes_no_notes() {
        let mut arp = ArpEngine::new(44100.0);
        assert!(arp.advance(1).is_none());
    }

    #[test]
    fn arp_up_mode_produces_ascending_sequence() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.note_on(67, 1.0);
        arp.note_on(60, 1.0);
        arp.note_on(72, 1.0);

        assert_eq!(next_note(&mut arp), 60);
        assert_eq!(next_note(&mut arp), 67);
        assert_eq!(next_note(&mut arp), 72);
    }

    #[test]
    fn arp_down_mode_produces_descending_sequence() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Down;
        arp.note_on(60, 1.0);
        arp.note_on(72, 1.0);
        arp.note_on(67, 1.0);

        assert_eq!(next_note(&mut arp), 72);
        assert_eq!(next_note(&mut arp), 67);
        assert_eq!(next_note(&mut arp), 60);
    }

    #[test]
    fn arp_assign_mode_preserves_press_order() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Assign;
        arp.note_on(72, 1.0);
        arp.note_on(60, 1.0);
        arp.note_on(67, 1.0);

        assert_eq!(next_note(&mut arp), 72);
        assert_eq!(next_note(&mut arp), 60);
        assert_eq!(next_note(&mut arp), 67);
    }

    #[test]
    fn more_held_keys_than_the_arp_plays_keeps_the_newest() {
        for mode in ArpMode::ALL {
            let mut arp = ArpEngine::new(44100.0);
            arp.params.enabled = true;
            arp.params.mode = mode;
            for note in 0..128 {
                arp.note_on(note, 1.0);
            }
            let cycle = if mode == ArpMode::UpDown {
                MAX_ARP_NOTES * 2 - 2
            } else {
                MAX_ARP_NOTES
            };
            let notes: Vec<u8> = (0..cycle).map(|_| next_note(&mut arp)).collect();
            assert!(
                notes.iter().all(|note| *note >= 128 - MAX_ARP_NOTES as u8),
                "{mode:?}: {notes:?}"
            );
        }
    }

    #[test]
    fn updown_with_every_slot_held_plays_the_whole_way_down() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::UpDown;
        for note in 0..MAX_ARP_NOTES as u8 {
            arp.note_on(note, 1.0);
        }
        let notes: Vec<u8> = (0..30).map(|_| next_note(&mut arp)).collect();
        let expected: Vec<u8> = (0..16).chain((1..15).rev()).collect();
        assert_eq!(notes, expected);
    }

    #[test]
    fn arp_range_2_octaves_duplicates_notes() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.range = 2;
        arp.note_on(60, 1.0);

        assert_eq!(next_note(&mut arp), 60);
        assert_eq!(next_note(&mut arp), 72);
    }

    #[test]
    fn arp_range_3_octaves() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.range = 3;
        arp.note_on(60, 1.0);

        assert_eq!(next_note(&mut arp), 60);
        assert_eq!(next_note(&mut arp), 72);
        assert_eq!(next_note(&mut arp), 84);
    }

    #[test]
    fn arp_repeats_2() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.repeats = 2;
        arp.note_on(60, 1.0);

        assert_eq!(next_note(&mut arp), 60);
        assert_eq!(next_note(&mut arp), 60);
    }

    #[test]
    fn arp_updown_mode() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::UpDown;
        arp.note_on(60, 1.0);
        arp.note_on(64, 1.0);
        arp.note_on(67, 1.0);

        let notes: Vec<u8> = (0..5).map(|_| next_note(&mut arp)).collect();
        assert_eq!(notes, &[60, 64, 67, 64, 60]);
    }

    #[test]
    fn arp_hold_latches_after_release() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.hold = true;
        arp.note_on(60, 1.0);
        arp.note_off(60);

        assert_eq!(next_note(&mut arp), 60);
    }

    #[test]
    fn notes_without_a_key_end_when_hold_does() {
        for pedal in [false, true] {
            let mut arp = ArpEngine::new(44100.0);
            let mut params = ArpParams {
                enabled: true,
                hold: !pedal,
                ..ArpParams::default()
            };
            arp.set_params(&params);
            arp.set_sustain_pedal(pedal);
            arp.note_on(60, 1.0);
            arp.note_on(64, 1.0);
            arp.note_off(60);
            assert_eq!(next_note(&mut arp), 60, "it is kept");

            params.hold = false;
            arp.set_params(&params);
            arp.set_sustain_pedal(false);
            assert_eq!(next_note(&mut arp), 64);
            assert_eq!(next_note(&mut arp), 64, "only the key that is down");
        }
    }

    #[test]
    fn a_relatched_note_replaces_the_kept_ones_and_not_the_keys_down() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.hold = true;
        arp.note_on(60, 1.0);
        arp.note_on(64, 1.0);
        arp.note_off(64);
        arp.relatch_note_on(67, 1.0);
        let notes: Vec<u8> = (0..4).map(|_| next_note(&mut arp)).collect();
        assert_eq!(notes, [60, 67, 60, 67]);
    }

    #[test]
    fn a_key_pressed_again_outlasts_hold() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.set_sustain_pedal(true);
        arp.note_on(60, 1.0);
        arp.note_off(60);
        arp.note_on(60, 1.0);
        arp.set_sustain_pedal(false);
        assert_eq!(next_note(&mut arp), 60);
    }

    #[test]
    fn arp_relatch_clears_on_new_press() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.relatch = true;
        arp.note_on(60, 1.0);
        arp.note_on(64, 1.0);

        assert_eq!(next_note(&mut arp), 64);
    }

    #[test]
    fn arp_beat_sync_queues_pending_keys() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.beat_sync = true;
        arp.note_on(72, 1.0);

        // First note plays immediately
        assert_eq!(next_note(&mut arp), 72);

        // Add new note while arp is running — queued in pending, NOT immediate
        arp.note_on(60, 1.0);

        // The single-note [72] cycle wraps immediately on the next advance,
        // triggering beat_sync merge: held_notes → [72, 60], rebuilds as
        // [60, 72] (ascending).  Next plays the first note of the new sequence.
        assert_eq!(next_note(&mut arp), 60);

        // Then the higher note
        assert_eq!(next_note(&mut arp), 72);

        // Wraps back to 60
        assert_eq!(next_note(&mut arp), 60);
    }

    #[test]
    fn arp_beat_sync_preserves_notes_held_throughout_cycle() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.beat_sync = true;

        // Press two notes before any step fires.  Both go to held_notes because
        // beat_sync only queues notes AFTER the arp has started playing.
        arp.note_on(60, 1.0);
        arp.note_on(72, 1.0);

        // Sequence: [60, 72]
        assert_eq!(next_note(&mut arp), 60);

        // Press a third note — now queued in pending because current_note is set.
        arp.note_on(67, 1.0);

        // Plays 72 from the current cycle.
        assert_eq!(next_note(&mut arp), 72);

        // Wraps: step 0 → beat_sync merges pending 67 → sequence [60, 67, 72].
        assert_eq!(next_note(&mut arp), 60);
        assert_eq!(next_note(&mut arp), 67);
        assert_eq!(next_note(&mut arp), 72);

        // Full cycle wraps cleanly.
        assert_eq!(next_note(&mut arp), 60);
    }

    #[test]
    fn arp_disable_clears_all() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.note_on(60, 1.0);
        arp.set_enabled(false);
        assert!(arp.advance(1).is_none());
    }

    #[test]
    fn arp_tempo_changes_step_rate() {
        let mut arp = ArpEngine::new(48000.0);
        arp.set_tempo_bpm(120.0);
        let s1 = arp.clock.nominal_samples_per_step();
        arp.set_tempo_bpm(60.0);
        assert!((arp.clock.nominal_samples_per_step() - s1 * 2.0).abs() < 0.01);
    }

    #[test]
    fn clock_ticks_without_keys_do_not_pile_up_as_steps() {
        for drop in [false, true] {
            let mut arp = ArpEngine::new(48_000.0);
            arp.set_enabled(true);
            arp.set_external_clock(true);
            for _ in 0..24 * 8 {
                arp.midi_clock_tick();
                if drop {
                    arp.drop_missed_steps();
                }
            }
            arp.note_on(60, 1.0);
            let steps = (0..100).filter(|_| arp.advance(1).is_some()).count();
            assert_eq!(steps, if drop { 1 } else { 9 });
        }
    }

    #[test]
    fn arp_clock_division_changes_step_rate() {
        let mut arp = ArpEngine::new(48000.0);
        arp.set_tempo_bpm(120.0);
        arp.set_clock_division(ClockDivision::Quarter);
        let s1 = arp.clock.nominal_samples_per_step();
        arp.set_clock_division(ClockDivision::Sixteenth);
        assert!((arp.clock.nominal_samples_per_step() - s1 / 4.0).abs() < 0.01);
    }

    #[test]
    fn arp_sustain_arp_hold_toggles_hold() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.sustain_mode = ArpSustainMode::ArpHold;
        arp.note_on(60, 1.0);
        arp.set_sustain_pedal(true);
        assert!(arp.params.hold);
        arp.set_sustain_pedal(false);
        arp.set_sustain_pedal(true);
        assert!(!arp.params.hold);
    }

    #[test]
    fn arp_sustain_mom_stops_on_release() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.params.sustain_mode = ArpSustainMode::ArpHoldMom;
        arp.note_on(60, 1.0);
        arp.set_sustain_pedal(true);
        assert!(!arp.sequence.is_empty());
        arp.set_sustain_pedal(false);
        assert!(arp.sequence.is_empty());
    }

    #[test]
    fn arp_sustain_forward_returns_true_for_sustain_mode() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.sustain_mode = ArpSustainMode::Sustain;
        assert!(arp.sustain_forward());
        arp.params.sustain_mode = ArpSustainMode::ArpHold;
        assert!(!arp.sustain_forward());
        arp.params.sustain_mode = ArpSustainMode::ArpHoldMom;
        assert!(!arp.sustain_forward());
    }

    #[test]
    fn arp_releasing_last_key_returns_current_note_as_stuck_release() {
        let mut arp = ArpEngine::new(44100.0);
        arp.params.enabled = true;
        arp.params.mode = ArpMode::Up;
        arp.note_on(60, 1.0);

        // Start playing
        let n = next_note(&mut arp);
        assert_eq!(n, 60);
        assert!(arp.current_note().is_some());

        // Release the key (no hold)
        arp.note_off(60);

        // The current note should be returned as a release event
        let released = arp.advance(1);
        assert_eq!(released, Some(ArpEvent::Release(60)));
        assert!(arp.current_note().is_none());

        // Subsequent calls return None
        assert!(arp.advance(1).is_none());
    }
}
