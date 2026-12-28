//! Which voice plays which note: allocation, stealing, sustain and ownership.
//!
//! [`VoiceAllocator`] works on a slice of voice blocks and knows nothing about
//! how they sound. An instrument implements [`VoiceLanes`] for its block. The
//! trait describes a whole block, and notes address one lane of it, so the
//! SIMD layout stays inside the block.

use crate::{
    VOICES_PER_BLOCK,
    fixed_index_list::FixedIndexList,
    voice::{NoteGlide, UnisonLanes, VoicesArrayOf, block_layout, unison_detune_cents},
};

/// Unison in polyphony: the voices that each note takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyStack {
    /// Voices for a note, at least 1. A layer with `n` voices plays
    /// `n / voices` notes.
    pub voices: usize,
    /// Detune of the outermost voices of a note.
    pub detune_cents: f32,
}

impl Default for KeyStack {
    fn default() -> Self {
        Self {
            voices: 1,
            detune_cents: 0.0,
        }
    }
}

/// A note for one lane.
#[derive(Clone, Copy)]
pub struct NoteStart {
    pub note: u8,
    pub velocity: f32,
    /// A key was pressed, rather than a note restored or repeated.
    pub key_press: bool,
    /// Fine tuning on top of the note, for unison stacks.
    pub tuning_cents: f32,
    pub glide: NoteGlide,
}

/// The notes of one voice block, one per lane.
pub trait VoiceLanes {
    /// Note the lane plays or is about to play; `None` once it is released.
    fn active_note(&self, lane: usize) -> Option<u8>;
    /// Whether the lane makes no sound and has no note waiting.
    fn is_silent(&self, lane: usize) -> bool;
    /// Whether the lane's note has ended and none waits; it may still sound.
    fn is_released(&self, lane: usize) -> bool;
    /// Whether a note waits for the lane to fade out, after [`Self::steal`].
    fn has_pending(&self, lane: usize) -> bool;

    /// Starts a note on a silent lane.
    fn start(&mut self, lane: usize, note: NoteStart);
    /// Restarts the envelopes of a sounding lane without a gap.
    fn retrigger(&mut self, lane: usize, note: NoteStart);
    /// Fades the lane out quickly, then starts the note. While a fade runs, a
    /// second call only replaces the note that waits.
    fn steal(&mut self, lane: usize, note: NoteStart);
    /// Ends the lane's note, which then follows its release.
    fn release(&mut self, lane: usize);
    /// Ends the note of every lane.
    fn release_all(&mut self) {
        for lane in 0..VOICES_PER_BLOCK {
            self.release(lane);
        }
    }
}

/// Note bookkeeping for one layer of up to `PACKS` voice blocks.
///
/// Voices are numbered block by block from the start of the slice that every
/// call passes, which must be the same blocks until [`Self::clear_occupancy`].
pub struct VoiceAllocator<const PACKS: usize> {
    /// Voices with a held note, oldest first.
    pub(super) held: FixedIndexList<PACKS, { VOICES_PER_BLOCK }>,
    pub(super) sustained: SustainedVoices,
    sustain_pressed: bool,
    /// Where the search for a free voice starts.
    next_voice: usize,
    owners: [VoiceOwner; 32],
    stack: KeyStack,
}

impl<const PACKS: usize> Default for VoiceAllocator<PACKS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const PACKS: usize> VoiceAllocator<PACKS> {
    /// `owners` and the sustain bitmask hold 32 voices.
    const VOICE_CAPACITY: () = assert!(
        PACKS * VOICES_PER_BLOCK <= 32,
        "a layer manages at most 32 voices"
    );
    const VOICE_COUNT: usize = PACKS * VOICES_PER_BLOCK;

    pub const fn new() -> Self {
        // An associated constant is only checked where it is used.
        let () = Self::VOICE_CAPACITY;
        Self {
            held: FixedIndexList::new(),
            sustained: SustainedVoices { bits: 0 },
            sustain_pressed: false,
            next_voice: 0,
            owners: [VoiceOwner::None; 32],
            stack: KeyStack {
                voices: 1,
                detune_cents: 0.0,
            },
        }
    }

