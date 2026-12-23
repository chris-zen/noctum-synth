//! Playing keys on a layer's voices: what is held, which note that gives, and
//! how it starts and ends.
//!
//! A [`NotePlayer`] owns the note state of one layer and plays on one
//! [`VoiceRegion`] of a [`VoicePool`]. An instrument with several layers has
//! one player per layer, all on the same pool. It has three inputs:
//!
//! - **Keys** ([`NotePlayer::note_on`]) follow [`PlayerSettings`]: polyphonic,
//!   or on a unison stack by key priority, with glide between keys.
//! - **Notes** ([`NotePlayer::play_note`]) go straight to a voice, for an
//!   arpeggiator that takes the keys and plays its own notes.
//! - **Sequencer notes** ([`NotePlayer::play_sequence`]) belong to a sequencer
//!   lane, which alone ends them.

use crate::{
    VOICES_PER_BLOCK,
    pressed_keys::{KeyMode, PressedKeys},
    profiling::RenderContext,
    voice::{
        NoteGlide, RegionFrame, RenderBlock, UnisonLanes, UnisonNote, UnisonVoicing,
        VoiceAllocator, VoiceLanes, VoicePool, VoiceRegion, WarmBlocks, render_blocks,
    },
};

/// How keys play. A change applies to the next note; for the notes that
/// sound, the methods named here apply it.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayerSettings {
    pub glide: KeyGlide,
    /// Which held key a unison stack plays, see [`NotePlayer::reselect_key`].
    pub key_mode: KeyMode,
    pub unison: UnisonSettings,
}

/// When a key glides from the one before it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeyGlide {
    #[default]
    Off,
    Always,
    /// Only while another key is held.
    Legato,
}

/// The unison stack that plays the keys. After a change of `enabled` or
/// `voicing`, use [`NotePlayer::silence`] and [`NotePlayer::replay_keys`];
/// after one of `detune_cents`, [`NotePlayer::refresh_detune`].
#[derive(Debug, Clone, Copy, Default)]
pub struct UnisonSettings {
    pub enabled: bool,
    pub voicing: UnisonVoicing,
    /// Detune of the outermost voices.
    pub detune_cents: f32,
}

/// The note state of one layer. `LANES` is how many lanes its polyphonic
/// sequencer has, 0 without one.
pub struct NotePlayer<const PACKS: usize, const LANES: usize> {
    pub settings: PlayerSettings,
    region: VoiceRegion,
    voices: VoiceAllocator<PACKS>,
    keys: PressedKeys,
    last_key: Option<u8>,
    /// Sequencer notes sounding through the unison stack, by lane.
    unison_sequence: [Option<(u8, f32)>; LANES],
}

impl<const PACKS: usize, const LANES: usize> Default for NotePlayer<PACKS, LANES> {
    fn default() -> Self {
        Self::new()
    }
}

/// State and settings.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    /// A player on the whole pool.
    pub fn new() -> Self {
        Self {
            settings: PlayerSettings::default(),
            region: VoiceRegion::all::<PACKS>(),
            voices: VoiceAllocator::new(),
            keys: PressedKeys::default(),
            last_key: None,
            unison_sequence: [None; LANES],
        }
    }

    pub const fn region(&self) -> VoiceRegion {
        self.region
    }

    /// Moves the player to other voices. It knows its notes by their place in
    /// the region, so silence it before, and follow with
    /// [`Self::forget_notes`].
    pub const fn set_region(&mut self, region: VoiceRegion) {
        self.region = region;
    }

    /// The held keys, whatever plays them.
    pub const fn keys(&self) -> &PressedKeys {
        &self.keys
    }

    /// Which voices play and why.
    pub const fn voices(&self) -> &VoiceAllocator<PACKS> {
        &self.voices
    }

    /// Forgets keys, notes and the pedal without touching the voices.
    pub fn forget_notes(&mut self) {
        self.forget_playing();
        self.voices.set_sustain_pressed(false);
        self.keys.clear();
        self.last_key = None;
    }

    fn forget_playing(&mut self) {
        self.voices.clear_occupancy();
        self.unison_sequence = [None; LANES];
    }

    /// The idle blocks to keep warm: those of the stack, or the one that gets
    /// the next note.
    pub fn warm_blocks(&self) -> WarmBlocks<'_, PACKS> {
        let unison = &self.settings.unison;
        if !unison.enabled {
            return WarmBlocks::NextVoice(&self.voices);
        }
        let voices = unison
            .voicing
            .voice_count()
            .min(self.region.voice_capacity());
        WarmBlocks::First(voices.div_ceil(VOICES_PER_BLOCK))
    }

    /// Renders one frame of the layer's voices with [`render_blocks`].
    // Inlined for the same reason as `render_blocks`.
    #[inline(always)]
    pub fn render<B: RenderBlock>(
        &self,
        pool: &mut VoicePool<B, PACKS>,
        control: B::Control<'_>,
        ctx: &mut RenderContext<'_>,
    ) -> RegionFrame<B::Sum> {
        render_blocks(
            pool.region_mut(self.region),
            self.warm_blocks(),
            control,
            ctx,
        )
    }
}

