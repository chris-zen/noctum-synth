//! One sound of the instrument: its patch, the player of its notes, its arpeggiator,
//! pattern and effects. It plays on its share of the voices, which it is given by the
//! engine that owns them.

use core::borrow::BorrowMut;

use noctum_core::{
    KeyMode, VOICE_PACKS, VOICES_PER_BLOCK,
    arp::{ArpEngine, ArpEvent, ArpParams},
    control::ModulationRoute,
    dsp::parameter_smoother::ParameterSmoother,
    handover::Handover,
    pressed_keys::PressedKeys,
    sequencer::{KeyEvent, MAX_ROWS, PatternBank, PatternPlayer},
    tempo::ClockDivision,
    voice::{
        KeyGlide, KeyStack, NotePlayer, PlayerSettings, PoolBlock, UnisonSettings, UnisonVoicing,
        VoiceLanes, VoicePool, VoiceRegion, block_layout::voice_index, voice_pan_position,
    },
};

use crate::{
    effects::Effects,
    engine::{
        POLY_GAIN, VOICES, VOLUME_SMOOTHING_SECONDS,
        pattern::{PatternRoutes, RECORDED_KEYS},
    },
    macros::{
        DELAY_SECONDS, delay_feedback, delay_time_seconds, delay_tone_hz, glide_seconds,
        reverb_decay_seconds, reverb_tone_hz, unison_width_cents,
    },
    param::ParamId,
    patch::{
        DelayPatch, ModDestination, ModSlot, ModSource, Patch, PlayMode, PlayPatch, ReverbPatch,
    },
    voice::VoiceBlock,
    zone::Zone,
};

/// The voices of all timbres.
pub(super) type Pool = VoicePool<VoiceBlock, VOICE_PACKS>;

pub(super) struct Timbre<Patterns> {
    pub(super) player: NotePlayer<VOICE_PACKS, MAX_ROWS>,
    pub(super) patch: Patch,
    /// Which keys and channels reach the timbre, and where it sits in the mix.
    pub(super) zone: Zone,
    /// The unison of Poly, as last given to the player.
    stack: KeyStack,
    /// Level of the sum of the voices, for Poly and unison.
    pub(super) voice_gain: ParameterSmoother,
    /// Level of the timbre on each side of the mix.
    pub(super) sides: [ParameterSmoother; 2],
    pub(super) effects: Effects,
    /// The keys that are down while the arpeggiator has them. At other times
    /// the player keeps them.
    arp_keys: PressedKeys,
    pedal: bool,
    pub(super) arp: ArpEngine,
    /// The arpeggiator's settings, as last given to it.
    pub(super) arp_params: ArpParams,
    arp_divide: ClockDivision,
    /// The arpeggiator is on and no pattern that runs free makes it wait.
    pub(super) arp_has_keys: bool,
    /// The note that the arpeggiator plays.
    pub(super) arp_note: Option<u8>,
    pub(super) pattern: PatternPlayer,
    pub(super) patterns: Handover<Patterns>,
    /// What the pattern that plays moves.
    pub(super) routes: PatternRoutes,
    /// Keys that only transpose the pattern, one bit each.
    pub(super) silent_keys: u128,
    pub(super) recorded_keys: heapless::Deque<KeyEvent, RECORDED_KEYS>,
    /// Those of them whose release is still to come.
    pub(super) recorded_down: u128,
    /// Beats per minute in use, which all timbres share.
    tempo_bpm: f32,
    /// What the effects were last set from: their settings and the tempo.
    effects_from: Option<(DelayPatch, ReverbPatch, f32)>,
}