    /// How many voices a note of [`Self::poly_note_on`] and
    /// [`Self::sequence_note_on`] takes. A change of the number needs
    /// [`Self::clear_occupancy`] and silent or released voices; the detune of
    /// notes that sound changes with [`Self::refresh_key_detune`].
    pub fn set_key_stack(&mut self, stack: KeyStack) {
        self.stack = stack;
    }

    pub const fn key_stack(&self) -> KeyStack {
        self.stack
    }

    /// Voices for a note among `voice_count`.
    fn stack_len(&self, voice_count: usize) -> usize {
        self.stack.voices.clamp(1, voice_count)
    }

    /// The fine tuning of a voice in its note's stack.
    fn member_tuning(&self, voice_idx: usize, voice_count: usize) -> f32 {
        let len = self.stack_len(voice_count);
        unison_detune_cents(voice_idx % len, len, self.stack.detune_cents)
    }

    /// Gives the voices that sound the detune of [`Self::set_key_stack`].
    pub fn refresh_key_detune<B: UnisonLanes>(&self, blocks: &mut [B]) {
        let voice_count = blocks.len() * VOICES_PER_BLOCK;
        for (block_index, block) in blocks.iter_mut().enumerate() {
            let tunings: VoicesArrayOf<f32> = core::array::from_fn(|lane| {
                self.member_tuning(block_layout::voice_index(block_index, lane), voice_count)
            });
            block.set_tuning_cents(tunings);
        }
    }

    /// Forgets every note. The sustain pedal stays as it is.
    pub fn clear_occupancy(&mut self) {
        self.held.clear();
        self.sustained.clear();
        self.owners.fill(VoiceOwner::None);
    }

    pub fn voice_location(voice_idx: usize) -> VoiceLocation {
        let (block_index, lane) = block_layout::voice_location(voice_idx);
        VoiceLocation { block_index, lane }
    }

    /// Records that a voice took a note, making it the newest.
    pub(super) fn mark_held(&mut self, voice_idx: usize) {
        if self.held.contains(voice_idx) {
            self.held.move_to_back(voice_idx);
        } else {
            self.held.push_back(voice_idx);
        }
    }

    fn find_active_voice<B: VoiceLanes>(&self, blocks: &[B], note: u8) -> Option<usize> {
        for voice_idx in self.held.iter() {
            if self.owners[voice_idx] != VoiceOwner::Live {
                continue;
            }
            let VoiceLocation {
                block_index: block_idx,
                lane,
            } = Self::voice_location(voice_idx);
            if blocks[block_idx].active_note(lane) == Some(note) {
                return Some(voice_idx);
            }
        }
        None
    }

    /// The first voice for a new note: of a silent stack, else a released one,
    /// else one that only the pedal sustains, else the one held longest. A
    /// stack is one voice unless [`Self::set_key_stack`] says more.
    pub fn allocate<B: VoiceLanes>(&self, blocks: &[B]) -> usize {
        let voice_count = blocks.len() * VOICES_PER_BLOCK;
        debug_assert!(voice_count > 0 && voice_count <= Self::VOICE_COUNT);
        let len = self.stack_len(voice_count);
        let stacks = voice_count / len;
        let next = self.next_voice.div_ceil(len);
        let in_turn = || (0..stacks).map(move |offset| (next + offset) % stacks * len);
        let is = |voice_idx: usize, test: fn(&B, usize) -> bool| {
            let location = Self::voice_location(voice_idx);
            test(&blocks[location.block_index], location.lane)
        };
        let all = |first: usize, test| (first..first + len).all(|voice| is(voice, test));
        if let Some(first) = in_turn().find(|&first| all(first, B::is_silent)) {
            return first;
        }
        if let Some(first) = in_turn().find(|&first| all(first, B::is_released)) {
            return first;
        }
        if let Some(first) = in_turn()
            .find(|&first| (first..first + len).any(|voice| self.sustained.contains(voice)))
        {
            return first;
        }
        self.held.front().map_or(0, |voice| voice / len * len)
    }