/// Keys.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    /// Presses a key and plays it.
    pub fn note_on<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        note: u8,
        velocity: f32,
    ) {
        if note >= 128 {
            return;
        }
        let is_first_key = self.keys.is_empty();
        let start_note = self.last_key;
        let glides = match self.settings.glide {
            KeyGlide::Off => false,
            KeyGlide::Always => true,
            KeyGlide::Legato => !is_first_key,
        };
        let glide = NoteGlide {
            start_note,
            enabled: glides && start_note.is_some(),
        };
        self.press_key(note, velocity);
        if !self.settings.unison.enabled {
            self.play_note(pool, note, velocity, glide, true);
            return;
        }
        let key_mode = self.settings.key_mode;
        if let Some((root, velocity)) = self.keys.selected(key_mode) {
            let retrigger = is_first_key || key_mode.retriggers();
            self.play_stack(pool, root, velocity, retrigger, true, glide);
        }
    }

    /// Releases a key and ends its note, or lets the stack fall back to
    /// another key.
    pub fn note_off<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>, note: u8) {
        if note >= 128 {
            return;
        }
        self.release_key(note);
        if !self.settings.unison.enabled {
            self.stop_note(pool, note);
            return;
        }
        if let Some((root, velocity)) = self.stack_note() {
            let glide = NoteGlide {
                start_note: None,
                enabled: self.settings.glide != KeyGlide::Off,
            };
            self.play_stack(pool, root, velocity, false, false, glide);
        } else if !self.voices.sustain_pressed() {
            self.voices.release_unison(pool.region_mut(self.region));
        }
    }

    /// Presses a key that something else plays, such as an arpeggiator.
    pub fn press_key(&mut self, note: u8, velocity: f32) {
        if note < 128 {
            self.keys.press(note, velocity);
            self.last_key = Some(note);
        }
    }

    /// Releases a key without ending a note, see [`Self::press_key`].
    pub fn release_key(&mut self, note: u8) {
        self.keys.release(note);
    }

    /// Moves the pedal; lifting it ends the notes that only it held.
    pub fn set_sustain_pedal<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        pressed: bool,
    ) {
        let blocks = pool.region_mut(self.region);
        if !self.settings.unison.enabled {
            self.voices.set_sustain_pedal(blocks, pressed);
            return;
        }
        if self.voices.sustain_pressed() && !pressed && self.stack_note().is_none() {
            self.voices.release_unison(blocks);
        }
        self.voices.set_sustain_pressed(pressed);
    }

    /// Ends every note and releases every key. The pedal stays as it is.
    pub fn all_notes_off<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        self.silence(pool);
        self.keys.clear();
    }

    /// Ends every note. The keys stay held, for [`Self::replay_keys`].
    pub fn silence<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        for block in pool.region_mut(self.region) {
            block.release_all();
        }
        self.forget_playing();
    }

    /// Plays the held keys again after [`Self::silence`], without glide.
    pub fn replay_keys<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if self.settings.unison.enabled {
            if let Some((root, velocity)) = self.keys.selected(self.settings.key_mode) {
                self.play_stack(pool, root, velocity, true, false, NoteGlide::default());
            }
        } else {
            self.play_keys_as_notes(pool);
        }
    }

    /// Ends the notes of the held keys even while the pedal is down. The keys
    /// stay held. For a sequencer that gates the envelopes.
    pub fn release_held_keys<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if self.settings.unison.enabled {
            self.voices.release_unison(pool.region_mut(self.region));
            return;
        }
        let sustain_pressed = self.voices.sustain_pressed();
        self.voices.set_sustain_pressed(false);
        self.stop_keys_as_notes(pool);
        self.voices.set_sustain_pressed(sustain_pressed);
    }

    /// Moves the stack to the key that the current key mode selects.
    pub fn reselect_key<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if self.settings.unison.enabled
            && let Some((root, velocity)) = self.keys.selected(self.settings.key_mode)
        {
            self.play_stack(pool, root, velocity, false, false, NoteGlide::default());
        }
    }

    /// Applies the current detune to the stack's notes.
    pub fn refresh_detune<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        let unison = &self.settings.unison;
        if unison.enabled {
            self.voices
                .set_unison_detune(pool.region_mut(self.region), unison.detune_cents);
        }
    }

    /// The note the stack falls back to: a held key, else a sequencer note.
    fn stack_note(&self) -> Option<(u8, f32)> {
        let key_mode = self.settings.key_mode;
        self.keys.selected(key_mode).or_else(|| {
            let mut sequenced = PressedKeys::default();
            for (note, velocity) in self.unison_sequence.into_iter().flatten() {
                sequenced.press(note, velocity);
            }
            sequenced.selected(key_mode)
        })
    }

    fn play_stack<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        root: u8,
        velocity: f32,
        retrigger: bool,
        key_press: bool,
        glide: NoteGlide,
    ) {
        let UnisonSettings {
            voicing,
            detune_cents,
            ..
        } = self.settings.unison;
        self.voices.unison_note_on(
            pool.region_mut(self.region),
            UnisonNote {
                root,
                velocity,
                voicing,
                detune_cents,
                retrigger,
                key_press,
                glide,
            },
        );
    }
}

