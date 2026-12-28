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
//!
//! A sequencer can also gate the keys ([`NotePlayer::gate_keys`]): they then
//! sound together, while it has the gate open.

use crate::{
    VOICES_PER_BLOCK,
    pressed_keys::{KeyMode, PressedKeys},
    profiling::RenderContext,
    voice::{
        KeyStack, NoteGlide, RegionFrame, RenderBlock, UnisonLanes, UnisonNote, UnisonVoicing,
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

/// Sequencer lanes whose note moves to the next one instead of ending.
#[derive(Debug, Clone, Copy, Default)]
pub struct SequenceSlides {
    /// One bit each.
    pub lanes: u32,
    /// Whether the pitch glides there, with the instrument's glide time.
    pub glide: bool,
}

/// The note state of one layer. `LANES` is how many lanes its polyphonic
/// sequencer has, 0 without one.
pub struct NotePlayer<const PACKS: usize, const LANES: usize> {
    pub settings: PlayerSettings,
    region: VoiceRegion,
    voices: VoiceAllocator<PACKS>,
    keys: PressedKeys,
    last_key: Option<u8>,
    gate: KeyGate,
    /// The notes that the sequencer holds, by lane.
    sequence: [Option<(u8, f32)>; LANES],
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
            gate: KeyGate::new(),
            sequence: [None; LANES],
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

    /// The held keys without those that only the pedal holds for a gate: the
    /// ones to give to an arpeggiator.
    pub fn keys_down(&self) -> impl Iterator<Item = (u8, f32)> + '_ {
        let pedal_keys = self.gate.pedal_keys;
        self.keys
            .iter()
            .filter(move |(note, _)| pedal_keys & (1 << note) == 0)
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
        // Whether there is a gate, and who it plays, does not depend on notes.
        self.gate = KeyGate {
            is_on: self.gate.is_on,
            arpeggio: self.gate.arpeggio.map(|_| None),
            ..KeyGate::new()
        };
    }

    fn forget_playing(&mut self) {
        self.voices.clear_occupancy();
        self.sequence = [None; LANES];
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
        let glide = self.glide_to_key();
        self.press_key(note, velocity);
        if self.gate.is_on {
            self.gate.press(note, glide);
            self.join_gate(pool, note, velocity, is_first_key);
            return;
        }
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
        if self.gate.is_on {
            if self.voices.sustain_pressed() {
                self.gate.pedal_keys |= 1 << note;
            } else {
                self.release_gated_key(pool, note);
            }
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
            self.gate.pedal_keys &= !(1 << note);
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
        let lifted = self.voices.sustain_pressed() && !pressed;
        if self.gate.pedal_keys != 0 && !pressed {
            // Notes from before the gate can be sustained too.
            self.voices
                .set_sustain_pedal(pool.region_mut(self.region), false);
            let keys = core::mem::take(&mut self.gate.pedal_keys);
            for note in (0..128).filter(|note| keys & (1 << note) != 0) {
                self.release_gated_key(pool, note);
            }
        }
        let blocks = pool.region_mut(self.region);
        if !self.settings.unison.enabled {
            self.voices.set_sustain_pedal(blocks, pressed);
            return;
        }
        if lifted && self.stack_note().is_none() {
            self.voices.release_unison(blocks);
        }
        // Notes of their own can be sustained beside the stack.
        self.voices.set_sustain_pedal(blocks, pressed);
    }

    /// Ends every note and releases every key. The pedal stays as it is.
    pub fn all_notes_off<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        self.silence(pool);
        self.keys.clear();
        self.gate.pedal_keys = 0;
        self.gate.fresh_keys = 0;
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
        if self.gate.is_on {
            if self.gate.open.is_some() {
                self.play_gated_keys(pool);
            }
            return;
        }
        if self.settings.unison.enabled {
            if let Some((root, velocity)) = self.keys.selected(self.settings.key_mode) {
                self.play_stack(pool, root, velocity, true, false, NoteGlide::default());
            }
        } else {
            self.play_keys_as_notes(pool);
        }
    }

    /// Plays the notes of the sequencer again, and the held keys if `keys` is
    /// set, for other unison settings. An open gate plays its keys or the
    /// arpeggiator's note again in any case.
    pub fn restart_notes<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>, keys: bool) {
        let sequence = self.sequence;
        self.silence(pool);
        let keys = keys || self.gate.is_on;
        if keys {
            self.replay_keys(pool);
        }
        self.sequence = sequence;
        // The stack prefers a key that sounds.
        let stack_plays_key = self.settings.unison.enabled
            && keys
            && self.gate.arpeggio.is_none()
            && self.stack_key().is_some();
        if !stack_plays_key {
            self.play_sequence(pool, &sequence, SequenceSlides::default());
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
            && let Some((root, velocity)) = self.stack_key()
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
        } else if self.voices.key_stack().voices > 1 {
            self.voices.refresh_key_detune(pool.region_mut(self.region));
        }
    }

    /// Unison in polyphony, without [`UnisonSettings::enabled`]: each note
    /// takes this many voices. After a change of their number, use
    /// [`Self::restart_notes`]; after one of the detune,
    /// [`Self::refresh_detune`].
    pub fn set_key_stack(&mut self, stack: KeyStack) {
        self.voices.set_key_stack(stack);
    }

    /// How a key that is pressed now glides.
    fn glide_to_key(&self) -> NoteGlide {
        let start_note = self.last_key;
        let glides = match self.settings.glide {
            KeyGlide::Off => false,
            KeyGlide::Always => true,
            KeyGlide::Legato => !self.keys.is_empty(),
        };
        NoteGlide {
            start_note,
            enabled: glides && start_note.is_some(),
        }
    }

    /// The note the stack falls back to: a held key, else a sequencer note.
    fn stack_note(&self) -> Option<(u8, f32)> {
        self.stack_key().or_else(|| self.stack_sequence_note())
    }

    /// The sequencer note that the stack plays without a key.
    fn stack_sequence_note(&self) -> Option<(u8, f32)> {
        let mut sequenced = PressedKeys::default();
        for (note, velocity) in self.sequence.into_iter().flatten() {
            sequenced.press(note, velocity);
        }
        sequenced.selected(self.settings.key_mode)
    }

    /// The note of the held key that the stack plays.
    fn stack_key(&self) -> Option<(u8, f32)> {
        let (note, velocity) = self.keys.selected(self.settings.key_mode)?;
        self.gate.note_of(note, velocity)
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
        if self.gate.is_on {
            return;
        }
        let blocks = pool.region_mut(self.region);
        for (note, velocity) in self.keys.iter() {
            self.voices
                .poly_note_on(blocks, note, velocity, None, false, false);
        }
    }

    /// Ends the notes of the held keys when an arpeggiator takes them: each with
    /// [`Self::stop_note`], or in unison that of the stack, which goes back to
    /// the sequencer's note if there is one.
    pub fn give_up_keys<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if !self.settings.unison.enabled {
            self.stop_keys_as_notes(pool);
        } else if let Some((root, velocity)) = self.stack_sequence_note() {
            self.play_stack(pool, root, velocity, false, false, NoteGlide::default());
        } else {
            self.voices.release_unison(pool.region_mut(self.region));
        }
    }

    fn stop_keys_as_notes<B: VoiceLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        let blocks = pool.region_mut(self.region);
        for (note, _) in self.keys.iter() {
            self.voices.poly_note_off(blocks, note);
        }
    }
}