impl<Patterns: BorrowMut<PatternBank>> Timbre<Patterns> {
    /// A timbre with the default patch, no patterns and no voices.
    pub(super) fn new(sample_rate: f32) -> Self {
        let mut player = NotePlayer::new();
        player.set_region(VoiceRegion::from_packs(0, 0));
        player.settings = PlayerSettings {
            key_mode: KeyMode::LastRetrigger,
            unison: UnisonSettings {
                enabled: true,
                voicing: UnisonVoicing::Stack(1),
                detune_cents: 0.0,
            },
            ..PlayerSettings::default()
        };
        let patch = Patch::default();
        let mut arp = ArpEngine::new(sample_rate);
        arp.set_clock_division(patch.clock.divide);
        arp.set_tempo_bpm(patch.clock.bpm);
        let mut pattern = PatternPlayer::new(sample_rate, glide_seconds);
        pattern.set_tempo_bpm(patch.clock.bpm);
        let level = || ParameterSmoother::new(1.0, sample_rate, VOLUME_SMOOTHING_SECONDS);
        Self {
            player,
            patch,
            zone: Zone::DEFAULT,
            stack: KeyStack::default(),
            voice_gain: level(),
            sides: [level(), level()],
            effects: Effects::new(sample_rate),
            arp_keys: PressedKeys::default(),
            pedal: false,
            arp,
            arp_params: ArpParams::default(),
            arp_divide: patch.clock.divide,
            arp_has_keys: false,
            arp_note: None,
            pattern,
            patterns: Handover::default(),
            routes: PatternRoutes::new(),
            silent_keys: 0,
            recorded_keys: heapless::Deque::new(),
            recorded_down: 0,
            tempo_bpm: patch.clock.bpm,
            effects_from: None,
        }
    }

    /// Whether the timbre has voices to play on.
    pub(super) fn is_active(&self) -> bool {
        self.player.region().pack_count() > 0
    }

