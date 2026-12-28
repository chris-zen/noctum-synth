//! Unison: one note played on a stack of voices.
//!
//! The stack takes the first voices of the layer's blocks, always the same
//! ones, so a new note moves the voices that sound instead of allocating
//! others. Which note plays, from the keys that are held, is the caller's
//! choice.

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::{
    VOICES_PER_BLOCK,
    voice::{
        NoteGlide, NoteStart, VoiceAllocator, VoiceLanes, VoiceLocation, VoicesArrayOf,
        block_layout::voice_index,
    },
};

/// Voices a stack can hold: as many as [`VoiceAllocator`] manages.
const MAX_STACK: usize = 32;
/// Notes a [`ChordMemory`] can hold.
pub const CHORD_MEMORY_CAPACITY: usize = 16;

/// What a voice block needs to play in a unison stack and to slide from one
/// note to the next, besides [`VoiceLanes`].
pub trait UnisonLanes: VoiceLanes {
    /// Moves a lane's note, sounding or waiting, to another pitch and velocity
    /// without restarting its envelopes.
    fn retune(&mut self, lane: usize, note: u8, velocity: f32, tuning_cents: f32, glide: bool);
    /// Sets the fine tuning of every lane. A glide in progress goes on.
    fn set_tuning_cents(&mut self, tuning_cents: VoicesArrayOf<f32>);
}

/// Which notes the voices of a stack play.
#[derive(Debug, Clone, Copy)]
pub enum UnisonVoicing {
    /// This many voices on the root.
    Stack(usize),
    /// One voice per interval, in semitones above the root. Notes above 127
    /// are left out; without any note left, one voice plays the root.
    Chord(ChordMemory),
}

impl Default for UnisonVoicing {
    fn default() -> Self {
        Self::Stack(1)
    }
}

impl UnisonVoicing {
    /// Voices the voicing asks for, before the limits of the layer and of the
    /// note range.
    pub fn voice_count(&self) -> usize {
        match self {
            Self::Stack(count) => *count,
            Self::Chord(chord) => chord.len().max(1),
        }
    }

    /// The note of each voice, for a layer of `voice_count` voices.
    fn notes(&self, root: u8, voice_count: usize) -> ([u8; MAX_STACK], usize) {
        let limit = voice_count.min(MAX_STACK);
        let mut notes = [root; MAX_STACK];
        let intervals = match self {
            Self::Stack(count) => return (notes, (*count).min(limit)),
            Self::Chord(chord) => chord.intervals(),
        };
        let mut len = 0;
        let in_range = intervals
            .iter()
            .filter_map(|interval| root.checked_add(*interval))
            .filter(|note| *note < 128);
        for (slot, note) in notes[..limit].iter_mut().zip(in_range) {
            *slot = note;
            len += 1;
        }
        // Without a note in range, the first slot still holds the root.
        (notes, len.max(1))
    }
}

/// A chord as ascending intervals, in semitones, from its lowest note.
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChordMemory {
    intervals: [u8; CHORD_MEMORY_CAPACITY],
    len: u8,
}

impl Default for ChordMemory {
    fn default() -> Self {
        Self {
            intervals: [0; CHORD_MEMORY_CAPACITY],
            len: 0,
        }
    }
}

impl ChordMemory {
    /// Build chord memory from root-relative semitone intervals.
    pub fn from_intervals(intervals: &[u8]) -> Self {
        let mut memory = Self::default();
        let count = intervals.len().min(CHORD_MEMORY_CAPACITY);
        memory.intervals[..count].copy_from_slice(&intervals[..count]);
        memory.len = count as u8;
        memory
    }

    pub fn from_notes(notes: impl IntoIterator<Item = u8>) -> Self {
        let mut present = [false; 128];
        for note in notes {
            if note < 128 {
                present[usize::from(note)] = true;
            }
        }
        let Some(root) = present.iter().position(|held| *held) else {
            return Self::default();
        };
        let mut memory = Self::default();
        for (note, held) in present.iter().copied().enumerate().skip(root) {
            if held && memory.len() < CHORD_MEMORY_CAPACITY {
                memory.intervals[usize::from(memory.len)] = (note - root) as u8;
                memory.len += 1;
            }
        }
        memory
    }

    pub fn intervals(&self) -> &[u8] {
        &self.intervals[..self.len()]
    }