/// The gate of a sequencer.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    pub const fn gates_keys(&self) -> bool {
        self.gate.is_on
    }

    /// Has the keys sound only while the gate is open, and closes it, or lets
    /// them sound as usual again. That ends their notes, see
    /// [`Self::replay_keys`].
    pub fn gate_keys<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>, gated: bool) {
        if self.gate.is_on == gated {
            return;
        }
        if gated {
            self.gate.is_on = true;
            self.end_gated_notes(pool);
            return;
        }
        self.close_gate(pool);
        let KeyGate { pedal_keys, .. } = self.gate;
        self.gate = KeyGate::new();
        for note in (0..128).filter(|note| pedal_keys & (1 << note) != 0) {
            self.release_key(note);
        }
    }

    /// Has the gate play the note of an arpeggiator instead of the keys, or the
    /// keys again for `None`.
    pub fn gate_arpeggio(&mut self, arpeggiated: bool) {
        if self.gate.arpeggio.is_some() != arpeggiated {
            self.gate.arpeggio = arpeggiated.then_some(None);
        }
    }

    /// Ends the arpeggiator's note and gives the gate the next one, for when it
    /// opens.
    pub fn set_gated_arpeggio_note<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        note: Option<(u8, f32)>,
        glide: NoteGlide,
    ) {
        self.end_gated_notes(pool);
        self.gate.arpeggio = Some(note);
        if let Some((note, _)) = note {
            self.gate.press(note, glide);
        }
    }

    /// Presses a key that waits for the gate's next step, also while the gate is
    /// open.
    pub fn press_gated_key(&mut self, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        let glide = self.glide_to_key();
        self.press_key(note, velocity);
        self.gate.press(note, glide);
    }

    /// Plays the held keys together, moved by `pitch` semitones and with
    /// `velocity` (0 to 1) times theirs.
    pub fn open_gate<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        pitch: i8,
        velocity: f32,
    ) {
        if !self.gate.is_on {
            return;
        }
        self.end_gated_notes(pool);
        self.gate.open = Some(OpenGate { pitch, velocity });
        self.play_gated_keys(pool);
    }

    /// As [`Self::open_gate`], but the notes that sound move there without a new
    /// attack.
    pub fn slide_gate<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        pitch: i8,
        velocity: f32,
        glide: bool,
    ) {
        let Some(before) = self.gate.open else {
            self.open_gate(pool, pitch, velocity);
            return;
        };
        let open = OpenGate { pitch, velocity };
        self.gate.open = Some(open);
        if self.settings.unison.enabled && self.gate.arpeggio.is_none() {
            if let Some((root, velocity)) = self.stack_key() {
                let glide = NoteGlide {
                    start_note: None,
                    enabled: glide,
                };
                self.gate.fresh_keys = 0;
                self.play_stack(pool, root, velocity, false, false, glide);
            }
            return;
        }
        let keys = &self.keys;
        self.voices.slide_live(
            pool.region_mut(self.region),
            |note| {
                let is_it = |key: u8| before.note(key) == note;
                let (key, velocity) = keys.iter().find(|(key, _)| is_it(*key))?;
                Some((open.note(key), velocity * open.velocity))
            },
            glide,
        );
        self.play_fresh_keys(pool);
    }

    /// Ends the notes of the held keys, even while the pedal is down.
    pub fn close_gate<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if self.gate.open.is_some() {
            self.end_gated_notes(pool);
        }
    }

    fn end_gated_notes<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        self.gate.open = None;
        if !self.settings.unison.enabled || self.gate.arpeggio.is_some() {
            self.voices.release_live(pool.region_mut(self.region));
            return;
        }
        match self.stack_note() {
            Some((root, velocity)) => {
                self.play_stack(pool, root, velocity, false, false, NoteGlide::default());
            }
            None => self.voices.release_unison(pool.region_mut(self.region)),
        }
    }

    /// Plays all that the open gate lets through, with a new attack.
    fn play_gated_keys<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if let Some(note) = self.gate.arpeggio {
            if let Some((note, velocity)) = note {
                self.play_gated_note(pool, note, velocity);
            }
            return;
        }
        if self.settings.unison.enabled {
            if let Some((root, velocity)) = self.stack_key() {
                let key_press = core::mem::take(&mut self.gate.fresh_keys) != 0;
                let glide = core::mem::take(&mut self.gate.glide);
                self.play_stack(pool, root, velocity, true, key_press, glide);
            }
            return;
        }
        let keys = self.keys.clone();
        for (note, velocity) in keys.iter() {
            self.play_gated_note(pool, note, velocity);
        }
    }

    /// Starts the keys that no gate has played yet.
    fn play_fresh_keys<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>) {
        if self.gate.fresh_keys == 0 {
            return;
        }
        let keys = self.keys.clone();
        for (note, velocity) in keys.iter() {
            if self.gate.fresh_keys & (1 << note) != 0 {
                self.play_gated_note(pool, note, velocity);
            }
        }
    }

    fn play_gated_note<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        key: u8,
        velocity: f32,
    ) {
        let Some((note, velocity)) = self.gate.note_of(key, velocity) else {
            return;
        };
        let is_fresh = self.gate.fresh_keys & (1 << key) != 0;
        self.gate.fresh_keys &= !(1 << key);
        let is_last = self.last_key == Some(key) || self.gate.arpeggio.is_some();
        let glide = if is_fresh && is_last {
            core::mem::take(&mut self.gate.glide)
        } else {
            NoteGlide::default()
        };
        self.play_note(pool, note, velocity, glide, is_fresh);
    }

    /// Plays a key that was pressed while the gate is open.
    fn join_gate<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        key: u8,
        velocity: f32,
        is_first_key: bool,
    ) {
        if self.gate.open.is_none() {
            return;
        }
        if !self.settings.unison.enabled {
            self.play_gated_note(pool, key, velocity);
            return;
        }
        if let Some((root, velocity)) = self.stack_key() {
            let retrigger = is_first_key || self.settings.key_mode.retriggers();
            let glide = core::mem::take(&mut self.gate.glide);
            self.gate.fresh_keys = 0;
            self.play_stack(pool, root, velocity, retrigger, true, glide);
        }
    }

    fn release_gated_key<B: UnisonLanes>(&mut self, pool: &mut VoicePool<B, PACKS>, key: u8) {
        self.release_key(key);
        self.gate.fresh_keys &= !(1 << key);
        let Some(open) = self.gate.open else {
            return;
        };
        if !self.settings.unison.enabled {
            self.stop_note(pool, open.note(key));
        } else if let Some((root, velocity)) = self.stack_note() {
            let glide = NoteGlide {
                start_note: None,
                enabled: self.settings.glide != KeyGlide::Off,
            };
            self.play_stack(pool, root, velocity, false, false, glide);
        } else {
            self.voices.release_unison(pool.region_mut(self.region));
        }
    }
}