/// Notes that are not keys: they get a voice each, also in unison.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    /// Plays a note on a voice of its own. `key_press` as in
    /// [`super::NoteStart::key_press`].
    pub fn play_note<B: VoiceLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        note: u8,
        velocity: f32,
        glide: NoteGlide,
        key_press: bool,
    ) {
        self.voices.poly_note_on(
            pool.region_mut(self.region),
            note,
            velocity,
            glide.start_note,
            glide.enabled,
            key_press,
        );
    }

    /// Ends a note, or leaves it to the pedal while that is down.
    pub fn stop_note<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>, note: u8) {
        self.voices
            .poly_note_off(pool.region_mut(self.region), note);
    }

    /// Plays every held key with [`Self::play_note`], when an arpeggiator
    /// gives the keys back.
    pub fn play_keys_as_notes<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        let blocks = pool.region_mut(self.region);
        for (note, velocity) in self.keys.iter() {
            self.voices
                .poly_note_on(blocks, note, velocity, None, false, false);
        }
    }

    /// Ends the note of every held key with [`Self::stop_note`], when an
    /// arpeggiator takes the keys.
    pub fn stop_keys_as_notes<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        let blocks = pool.region_mut(self.region);
        for (note, _) in self.keys.iter() {
            self.voices.poly_note_off(blocks, note);
        }
    }
}

/// Sequencer notes.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    /// Plays a step: a note and velocity for each lane that starts one. In
    /// unison the stack plays one of them, by key priority.
    pub fn play_sequence<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        notes: [Option<(u8, f32)>; LANES],
    ) {
        if !self.settings.unison.enabled {
            for (lane, note) in notes.into_iter().enumerate() {
                if let Some((note, velocity)) = note {
                    let blocks = pool.region_mut(self.region);
                    self.voices
                        .sequence_note_on(blocks, lane as u8, note, velocity);
                }
            }
            return;
        }
        let mut started = PressedKeys::default();
        for (playing, note) in self.unison_sequence.iter_mut().zip(notes) {
            if let Some((note, velocity)) = note {
                *playing = Some((note, velocity));
                started.press(note, velocity);
            }
        }
        if let Some((root, velocity)) = started.selected(self.settings.key_mode) {
            self.play_stack(pool, root, velocity, true, true, NoteGlide::default());
        }
    }

    /// Ends the notes of the lanes that are set.
    pub fn stop_sequence<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        lanes: [bool; LANES],
    ) {
        let mut stack_note_ended = false;
        for (lane, _) in lanes.iter().enumerate().filter(|(_, ends)| **ends) {
            stack_note_ended |= self.unison_sequence[lane].take().is_some();
            self.voices
                .sequence_note_off(pool.region_mut(self.region), lane as u8);
        }
        if !stack_note_ended {
            return;
        }
        match self.stack_note() {
            Some((root, velocity)) => {
                self.play_stack(pool, root, velocity, false, false, NoteGlide::default());
            }
            None => self.voices.release_unison(pool.region_mut(self.region)),
        }
    }
}