    pub fn len(&self) -> usize {
        usize::from(self.len).min(CHORD_MEMORY_CAPACITY)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// A note for the whole stack.
#[derive(Clone, Copy)]
pub struct UnisonNote {
    pub root: u8,
    pub velocity: f32,
    pub voicing: UnisonVoicing,
    /// Detune of the outermost voices, see [`unison_detune_cents`].
    pub detune_cents: f32,
    /// Restarts the envelopes of voices that already play in the stack,
    /// instead of only moving them to the new pitch.
    pub retrigger: bool,
    /// A key was pressed, rather than a note restored or fallen back to.
    pub key_press: bool,
    /// Voices that already play glide from their current pitch and ignore the
    /// start note.
    pub glide: NoteGlide,
}

/// Fine tuning of one voice of a stack: evenly spread from `-amount` for the
/// first voice to `amount` for the last.
pub fn unison_detune_cents(voice_index: usize, voice_count: usize, amount: f32) -> f32 {
    if voice_count <= 1 {
        return 0.0;
    }
    let position = 2.0 * voice_index as f32 / (voice_count - 1) as f32 - 1.0;
    position * amount
}

impl<const PACKS: usize> VoiceAllocator<PACKS> {
    /// Plays a note on the stack, and releases voices that it no longer needs.
    ///
    /// Call [`Self::clear_occupancy`] when changing between this and
    /// [`Self::poly_note_on`]: key releases do not end a stack's voices.
    pub fn unison_note_on<B: UnisonLanes>(&mut self, blocks: &mut [B], unison: UnisonNote) {
        let voice_count = blocks.len() * VOICES_PER_BLOCK;
        let (notes, stack_len) = unison.voicing.notes(unison.root, voice_count);
        self.release_unison_from(blocks, stack_len);

        for (voice_idx, note) in notes[..stack_len].iter().copied().enumerate() {
            let VoiceLocation { block_index, lane } = Self::voice_location(voice_idx);
            let block = &mut blocks[block_index];
            self.sustained.remove(voice_idx);
            let in_stack = self.held.contains(voice_idx) && block.active_note(lane).is_some();
            let tuning_cents = unison_detune_cents(voice_idx, stack_len, unison.detune_cents);
            let start = NoteStart {
                note,
                velocity: unison.velocity,
                key_press: unison.key_press,
                tuning_cents,
                glide: NoteGlide {
                    start_note: unison.glide.start_note.filter(|_| !in_stack),
                    enabled: unison.glide.enabled,
                },
            };
            if in_stack && unison.retrigger {
                // Not a steal: that fades the voice out first, and quick key
                // changes would overwrite the note that waits.
                block.retrigger(lane, start);
            } else if in_stack {
                block.retune(
                    lane,
                    note,
                    unison.velocity,
                    tuning_cents,
                    unison.glide.enabled,
                );
            } else if block.is_silent(lane) {
                block.start(lane, start);
            } else {
                block.steal(lane, start);
            }
            self.mark_held(voice_idx);
        }
    }

    /// Changes the detune of the notes that the stack plays.
    pub fn set_unison_detune<B: UnisonLanes>(&self, blocks: &mut [B], detune_cents: f32) {
        let stack_len = (0..blocks.len() * VOICES_PER_BLOCK)
            .take_while(|voice_idx| self.held.contains(*voice_idx))
            .count();
        for (block_index, block) in blocks.iter_mut().enumerate() {
            block.set_tuning_cents(core::array::from_fn(|lane| {
                let voice_idx = voice_index(block_index, lane);
                if voice_idx < stack_len {
                    unison_detune_cents(voice_idx, stack_len, detune_cents)
                } else {
                    0.0
                }
            }));
        }
    }

    /// Releases every voice of the stack, whatever the pedal does.
    pub fn release_unison<B: VoiceLanes>(&mut self, blocks: &mut [B]) {
        self.release_unison_from(blocks, 0);
    }

    fn release_unison_from<B: VoiceLanes>(&mut self, blocks: &mut [B], first_voice: usize) {
        for voice_idx in first_voice..blocks.len() * VOICES_PER_BLOCK {
            if !self.held.contains(voice_idx) {
                continue;
            }
            let VoiceLocation { block_index, lane } = Self::voice_location(voice_idx);
            blocks[block_index].release(lane);
            self.held.remove(voice_idx);
            self.sustained.remove(voice_idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOICES: usize = 4 * VOICES_PER_BLOCK;

    #[test]
    fn a_stack_plays_the_root_on_its_first_voices() {
        let (mut blocks, mut voices) = strings();
        voices.unison_note_on(&mut blocks, note(60, UnisonVoicing::Stack(3)));
        assert_eq!(playing(&blocks), [60, 60, 60]);
        assert_eq!(tuning(&blocks)[..3], [-10.0, 0.0, 10.0]);
    }

    #[test]
    fn a_stack_is_limited_to_the_voices_of_the_layer() {
        let (mut blocks, mut voices) = strings();
        voices.unison_note_on(&mut blocks, note(60, UnisonVoicing::Stack(100)));
        assert_eq!(playing(&blocks).len(), VOICES);
    }

    #[test]
    fn a_chord_leaves_out_notes_above_the_range() {
        let (mut blocks, mut voices) = strings();
        voices.unison_note_on(&mut blocks, note(120, chord(&[0, 4, 7, 12])));
        assert_eq!(playing(&blocks), [120, 124, 127]);
    }

    #[test]
    fn a_chord_without_notes_plays_the_root() {
        for intervals in [&[][..], &[12, 250]] {
            let (mut blocks, mut voices) = strings();
            voices.unison_note_on(&mut blocks, note(120, chord(intervals)));
            assert_eq!(playing(&blocks), [120]);
        }
    }

    #[test]
    fn a_second_note_moves_the_stack_or_retriggers_it() {
        for retrigger in [false, true] {
            let (mut blocks, mut voices) = strings();
            voices.unison_note_on(&mut blocks, note(60, UnisonVoicing::Stack(2)));
            let second = UnisonNote {
                retrigger,
                ..note(64, UnisonVoicing::Stack(2))
            };
            voices.unison_note_on(&mut blocks, second);
            assert_eq!(playing(&blocks), [64, 64]);
            let count = |field: fn(&Strings) -> usize| blocks.iter().map(field).sum::<usize>();
            assert_eq!(count(|block| block.starts), 2);
            assert_eq!(count(|block| block.retriggers), 2 * usize::from(retrigger));
            assert_eq!(count(|block| block.retunes), 2 * usize::from(!retrigger));
        }
    }

    #[test]
    fn a_smaller_voicing_releases_the_voices_it_does_not_use() {
        let (mut blocks, mut voices) = strings();
        voices.unison_note_on(&mut blocks, note(60, UnisonVoicing::Stack(4)));
        voices.unison_note_on(&mut blocks, note(60, UnisonVoicing::Stack(2)));
        assert_eq!(playing(&blocks), [60, 60]);
        voices.release_unison(&mut blocks);
        assert!(playing(&blocks).is_empty());
    }

    #[test]
    fn detune_changes_only_the_voices_of_the_stack() {
        let (mut blocks, mut voices) = strings();
        voices.unison_note_on(&mut blocks, note(60, UnisonVoicing::Stack(2)));
        voices.set_unison_detune(&mut blocks, 4.0);
        assert_eq!(tuning(&blocks)[..3], [-4.0, 4.0, 0.0]);
    }

    fn strings() -> ([Strings; 4], VoiceAllocator<4>) {
        (Default::default(), VoiceAllocator::new())
    }

    fn note(root: u8, voicing: UnisonVoicing) -> UnisonNote {
        UnisonNote {
            root,
            velocity: 1.0,
            voicing,
            detune_cents: 10.0,
            retrigger: true,
            key_press: true,
            glide: NoteGlide::default(),
        }
    }

    fn chord(intervals: &[u8]) -> UnisonVoicing {
        UnisonVoicing::Chord(ChordMemory::from_intervals(intervals))
    }

    fn playing(blocks: &[Strings]) -> heapless::Vec<u8, VOICES> {
        blocks
            .iter()
            .flat_map(|block| block.notes)
            .flatten()
            .collect()
    }

    fn tuning(blocks: &[Strings]) -> heapless::Vec<f32, VOICES> {
        blocks.iter().flat_map(|block| block.tuning).collect()
    }

    /// A block that records its notes and is silent once released.
    #[derive(Default)]
    struct Strings {
        notes: VoicesArrayOf<Option<u8>>,
        tuning: VoicesArrayOf<f32>,
        starts: usize,
        retriggers: usize,
        retunes: usize,
    }

    impl Strings {
        fn play(&mut self, lane: usize, note: u8, tuning_cents: f32) {
            self.notes[lane] = Some(note);
            self.tuning[lane] = tuning_cents;
        }
    }

    impl VoiceLanes for Strings {
        fn active_note(&self, lane: usize) -> Option<u8> {
            self.notes[lane]
        }

        fn is_silent(&self, lane: usize) -> bool {
            self.notes[lane].is_none()
        }

        fn is_released(&self, lane: usize) -> bool {
            self.notes[lane].is_none()
        }

        fn has_pending(&self, _lane: usize) -> bool {
            false
        }

        fn start(&mut self, lane: usize, note: NoteStart) {
            self.starts += 1;
            self.play(lane, note.note, note.tuning_cents);
        }

        fn retrigger(&mut self, lane: usize, note: NoteStart) {
            self.retriggers += 1;
            self.play(lane, note.note, note.tuning_cents);
        }

        fn steal(&mut self, lane: usize, note: NoteStart) {
            self.play(lane, note.note, note.tuning_cents);
        }

        fn release(&mut self, lane: usize) {
            self.notes[lane] = None;
        }
    }

    impl UnisonLanes for Strings {
        fn retune(&mut self, lane: usize, note: u8, _: f32, tuning_cents: f32, _: bool) {
            self.retunes += 1;
            self.play(lane, note, tuning_cents);
        }

        fn set_tuning_cents(&mut self, tuning_cents: VoicesArrayOf<f32>) {
            self.tuning = tuning_cents;
        }
    }
}