    fn blocks<'a>(&self, pool: &'a mut Pool) -> &'a mut [VoiceBlock] {
        &mut pool.blocks_mut()[self.player.region().packs()]
    }

    /// Moves the timbre to other voices, whose notes the engine has cut. It forgets its
    /// keys and notes, its pattern stops and its effects fall silent.
    pub(super) fn set_region(&mut self, pool: &mut Pool, region: VoiceRegion) {
        self.arp_keys.clear();
        self.arp.all_notes_off();
        self.arp_note = None;
        let _ = self.pattern.stop();
        let _ = self.pattern.give_up_keys();
        self.silent_keys = 0;
        self.player.forget_notes();
        self.player.set_region(region);
        self.effects.clear();
        self.send_patch(pool);
    }

    pub(super) fn note_on(&mut self, pool: &mut Pool, note: u8, velocity: f32) {
        self.record_press(note, velocity);
        if self.arp_has_keys {
            // With Relatch, the first key of a chord takes the place of the
            // notes that Hold or the pedal keeps.
            if self.patch.arp.relatch && self.arp_keys.is_empty() {
                self.arp.relatch_note_on(note, velocity);
            } else {
                self.arp.note_on(note, velocity);
            }
            self.arp_keys.press(note, velocity);
        } else {
            self.press_key(pool, note, velocity);
        }
    }

    pub(super) fn note_off(&mut self, pool: &mut Pool, note: u8) {
        self.record_release(note);
        if self.arp_has_keys {
            self.arp_keys.release(note);
            self.arp.note_off(note);
            // Of a key that went down and up between two buffers, the first step.
            // Many such keys would have the next one play them all at once.
            self.arp.drop_missed_steps();
        } else {
            self.release_key(pool, note);
        }
    }

    pub(super) fn all_notes_off(&mut self, pool: &mut Pool) {
        self.arp_keys.clear();
        self.arp.all_notes_off();
        self.arp_note = None;
        self.player.all_notes_off(pool);
        self.silence_pattern(pool);
    }

    pub(super) fn sustain_pedal(&mut self, pool: &mut Pool, pressed: bool) {
        self.pedal = pressed;
        self.send_arp(pool);
        if !self.arp_has_keys {
            self.player.set_sustain_pedal(pool, pressed);
            self.follow_released_keys(pool);
        }
    }

    /// Sets one parameter; a note that sounds glides to it.
    pub(super) fn set_param(&mut self, pool: &mut Pool, id: ParamId, value: f32) {
        self.patch.set_param(id, value);
        self.send_voice(pool);
        // The voice's knobs, which move most, leave the rest alone.
        let after_the_voice = ParamId::ArpEnabled as u16..=ParamId::ReverbTone as u16;
        if after_the_voice.contains(&(id as u16)) {
            self.send_arp(pool);
            self.send_effects();
        }
    }

    pub(super) fn set_tempo(&mut self, bpm: f32) {
        self.tempo_bpm = bpm;
        self.arp.set_tempo_bpm(bpm);
        self.pattern.set_tempo_bpm(bpm);
        self.send_effects();
    }

    /// Whether a note, an echo or the reverb still sounds, or a pattern plays.
    pub(super) fn is_sounding(&self, pool: &Pool) -> bool {
        self.pattern.is_running()
            || (self.is_active() && self.player.active_voice_count(pool) > 0)
            || self.effects.is_ringing()
    }

    /// Replaces a route of the matrix; a disabled one has no source.
    pub(super) fn set_route(&mut self, pool: &mut Pool, slot: u8, route: ModulationRoute) {
        let source = ModSource::ALL.get(usize::from(route.source.0));
        let destination = ModDestination::ALL.get(usize::from(route.destination.0));
        let (Some(&source), Some(&destination)) = (source, destination) else {
            return;
        };
        let slot = usize::from(slot);
        if let Some(found) = self.patch.modulation.get_mut(slot) {
            *found = ModSlot {
                enabled: route.enabled,
                source,
                destination,
                amount: route.amount.clamp(-1.0, 1.0),
            };
            self.send_voice(pool);
        }
    }

    pub(super) fn play_arp(&mut self, pool: &mut Pool, event: ArpEvent) {
        match event {
            ArpEvent::Step(note) => {
                self.follow_arp(pool, true);
                self.end_arp_note(pool);
                self.arp_note = Some(note);
                let velocity = self.arp.current_velocity();
                // Its notes are the keys of a pattern that plays a step for each.
                if self.pattern.steps_with_keys() {
                    self.press_key(pool, note, velocity);
                } else {
                    self.player.note_on(pool, note, velocity);
                }
            }
            ArpEvent::Release(_) => {
                self.end_arp_note(pool);
                self.follow_arp(pool, false);
            }
        }
    }

    fn end_arp_note(&mut self, pool: &mut Pool) {
        if let Some(last) = self.arp_note.take() {
            // The pattern may be another one by now than when the note began.
            self.release_key(pool, last);
        }
    }

    pub(super) fn send_patch(&mut self, pool: &mut Pool) {
        self.send_voice(pool);
        self.send_arp(pool);
        self.send_effects();
    }

    /// Gives the voices and the player of notes the patch's settings.
    pub(super) fn send_voice(&mut self, pool: &mut Pool) {
        // A timbre that does not play has no voices to tell.
        if !self.is_active() {
            return;
        }
        let sound = self.sound();
        let PlayPatch {
            glide,
            legato,
            mode,
            unison_voices,
            unison_detune,
            ..
        } = sound.play;
        let poly = VOICES > 1 && mode == PlayMode::Poly;
        let voices = self.player.region().voice_capacity().min(VOICES);
        let unison_voices = usize::from(unison_voices).clamp(1, voices);
        let detune_cents = unison_width_cents(unison_detune);
        let stack = KeyStack {
            voices: if poly { unison_voices } else { 1 },
            detune_cents,
        };
        let was = self.player.settings.unison;
        let was_stack = self.stack;
        let regrouped = was.enabled == poly
            || was.voicing.voice_count() != unison_voices
            || was_stack.voices != stack.voices;
        let detuned = was.detune_cents != detune_cents;
        self.stack = stack;
        self.player.set_key_stack(stack);
        let settings = &mut self.player.settings;
        settings.unison = UnisonSettings {
            enabled: !poly,
            voicing: UnisonVoicing::Stack(unison_voices),
            detune_cents,
        };
        (settings.key_mode, settings.glide) = match (legato, glide > 0.0) {
            (false, false) => (KeyMode::LastRetrigger, KeyGlide::Off),
            (false, true) => (KeyMode::LastRetrigger, KeyGlide::Always),
            (true, false) => (KeyMode::Last, KeyGlide::Off),
            (true, true) => (KeyMode::Last, KeyGlide::Legato),
        };
        // Legato is how one voice takes a new key. Each key of Poly strikes a
        // voice of its own, which would slide from a note of the same chord.
        if poly && legato {
            settings.glide = KeyGlide::Off;
        }
        for block in self.blocks(pool) {
            block.set_patch(&sound);
        }
        if VOICES > 1 {
            self.place_voices(pool, poly, unison_voices);
        }
        // Equal power: a stack is about as loud as one voice.
        let gain = if poly { POLY_GAIN } else { 1.0 };
        let gain = gain / libm::sqrtf(unison_voices as f32);
        // At once while nothing sounds, so that the next note has it in full.
        let silent = self
            .blocks(pool)
            .iter()
            .all(|block| (0..VOICES_PER_BLOCK).all(|lane| block.is_silent(lane)));
        if silent {
            self.voice_gain.snap(gain);
        } else {
            self.voice_gain.set_target(gain);
        }
        if regrouped {
            self.player.restart_notes(pool, true);
        } else if detuned {
            self.player.refresh_detune(pool);
        }
    }

    /// Where the spread puts each voice: in Poly all of them take turns left and
    /// right, in Mono those of the stack do, and a voice on its own stays in
    /// the middle.
    fn place_voices(&self, pool: &mut Pool, poly: bool, unison_voices: usize) {
        let region = self.player.region();
        let count = if poly {
            region.voice_capacity()
        } else {
            unison_voices
        };
        for (block_index, block) in self.blocks(pool).iter_mut().enumerate() {
            block.set_pan_positions(core::array::from_fn(|lane| {
                let voice = voice_index(block_index, lane);
                if count > 1 && voice < count {
                    voice_pan_position(voice, count)
                } else {
                    0.0
                }
            }));
        }
    }

    /// Gives the arpeggiator the patch's settings and the pedal, if they have
    /// changed. The pedal reaches it as Hold, so that either of the two keeps
    /// the notes whatever the other does; Relatch is [`Self::note_on`]'s.
    pub(super) fn send_arp(&mut self, pool: &mut Pool) {
        if self.arp_divide != self.patch.clock.divide {
            self.arp_divide = self.patch.clock.divide;
            self.arp.set_clock_division(self.arp_divide);
        }
        let patch = self.patch.arp;
        let params = ArpParams {
            enabled: patch.enabled,
            mode: patch.mode,
            range: patch.range,
            repeats: patch.repeats,
            hold: patch.hold || self.pedal,
            ..ArpParams::default()
        };
        if params == self.arp_params {
            return;
        }
        self.arp_params = params;
        self.arp.set_params(&self.arp_params);
        self.route_keys(pool);
        if self.arp_has_keys {
            // As in `note_off`: this may have let the last notes go.
            self.arp.drop_missed_steps();
        }
    }

    /// Gives the keys to the arpeggiator, or takes them back for the player and the
    /// pattern, if they are not where they belong.
    pub(super) fn route_keys(&mut self, pool: &mut Pool) {
        let arp_has_keys = self.arp_params.enabled && !self.sequence_active();
        if arp_has_keys == self.arp_has_keys {
            return;
        }
        if arp_has_keys {
            self.take_keys_from_pattern(pool);
            self.arp_keys.clear();
            for (note, velocity) in self.player.keys_down() {
                self.arp_keys.press(note, velocity);
            }
            self.player.set_sustain_pedal(pool, false);
            self.player.all_notes_off(pool);
            for (note, velocity) in self.arp_keys.iter() {
                self.arp.note_on(note, velocity);
            }
            self.arp_has_keys = true;
        } else {
            self.arp.all_notes_off();
            self.end_arp_note(pool);
            for (note, velocity) in self.arp_keys.iter() {
                self.player.note_on(pool, note, velocity);
            }
            self.arp_keys.clear();
            self.player.set_sustain_pedal(pool, self.pedal);
            self.arp_has_keys = false;
            self.give_keys_to_pattern(pool);
        }
        self.follow_gate(pool);
    }

    /// Works out the effects' settings, if what they follow from has changed:
    /// every knob of the patch comes this way.
    pub(super) fn send_effects(&mut self) {
        let Patch { delay, reverb, .. } = self.sound();
        let from = Some((delay, reverb, self.tempo_bpm));
        if from == self.effects_from {
            return;
        }
        self.effects_from = from;
        let seconds = match delay.sync.beats() {
            None => delay_time_seconds(delay.time),
            Some(beats) => {
                let mut seconds = beats * 60.0 / self.tempo_bpm;
                // Halving keeps it straight, dotted or triplet, and on the beat.
                while seconds > DELAY_SECONDS.1 {
                    seconds *= 0.5;
                }
                seconds
            }
        };
        self.effects.set_delay(
            delay.mix,
            seconds,
            delay_feedback(delay.feedback),
            delay_tone_hz(delay.tone),
        );
        self.effects.set_reverb(
            reverb.mix,
            reverb_decay_seconds(reverb.decay),
            reverb_tone_hz(reverb.tone),
        );
    }
}