/// What the layer's voices play.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    /// Calls `f` with the note of each voice that is held or about to start.
    pub fn for_each_active_note<B: VoiceLanes>(
        &self,
        pool: &VoicePool<B, PACKS>,
        mut f: impl FnMut(u8),
    ) {
        for block in pool.region(self.region) {
            (0..VOICES_PER_BLOCK)
                .filter_map(|lane| block.active_note(lane))
                .for_each(&mut f);
        }
    }

    pub fn lowest_active_note<B: VoiceLanes>(&self, pool: &VoicePool<B, PACKS>) -> Option<u8> {
        let mut lowest = None;
        self.for_each_active_note(pool, |note| {
            lowest = Some(lowest.map_or(note, |current: u8| current.min(note)));
        });
        lowest
    }

    /// How many voices sound.
    pub fn active_voice_count<B: VoiceLanes>(&self, pool: &VoicePool<B, PACKS>) -> usize {
        self.active_voice_mask(pool).count_ones() as usize
    }

    /// The voices that sound, one bit each: bit `n` is voice `n` of the pool,
    /// counted block by block.
    pub fn active_voice_mask<B: VoiceLanes>(&self, pool: &VoicePool<B, PACKS>) -> u32 {
        let mut mask = 0;
        for (block, pack) in pool.region(self.region).iter().zip(self.region.packs()) {
            for lane in 0..VOICES_PER_BLOCK {
                if !block.is_silent(lane) {
                    mask |= 1 << (pack * VOICES_PER_BLOCK + lane);
                }
            }
        }
        mask
    }
}

#[cfg(test)]
mod tests {
    use crate::voice::{ChordMemory, NoteStart, PoolBlock, VoicesArrayOf};

    use super::*;

    type Pool = VoicePool<Organ, 4>;
    type Player = NotePlayer<4, 2>;

    #[test]
    fn four_layers_play_on_their_own_voices_of_one_pool() {
        let mut pool = Pool::new(48_000.0);
        let mut layers: [Player; 4] = core::array::from_fn(|pack| {
            let mut layer = Player::new();
            layer.set_region(VoiceRegion::from_packs(pack, 1));
            layer
        });
        for (layer, note) in layers.iter_mut().zip([40, 50, 60, 70]) {
            layer.note_on(&mut pool, note, 1.0);
        }
        layers[2].note_off(&mut pool, 60);
        let lowest = layers
            .each_ref()
            .map(|layer| layer.lowest_active_note(&pool));
        assert_eq!(lowest, [Some(40), Some(50), None, Some(70)]);
        let bits = layers
            .iter()
            .fold(0, |bits, layer| bits | layer.active_voice_mask(&pool));
        let first_of = |pack: usize| 1 << (pack * VOICES_PER_BLOCK);
        assert_eq!(bits, first_of(0) | first_of(1) | first_of(3));
    }

    #[test]
    fn the_stack_falls_back_to_the_key_that_is_still_held() {
        let (mut pool, mut player) = unison(KeyMode::Last);
        player.note_on(&mut pool, 60, 1.0);
        player.note_on(&mut pool, 64, 1.0);
        assert_eq!(playing(&player, &pool), [64, 64]);
        player.note_off(&mut pool, 64);
        assert_eq!(playing(&player, &pool), [60, 60]);
        player.note_off(&mut pool, 60);
        assert!(playing(&player, &pool).is_empty());
    }

    #[test]
    fn the_pedal_holds_the_stack() {
        let (mut pool, mut player) = unison(KeyMode::Last);
        player.set_sustain_pedal(&mut pool, true);
        player.note_on(&mut pool, 60, 1.0);
        player.note_off(&mut pool, 60);
        assert_eq!(playing(&player, &pool), [60, 60]);
        player.set_sustain_pedal(&mut pool, false);
        assert!(playing(&player, &pool).is_empty());
    }

    #[test]
    fn another_key_mode_selects_another_held_key() {
        let (mut pool, mut player) = unison(KeyMode::Low);
        player.note_on(&mut pool, 60, 1.0);
        player.note_on(&mut pool, 64, 1.0);
        assert_eq!(playing(&player, &pool), [60, 60]);
        player.settings.key_mode = KeyMode::High;
        player.reselect_key(&mut pool);
        assert_eq!(playing(&player, &pool), [64, 64]);
    }