    /// Plays a key. A note whose key is still down is restarted on its own
    /// voice. One that only the pedal sustains keeps sounding, and the key
    /// takes another voice.
    pub fn poly_note_on<B: VoiceLanes>(
        &mut self,
        blocks: &mut [B],
        note: u8,
        velocity: f32,
        glide_start: Option<u8>,
        should_glide: bool,
        key_press: bool,
    ) {
        let voice_count = blocks.len() * VOICES_PER_BLOCK;
        let len = self.stack_len(voice_count);
        let active = self.find_active_voice(blocks, note);
        let first = match active {
            Some(voice_idx) => voice_idx / len * len,
            None => self.allocate(blocks),
        };
        for voice_idx in first..first + len {
            let VoiceLocation {
                block_index: block_idx,
                lane,
            } = Self::voice_location(voice_idx);
            self.sustained.remove(voice_idx);
            let tuning_cents = self.member_tuning(voice_idx, voice_count);
            let block = &mut blocks[block_idx];
            let silent = block.is_silent(lane);
            let start = NoteStart {
                note,
                velocity,
                key_press,
                tuning_cents,
                glide: NoteGlide {
                    start_note: glide_start,
                    enabled: should_glide,
                },
            };
            if silent {
                block.start(lane, start);
            } else if active.is_some() && !block.has_pending(lane) {
                block.retrigger(lane, start);
            } else {
                block.steal(lane, start);
            }
            self.mark_held(voice_idx);
            self.owners[voice_idx] = VoiceOwner::Live;
        }
        self.next_voice = (first + len) % voice_count;
    }

    /// Plays a note for a sequencer lane, ending the lane's previous one.
    /// Releasing a key of the same pitch or the pedal does not end it.
    pub fn sequence_note_on<B: VoiceLanes>(
        &mut self,
        blocks: &mut [B],
        lane_owner: u8,
        note: u8,
        velocity: f32,
    ) {
        self.sequence_note_off(blocks, lane_owner);
        let voice_count = blocks.len() * VOICES_PER_BLOCK;
        let len = self.stack_len(voice_count);
        let first = self.allocate(blocks);
        for voice_idx in first..first + len {
            let VoiceLocation {
                block_index: block_idx,
                lane,
            } = Self::voice_location(voice_idx);
            self.held.remove(voice_idx);
            self.sustained.remove(voice_idx);
            let tuning_cents = self.member_tuning(voice_idx, voice_count);
            let block = &mut blocks[block_idx];
            let start = NoteStart {
                note,
                velocity,
                key_press: true,
                tuning_cents,
                glide: NoteGlide::default(),
            };
            if block.is_silent(lane) {
                block.start(lane, start);
            } else {
                block.steal(lane, start);
            }
            self.mark_held(voice_idx);
            self.owners[voice_idx] = VoiceOwner::Sequence(lane_owner);
        }
        self.next_voice = (first + len) % voice_count;
    }

    /// Moves the note of a sequencer lane to another pitch and velocity without
    /// a new attack. Returns whether the lane has a note that sounds.
    pub fn sequence_slide<B: UnisonLanes>(
        &mut self,
        blocks: &mut [B],
        lane_owner: u8,
        note: u8,
        velocity: f32,
        glide: bool,
    ) -> bool {
        let owner = VoiceOwner::Sequence(lane_owner);
        let voice_count = blocks.len() * VOICES_PER_BLOCK;
        let mut slid = false;
        for voice_idx in 0..voice_count {
            if self.owners[voice_idx] != owner {
                continue;
            }
            let VoiceLocation { block_index, lane } = Self::voice_location(voice_idx);
            let tuning_cents = self.member_tuning(voice_idx, voice_count);
            let block = &mut blocks[block_index];
            if block.active_note(lane).is_none() {
                continue;
            }
            block.retune(lane, note, velocity, tuning_cents, glide);
            self.mark_held(voice_idx);
            slid = true;
        }
        slid
    }