/// Sequencer notes.
impl<const PACKS: usize, const LANES: usize> NotePlayer<PACKS, LANES> {
    /// Plays a step: a note and velocity for each lane that starts one, for at
    /// most `LANES` lanes. In
    /// unison the stack plays one of them, by key priority.
    ///
    /// The notes of the lanes in `slides` have no attack of their own: the note
    /// that the lane plays moves there. If its voice was taken, they start.
    pub fn play_sequence<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        notes: &[Option<(u8, f32)>],
        slides: SequenceSlides,
    ) {
        let slides_on = |lane: usize| slides.lanes & (1 << lane) != 0;
        if !self.settings.unison.enabled {
            for (lane, note) in notes.iter().enumerate() {
                if let Some((note, velocity)) = *note {
                    self.sequence[lane] = Some((note, velocity));
                    let blocks = pool.region_mut(self.region);
                    let voices = &mut self.voices;
                    let owner = lane as u8;
                    if !slides_on(lane)
                        || !voices.sequence_slide(blocks, owner, note, velocity, slides.glide)
                    {
                        voices.sequence_note_on(blocks, owner, note, velocity);
                    }
                }
            }
            return;
        }
        let mut started = PressedKeys::default();
        let mut attack = false;
        for (lane, (playing, note)) in self.sequence.iter_mut().zip(notes).enumerate() {
            if let Some((note, velocity)) = *note {
                *playing = Some((note, velocity));
                started.press(note, velocity);
                attack |= !slides_on(lane);
            }
        }
        if let Some((root, velocity)) = started.selected(self.settings.key_mode) {
            let glide = NoteGlide {
                start_note: None,
                enabled: slides.glide && !attack,
            };
            self.play_stack(pool, root, velocity, attack, attack, glide);
        }
    }

    /// Ends the notes of the lanes that are set. In unison the stack then falls
    /// back to a held key if `keys` is set. Without it something else plays the
    /// keys, such as an arpeggiator, and would not end that note.
    pub fn stop_sequence<B: UnisonLanes>(
        &mut self,
        pool: &mut VoicePool<B, PACKS>,
        lanes: &[bool],
        keys: bool,
    ) {
        let mut stack_note_ended = false;
        for (lane, _) in lanes.iter().enumerate().filter(|(_, ends)| **ends) {
            stack_note_ended |= self.sequence[lane].take().is_some();
            self.voices
                .sequence_note_off(pool.region_mut(self.region), lane as u8);
        }
        if !(self.settings.unison.enabled && stack_note_ended) {
            return;
        }
        let key = if keys { self.stack_key() } else { None };
        match key.or_else(|| self.stack_sequence_note()) {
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

/// What a sequencer that gates the keys does to them.
#[derive(Clone, Copy)]
struct KeyGate {
    is_on: bool,
    open: Option<OpenGate>,
    /// Keys that only the pedal holds, one bit each.
    pedal_keys: u128,
    /// Keys that have not sounded since they were pressed.
    fresh_keys: u128,
    /// How the last of them glides.
    glide: NoteGlide,
    /// The note of the arpeggiator, if that plays instead of the keys.
    arpeggio: Option<Option<(u8, f32)>>,
}

impl KeyGate {
    const fn new() -> Self {
        Self {
            is_on: false,
            open: None,
            pedal_keys: 0,
            fresh_keys: 0,
            glide: NoteGlide {
                start_note: None,
                enabled: false,
            },
            arpeggio: None,
        }
    }

    fn press(&mut self, key: u8, glide: NoteGlide) {
        self.pedal_keys &= !(1 << key);
        self.fresh_keys |= 1 << key;
        self.glide = glide;
    }

    /// The note that a key plays now, if any.
    fn note_of(&self, key: u8, velocity: f32) -> Option<(u8, f32)> {
        if !self.is_on {
            return Some((key, velocity));
        }
        let open = self.open?;
        Some((open.note(key), velocity * open.velocity))
    }
}

#[derive(Clone, Copy)]
struct OpenGate {
    pitch: i8,
    velocity: f32,
}

impl OpenGate {
    fn note(self, key: u8) -> u8 {
        (i16::from(key) + i16::from(self.pitch)).clamp(0, 127) as u8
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
    fn gated_keys_sound_while_the_gate_is_open() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.note_on(&mut pool, 60, 1.0);
        player.gate_keys(&mut pool, true);
        assert!(playing(&player, &pool).is_empty());
        player.press_gated_key(64, 1.0);
        assert!(playing(&player, &pool).is_empty());

        player.open_gate(&mut pool, 2, 1.0);
        assert_eq!(playing(&player, &pool), [62, 66]);
        player.note_off(&mut pool, 60);
        assert_eq!(playing(&player, &pool), [66]);
        player.note_on(&mut pool, 67, 1.0);
        assert_eq!(playing(&player, &pool), [66, 69]);
        player.close_gate(&mut pool);
        assert!(playing(&player, &pool).is_empty());

        player.gate_keys(&mut pool, false);
        player.replay_keys(&mut pool);
        assert_eq!(playing(&player, &pool), [64, 67]);
    }

    #[test]
    fn a_gate_slides_the_notes_that_sound() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.gate_keys(&mut pool, true);
        player.note_on(&mut pool, 60, 1.0);
        player.note_on(&mut pool, 64, 1.0);
        player.open_gate(&mut pool, 0, 1.0);
        let (voices, starts) = (player.active_voice_mask(&pool), starts(&pool));
        player.slide_gate(&mut pool, 5, 1.0, false);
        assert_eq!(playing(&player, &pool), [65, 69]);
        assert_eq!(player.active_voice_mask(&pool), voices);
        assert_eq!(self::starts(&pool), starts);
    }

    #[test]
    fn gated_keys_wait_under_the_pedal() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.gate_keys(&mut pool, true);
        player.set_sustain_pedal(&mut pool, true);
        player.note_on(&mut pool, 60, 1.0);
        player.note_off(&mut pool, 60);
        player.open_gate(&mut pool, 0, 1.0);
        assert_eq!(playing(&player, &pool), [60]);
        player.close_gate(&mut pool);
        player.set_sustain_pedal(&mut pool, false);
        player.open_gate(&mut pool, 0, 1.0);
        assert!(playing(&player, &pool).is_empty());
    }

    #[test]
    fn a_slide_moves_the_note_of_its_lane() {
        let slide = SequenceSlides {
            lanes: 0b10,
            glide: true,
        };
        for unison in [false, true] {
            let mut pool = Pool::new(48_000.0);
            let mut player = Player::new();
            player.settings.unison.enabled = unison;
            player.settings.key_mode = KeyMode::High;
            let notes = [Some((60, 1.0)), Some((64, 1.0))];
            player.play_sequence(&mut pool, &notes, SequenceSlides::default());
            let voices = player.active_voice_mask(&pool);
            let starts = starts(&pool);
            player.play_sequence(&mut pool, &[None, Some((72, 1.0))], slide);
            let expected: &[u8] = if unison { &[72] } else { &[60, 72] };
            assert_eq!(playing(&player, &pool), *expected);
            assert_eq!(player.active_voice_mask(&pool), voices);
            assert_eq!(self::starts(&pool), starts);
            player.stop_sequence(&mut pool, &[true, true], true);
            assert!(playing(&player, &pool).is_empty());
        }
    }

    #[test]
    fn a_slide_without_a_voice_starts_its_note() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.set_region(VoiceRegion::from_packs(0, 1));
        player.play_sequence(&mut pool, &[Some((60, 1.0))], SequenceSlides::default());
        for note in 0..VOICES_PER_BLOCK as u8 {
            player.note_on(&mut pool, 70 + note, 1.0);
        }
        assert!(!playing(&player, &pool).contains(&60), "stolen");
        let slide = SequenceSlides {
            lanes: 0b1,
            glide: false,
        };
        player.play_sequence(&mut pool, &[Some((62, 1.0))], slide);
        assert!(playing(&player, &pool).contains(&62));
    }

    #[test]
    fn only_its_lane_ends_a_sequencer_note() {
        let mut pool = Pool::new(48_000.0);
        let mut player = Player::new();
        player.play_sequence(
            &mut pool,
            &[Some((60, 1.0)), Some((64, 1.0))],
            SequenceSlides::default(),
        );
        player.note_on(&mut pool, 60, 1.0);
        player.note_off(&mut pool, 60);
        assert_eq!(playing(&player, &pool), [60, 64]);
        player.stop_sequence(&mut pool, &[true, false], true);
        assert_eq!(playing(&player, &pool), [64]);
    }

    #[test]
    fn a_stack_returns_to_a_held_key_after_a_sequencer_note() {
        let (mut pool, mut player) = unison(KeyMode::Low);
        player.note_on(&mut pool, 60, 1.0);
        player.play_sequence(
            &mut pool,
            &[None, Some((72, 1.0))],
            SequenceSlides::default(),
        );
        assert_eq!(playing(&player, &pool), [72, 72]);
        player.stop_sequence(&mut pool, &[false, true], true);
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

    fn starts(pool: &Pool) -> usize {
        pool.blocks().iter().map(|block| block.starts).sum()
    }

    /// A block that is silent once released.
    #[derive(Default)]
    struct Organ {
        notes: VoicesArrayOf<Option<u8>>,
        /// The last note that started, and whether it glides.
        last_glide: Option<(u8, bool)>,
        starts: usize,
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
            self.starts += 1;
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