    #[test]
    fn keys_glide_as_the_setting_says() {
        for (glide, expected) in [
            (KeyGlide::Off, [false, false, false]),
            // The first key has nothing to glide from.
            (KeyGlide::Always, [false, true, true]),
            (KeyGlide::Legato, [false, true, false]),
        ] {
            let mut pool = Pool::new(48_000.0);
            let mut player = Player::new();
            player.settings.glide = glide;
            let mut glided = |player: &mut Player, note| {
                player.note_on(&mut pool, note, 1.0);
                pool.blocks()
                    .iter()
                    .any(|block| block.last_glide == Some((note, true)))
            };
            let first = glided(&mut player, 60);
            let held = glided(&mut player, 62);
            player.release_key(60);
            player.release_key(62);
            assert_eq!([first, held, glided(&mut player, 64)], expected);
        }
    }

    #[test]
    fn silenced_keys_play_again() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.note_on(&mut pool, 60, 1.0);
        player.note_on(&mut pool, 64, 1.0);
        player.silence(&mut pool);
        assert!(playing(&player, &pool).is_empty());
        player.settings.unison = UnisonSettings {
            enabled: true,
            voicing: UnisonVoicing::Chord(ChordMemory::from_intervals(&[0, 7])),
            detune_cents: 0.0,
        };
        player.replay_keys(&mut pool);
        assert_eq!(playing(&player, &pool), [60, 67]);
    }

    #[test]
    fn a_gate_ends_held_keys_under_the_pedal() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.set_sustain_pedal(&mut pool, true);
        player.note_on(&mut pool, 60, 1.0);
        player.release_held_keys(&mut pool);
        assert!(playing(&player, &pool).is_empty());
        assert!(player.voices().sustain_pressed());
        assert!(!player.keys().is_empty());
    }

    #[test]
    fn only_its_lane_ends_a_sequencer_note() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.play_sequence(&mut pool, [Some((60, 1.0)), Some((64, 1.0))]);
        player.note_on(&mut pool, 60, 1.0);
        player.note_off(&mut pool, 60);
        assert_eq!(playing(&player, &pool), [60, 64]);
        player.stop_sequence(&mut pool, [true, false]);
        assert_eq!(playing(&player, &pool), [64]);
    }

    #[test]
    fn a_stack_returns_to_a_held_key_after_a_sequencer_note() {
        let (mut pool, mut player) = unison(KeyMode::Low);
        player.note_on(&mut pool, 60, 1.0);
        player.play_sequence(&mut pool, [None, Some((72, 1.0))]);
        assert_eq!(playing(&player, &pool), [72, 72]);
        player.stop_sequence(&mut pool, [false, true]);
        assert_eq!(playing(&player, &pool), [60, 60]);
    }

    fn unison(key_mode: KeyMode) -> (Pool, Player) {
        let mut player = Player::new();
        player.settings.key_mode = key_mode;
        player.settings.unison = UnisonSettings {
            enabled: true,
            voicing: UnisonVoicing::Stack(2),
            detune_cents: 0.0,
        };
        (Pool::new(48_000.0), player)
    }

    fn playing(player: &Player, pool: &Pool) -> heapless::Vec<u8, 32> {
        let mut notes = heapless::Vec::new();
        player.for_each_active_note(pool, |note| notes.push(note).unwrap());
        notes.sort_unstable();
        notes
    }

    /// A block that is silent once released.
    #[derive(Default)]
    struct Organ {
        notes: VoicesArrayOf<Option<u8>>,
        /// The last note that started, and whether it glides.
        last_glide: Option<(u8, bool)>,
    }

    impl PoolBlock for Organ {
        fn new_in_pool(_sample_rate: f32, _block_index: usize) -> Self {
            Self::default()
        }

        fn load_default_sound(&mut self) {}

        fn set_control_rate(&mut self, _control_rate: f32) {}

        fn set_pan_positions(&mut self, _positions: VoicesArrayOf<f32>) {}
    }

    impl VoiceLanes for Organ {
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
            self.notes[lane] = Some(note.note);
            self.last_glide = Some((note.note, note.glide.enabled));
        }

        fn retrigger(&mut self, lane: usize, note: NoteStart) {
            self.start(lane, note);
        }

        fn steal(&mut self, lane: usize, note: NoteStart) {
            self.start(lane, note);
        }

        fn release(&mut self, lane: usize) {
            self.notes[lane] = None;
        }
    }

    impl UnisonLanes for Organ {
        fn retune(&mut self, lane: usize, note: u8, _: f32, _: f32, _: bool) {
            self.notes[lane] = Some(note);
        }

        fn set_tuning_cents(&mut self, _tuning_cents: VoicesArrayOf<f32>) {}
    }
}