    pub fn sequence_note_off<B: VoiceLanes>(&mut self, blocks: &mut [B], lane_owner: u8) {
        for voice_idx in 0..blocks.len() * VOICES_PER_BLOCK {
            if self.owners[voice_idx] != VoiceOwner::Sequence(lane_owner) {
                continue;
            }
            let VoiceLocation {
                block_index: block_idx,
                lane,
            } = Self::voice_location(voice_idx);
            blocks[block_idx].release(lane);
            self.held.remove(voice_idx);
            self.sustained.remove(voice_idx);
            self.owners[voice_idx] = VoiceOwner::None;
        }
    }

    /// Releases a key's note, or leaves it to the pedal while that is down.
    pub fn poly_note_off<B: VoiceLanes>(&mut self, blocks: &mut [B], note: u8) {
        while let Some(voice_idx) = self.find_active_voice(blocks, note) {
            let VoiceLocation {
                block_index: block_idx,
                lane,
            } = Self::voice_location(voice_idx);
            self.held.remove(voice_idx);
            if self.sustain_pressed {
                self.sustained.insert(voice_idx);
            } else {
                self.sustained.remove(voice_idx);
                let block = &mut blocks[block_idx];
                if block.active_note(lane) == Some(note) {
                    block.release(lane);
                }
                self.owners[voice_idx] = VoiceOwner::None;
            }
        }
    }

    /// Ends the notes of all keys that are held, even while the pedal is down.
    pub fn release_live<B: VoiceLanes>(&mut self, blocks: &mut [B]) {
        for voice_idx in 0..blocks.len() * VOICES_PER_BLOCK {
            if self.owners[voice_idx] != VoiceOwner::Live || !self.held.contains(voice_idx) {
                continue;
            }
            let VoiceLocation { block_index, lane } = Self::voice_location(voice_idx);
            blocks[block_index].release(lane);
            self.held.remove(voice_idx);
            self.owners[voice_idx] = VoiceOwner::None;
        }
    }

    /// Moves the notes of the keys that are held to what `change` makes of each,
    /// without a new attack.
    pub fn slide_live<B: UnisonLanes>(
        &mut self,
        blocks: &mut [B],
        change: impl Fn(u8) -> Option<(u8, f32)>,
        glide: bool,
    ) {
        for voice_idx in 0..blocks.len() * VOICES_PER_BLOCK {
            if self.owners[voice_idx] != VoiceOwner::Live || !self.held.contains(voice_idx) {
                continue;
            }
            let VoiceLocation { block_index, lane } = Self::voice_location(voice_idx);
            let tuning_cents = self.member_tuning(voice_idx, blocks.len() * VOICES_PER_BLOCK);
            let block = &mut blocks[block_index];
            if let Some((note, velocity)) = block.active_note(lane).and_then(&change) {
                block.retune(lane, note, velocity, tuning_cents, glide);
            }
        }
    }

    fn release_sustained<B: VoiceLanes>(&mut self, blocks: &mut [B]) {
        while !self.sustained.is_empty() {
            let voice_idx = self.sustained.iter().next().expect("non-empty");
            let VoiceLocation {
                block_index: block_idx,
                lane,
            } = Self::voice_location(voice_idx);
            blocks[block_idx].release(lane);
            self.sustained.remove(voice_idx);
            self.owners[voice_idx] = VoiceOwner::None;
        }
    }

    /// Moves the pedal; lifting it releases the notes it sustained.
    pub fn set_sustain_pedal<B: VoiceLanes>(&mut self, blocks: &mut [B], pressed: bool) {
        if self.sustain_pressed && !pressed {
            self.release_sustained(blocks);
        }
        self.sustain_pressed = pressed;
    }

    /// The voice that [`Self::allocate`] picks when a lane of the region is
    /// silent, from silence masks instead of the blocks. With one voice a note.
    pub fn first_silent(&self, block_count: usize, silent: impl Fn(usize) -> u8) -> Option<usize> {
        let voice_count = block_count * VOICES_PER_BLOCK;
        (0..voice_count)
            .map(|offset| (self.next_voice + offset) % voice_count)
            .find(|&idx| {
                let location = Self::voice_location(idx);
                silent(location.block_index) & (1 << location.lane) != 0
            })
    }

    pub fn is_held(&self, voice_idx: usize) -> bool {
        self.held.contains(voice_idx)
    }

    pub fn is_sustained(&self, voice_idx: usize) -> bool {
        self.sustained.contains(voice_idx)
    }

    pub fn sustain_pressed(&self) -> bool {
        self.sustain_pressed
    }

    /// Sets the pedal state without releasing the notes it sustained.
    pub fn set_sustain_pressed(&mut self, pressed: bool) {
        self.sustain_pressed = pressed;
    }
}

/// Where a voice sits: its block and its lane in that block.
pub struct VoiceLocation {
    pub block_index: usize,
    pub lane: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VoiceOwner {
    None,
    Live,
    /// A sequencer lane.
    Sequence(u8),
}

#[derive(Clone, Copy, Default)]
pub(super) struct SustainedVoices {
    bits: u32,
}

impl SustainedVoices {
    fn clear(&mut self) {
        self.bits = 0;
    }

    fn contains(self, voice_idx: usize) -> bool {
        debug_assert!(voice_idx < 32);
        (self.bits & (1 << voice_idx)) != 0
    }

    fn insert(&mut self, voice_idx: usize) {
        debug_assert!(voice_idx < 32);
        self.bits |= 1 << voice_idx;
    }

    pub(super) fn remove(&mut self, voice_idx: usize) {
        debug_assert!(voice_idx < 32);
        self.bits &= !(1 << voice_idx);
    }

    fn is_empty(self) -> bool {
        self.bits == 0
    }

    fn iter(self) -> SustainedVoicesIter {
        SustainedVoicesIter { bits: self.bits }
    }
}

struct SustainedVoicesIter {
    bits: u32,
}

impl Iterator for SustainedVoicesIter {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        if self.bits == 0 {
            return None;
        }
        let voice_idx = self.bits.trailing_zeros() as usize;
        self.bits &= self.bits - 1;
        Some(voice_idx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VOICES: u8 = 2 * VOICES_PER_BLOCK as u8;

    #[test]
    fn the_oldest_note_is_stolen_when_every_voice_is_held() {
        let (mut blocks, mut voices) = organ();
        for note in 0..=VOICES {
            press(&mut voices, &mut blocks, note);
        }
        assert!(!sounds(&blocks, 0));
        assert!((1..=VOICES).all(|note| sounds(&blocks, note)));
    }

    #[test]
    fn a_repeated_note_keeps_its_voice() {
        let (mut blocks, mut voices) = organ();
        press(&mut voices, &mut blocks, 60);
        press(&mut voices, &mut blocks, 60);
        let sounding = blocks.iter().flat_map(|block| block.keys).flatten();
        assert_eq!(sounding.count(), 1);
        assert_eq!(blocks[0].retriggers, 1);
    }

    #[test]
    fn the_pedal_sustains_released_keys_until_it_is_lifted() {
        let (mut blocks, mut voices) = organ();
        press(&mut voices, &mut blocks, 60);
        voices.set_sustain_pedal(&mut blocks, true);
        voices.poly_note_off(&mut blocks, 60);
        assert!(sounds(&blocks, 60));
        voices.set_sustain_pedal(&mut blocks, false);
        assert!(!sounds(&blocks, 60));
    }

    #[test]
    fn a_key_does_not_release_a_sequencer_note_of_the_same_pitch() {
        let (mut blocks, mut voices) = organ();
        voices.sequence_note_on(&mut blocks, 3, 60, 1.0);
        press(&mut voices, &mut blocks, 60);
        voices.poly_note_off(&mut blocks, 60);
        assert!(sounds(&blocks, 60));
        voices.sequence_note_off(&mut blocks, 3);
        assert!(!sounds(&blocks, 60));
    }

    #[test]
    fn a_stacked_note_takes_neighbouring_voices_and_releases_them_together() {
        if VOICES_PER_BLOCK < 2 {
            return;
        }
        let (mut blocks, mut voices) = organ();
        voices.set_key_stack(KeyStack {
            voices: 2,
            detune_cents: 10.0,
        });
        press(&mut voices, &mut blocks, 60);
        press(&mut voices, &mut blocks, 62);
        assert_eq!(&playing(&blocks)[..4], [60, 60, 62, 62]);
        voices.poly_note_off(&mut blocks, 60);
        assert_eq!(&playing(&blocks)[..4], [0, 0, 62, 62]);
    }

    #[test]
    fn the_oldest_stack_is_stolen_as_a_whole() {
        let (mut blocks, mut voices) = organ();
        voices.set_key_stack(KeyStack {
            voices: VOICES_PER_BLOCK,
            detune_cents: 0.0,
        });
        press(&mut voices, &mut blocks, 60);
        press(&mut voices, &mut blocks, 62);
        press(&mut voices, &mut blocks, 64);
        assert!(!sounds(&blocks, 60));
        assert_eq!(playing(&blocks)[0], 64);
        assert_eq!(playing(&blocks)[VOICES_PER_BLOCK - 1], 64);
        assert_eq!(playing(&blocks)[VOICES_PER_BLOCK], 62);
    }

    /// The note of each voice, 0 for none.
    fn playing(blocks: &[Organ; 2]) -> [u8; VOICES as usize] {
        core::array::from_fn(|voice| {
            blocks[voice / VOICES_PER_BLOCK].keys[voice % VOICES_PER_BLOCK].unwrap_or(0)
        })
    }

    /// A block with nothing of a synth voice: one key per lane, silent as soon
    /// as it is released.
    #[derive(Default)]
    struct Organ {
        keys: VoicesArrayOf<Option<u8>>,
        retriggers: usize,
    }

    impl VoiceLanes for Organ {
        fn active_note(&self, lane: usize) -> Option<u8> {
            self.keys[lane]
        }

        fn is_silent(&self, lane: usize) -> bool {
            self.keys[lane].is_none()
        }

        fn is_released(&self, lane: usize) -> bool {
            self.keys[lane].is_none()
        }

        fn has_pending(&self, _lane: usize) -> bool {
            false
        }

        fn start(&mut self, lane: usize, note: NoteStart) {
            self.keys[lane] = Some(note.note);
        }

        fn retrigger(&mut self, lane: usize, note: NoteStart) {
            self.retriggers += 1;
            self.keys[lane] = Some(note.note);
        }

        fn steal(&mut self, lane: usize, note: NoteStart) {
            self.keys[lane] = Some(note.note);
        }

        fn release(&mut self, lane: usize) {
            self.keys[lane] = None;
        }
    }

    impl UnisonLanes for Organ {
        fn retune(&mut self, lane: usize, note: u8, _: f32, _: f32, _: bool) {
            self.keys[lane] = Some(note);
        }

        fn set_tuning_cents(&mut self, _: VoicesArrayOf<f32>) {}
    }

    fn organ() -> ([Organ; 2], VoiceAllocator<2>) {
        (Default::default(), VoiceAllocator::new())
    }

    fn press(voices: &mut VoiceAllocator<2>, blocks: &mut [Organ; 2], note: u8) {
        voices.poly_note_on(blocks, note, 1.0, None, false, true);
    }

    fn sounds(blocks: &[Organ; 2], note: u8) -> bool {
        blocks.iter().any(|block| block.keys.contains(&Some(note)))
    }
}
