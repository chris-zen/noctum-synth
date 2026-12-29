//! Polyphonic voice allocation and mixing.

#[cfg(test)]
use noctum_core::dsp::filter::MAX_CUTOFF_HZ;
#[cfg(any(test, not(feature = "render-phases")))]
use noctum_core::profiling::RenderContext;
use noctum_core::{
    ClockDivision, KeyMode, VOICE_PACKS, VOICES_PER_BLOCK,
    arp::ArpEngine,
    dsp::{
        DEFAULT_PARAMETER_SMOOTHING_SECONDS, FilterOversampling, FilterType,
        parameter_smoother::ParameterSmoother,
    },
    math::F32,
    sequencer::{MAX_ROWS, PatternBank, PatternPlayer},
    voice::{self, KeyGlide, NotePlayer, UnisonVoicing, VoiceRegion, block_layout},
};
use noctum_placement::audio_rate;

#[cfg(any(test, not(feature = "render-phases")))]
use crate::instrument::voice::VoiceControl;
use crate::instrument::{
    ArpParam, AuxEnvParam, ChordMemory, ControlMessage, EffectModulation, EffectsState, EnvId,
    EnvParam, GlideMode, LayerPatch, LfoParam, ModDestination, ModRoute, ModulationParam, ParamId,
    TransportCommand, UNISON_DETUNE_MAX_CENTS, UnisonMode, VoiceParam,
    units::{cutoff_raw_to_hz, pattern_glide_seconds},
    voice::{PatchModulation, PerformanceModulation, VoiceBlock},
};

#[cfg(feature = "render-phases")]
mod phases;
#[cfg(feature = "render-phases")]
pub(crate) use phases::EffectsSection;
mod pattern;
mod sequencers;

#[cfg(feature = "render-phases")]
pub(crate) use sequencers::{EVENTS_PER_FRAME, LayerEvent};

/// Controllers that move the filter of the sounding voices without changing
/// the program.
pub const MIDI_CC_FILTER_RESONANCE: u8 = 71;
pub const MIDI_CC_FILTER_CUTOFF: u8 = 74;

/// The Rev2 voice blocks, shared by the layers.
///
/// ```compile_fail
/// use noctum_hesper::instrument::VoicePool;
///
/// let _ = VoicePool::<0>::new(48_000.0);
/// ```
pub type VoicePool<const PACKS: usize = VOICE_PACKS> = voice::VoicePool<VoiceBlock, PACKS>;

/// The left and right levels of a layer's output. Panning lowers one side, so
/// a centred layer plays both as they are.
#[audio_rate]
#[inline]
pub(crate) fn output_gains(
    volume: &mut ParameterSmoother,
    pan: &mut ParameterSmoother,
) -> (f32, f32) {
    let volume = volume.render_audio();
    let pan = pan.render_audio();
    (volume * (1.0 - pan.max(0.0)), volume * (1.0 + pan.min(0.0)))
}

/// Logical state and processing for one synth layer.
pub struct Layer<const PACKS: usize = VOICE_PACKS> {
    /// Plays keys, arpeggiator and sequencer notes on the layer's voices.
    player: NotePlayer<PACKS, MAX_ROWS>,
    glide_enabled: bool,
    glide_mode: GlideMode,
    unison_mode: UnisonMode,
    unison_chord: ChordMemory,
    /// Without the values of the pattern's rows, which `pattern` has.
    performance: PerformanceModulation<'static>,
    modulation: PatchModulation,
    last_effect_modulation: EffectModulation,
    arp: ArpEngine,
    pattern: PatternPlayer,
    /// Held keys that only transpose the pattern, one bit each.
    silent_keys: u128,
    effects: EffectsState,
    local_tempo_bpm: f32,
    tempo_bpm: f32,
    clock_division: ClockDivision,
    program_volume: ParameterSmoother,
    pan: ParameterSmoother,
    transpose: i8,
}

impl<const PACKS: usize> Layer<PACKS> {
    const _VALID_PACK_COUNT: () = assert!(PACKS > 0, "layer must contain at least one voice pack");

    /// Creates a layer for a pool of at most 32 voices, the capacity of the
    /// voice bookkeeping. A larger pool is rejected at compile time:
    ///
    /// ```compile_fail
    /// use noctum_hesper::instrument::Layer;
    ///
    /// let _ = Layer::<64>::new(48_000.0);
    /// ```
    pub fn new(sample_rate: f32) -> Self {
        let () = Self::_VALID_PACK_COUNT;
        let patch = LayerPatch::default();
        let mut effects = EffectsState::new(sample_rate);
        effects.set_tempo_bpm(noctum_core::tempo::DEFAULT_TEMPO_BPM);
        Self {
            player: NotePlayer::new(),
            glide_enabled: false,
            glide_mode: GlideMode::default(),
            unison_mode: UnisonMode::default(),
            unison_chord: ChordMemory::default(),
            performance: PerformanceModulation::default(),
            modulation: PatchModulation::new(&patch),
            last_effect_modulation: EffectModulation::default(),
            arp: ArpEngine::new(sample_rate),
            pattern: PatternPlayer::new(sample_rate, pattern_glide_seconds),
            silent_keys: 0,
            effects,
            local_tempo_bpm: noctum_core::tempo::DEFAULT_TEMPO_BPM,
            tempo_bpm: noctum_core::tempo::DEFAULT_TEMPO_BPM,
            clock_division: ClockDivision::default(),
            program_volume: ParameterSmoother::new(
                0.8,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            pan: ParameterSmoother::new(0.0, sample_rate, DEFAULT_PARAMETER_SMOOTHING_SECONDS),
            transpose: 0,
        }
    }

    fn sync_lfo_engines(&mut self, pool: &mut VoicePool<PACKS>) {
        for block in pool.region_mut(self.player.region()) {
            block.refresh_lfo_engines();
        }
    }

    /// Loads a program's layer and the patterns that go with it. Later calls
    /// must pass the same ones.
    pub(crate) fn apply_patch(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        patch: &LayerPatch,
        patterns: Option<&PatternBank>,
    ) {
        let was_active = self.sequence_active();
        let held = !patch.arp.enabled && self.holds_keys();
        let ended = self.pattern.set_keys_held(held) | self.pattern.set_patterns(patterns);
        self.end_changed_pattern_notes(pool, ended, was_active);
        self.modulation.apply_patch(patch);
        self.modulation
            .set_pattern(patterns.map(PatternBank::selected));
        pool.set_region_pan_positions(self.player.region());
        for block in pool.region_mut(self.player.region()) {
            block.set_tempo_bpm(patch.bpm);
            block.set_clock_division(patch.clock_divide);
            block.apply_voice_patch(patch);
        }
        self.sync_lfo_engines(pool);
        self.glide_enabled = patch.glide_enabled;
        self.glide_mode = patch.glide_mode;
        self.unison_mode = patch.unison_mode;
        self.unison_chord = patch.unison_chord;
        self.player.settings.key_mode = patch.key_mode;
        self.player.settings.unison.enabled = patch.unison_enabled;
        self.player.settings.unison.detune_cents =
            patch.unison_detune.clamp(0.0, UNISON_DETUNE_MAX_CENTS);
        self.update_player_settings();
        self.arp.set_params(&patch.arp);
        self.arp.set_clock_division(patch.clock_divide);
        self.gate_keys(pool, self.pattern.gates_keys());
        self.follow_gate(pool);
        self.pattern.set_tempo_bpm(patch.bpm);
        self.effects.set_params(patch.effects);
        self.local_tempo_bpm = patch.bpm.clamp(30.0, 250.0);
        self.clock_division = patch.clock_divide;
        self.program_volume
            .snap(patch.program_volume.clamp(0.0, 1.0));
        self.pan.snap(patch.pan.clamp(-1.0, 1.0));
        if self.transpose != patch.transpose {
            // Held keys would be released as other notes than they started.
            self.release_all(pool);
            self.transpose = patch.transpose;
        }
        self.rebuild_sounding_notes(pool);
        self.update_routing_transition(pool, was_active);
    }

    #[cfg(test)]
    pub(crate) fn pitch_bend(&self) -> f32 {
        self.performance.pitch_bend
    }

    pub(crate) fn assign_region(&mut self, region: VoiceRegion) {
        self.player.set_region(region);
    }

    pub(crate) fn clear_note_state(&mut self) {
        self.player.forget_notes();
        self.arp.all_notes_off();
        self.arp.set_sustain_pedal(false);
        let _ = self.pattern.stop();
        let _ = self.pattern.give_up_keys();
        self.silent_keys = 0;
    }

    /// Applies a message to this layer, whichever layer it is addressed to.
    /// Those for the whole instrument are left to the engine.
    pub fn handle_control(&mut self, pool: &mut VoicePool<PACKS>, msg: impl Into<ControlMessage>) {
        let msg = msg.into();
        match msg {
            ControlMessage::NoteOn { note, velocity } => {
                if velocity <= 0.0 {
                    self.handle_note_off(pool, note);
                    return;
                }
                self.note_on(pool, note, velocity.clamp(0.0, 1.0));
            }
            ControlMessage::NoteOff { note } => {
                self.handle_note_off(pool, note);
            }
            ControlMessage::AllNotesOff => self.release_all(pool),
            ControlMessage::SetUnisonChord { chord, .. } => {
                self.unison_chord = chord;
                self.update_player_settings();
                if self.player.settings.unison.enabled && self.unison_mode == UnisonMode::Chord {
                    self.rebuild_sounding_notes(pool);
                }
            }
            ControlMessage::SetParam { param, value, .. } => {
                if let Some(param) = ParamId::from_index(param) {
                    self.set_param(pool, param, value);
                }
            }
            ControlMessage::SetModulation { slot, route, .. } => {
                if let Some(mod_route) = ModRoute::from_slot(slot)
                    && let Some(new) = mod_route.read(&route)
                {
                    self.modulation.set_mod_route(
                        mod_route,
                        new.enabled,
                        new.source,
                        new.destination,
                        new.amount,
                    );
                    self.sync_lfo_engines(pool);
                }
            }
            ControlMessage::SetModulationSource { .. }
            | ControlMessage::SetModulationDestination { .. }
            | ControlMessage::SetModulationAmount { .. } => {
                if let Some((_, route, parameter)) = ModulationParam::from_message(&msg) {
                    self.modulation.set_mod_route_param(route, parameter);
                    self.sync_lfo_engines(pool);
                }
            }
            // The engine calls `edit_pattern` and `record_pattern`, as it keeps
            // the pattern.
            ControlMessage::EditPattern { .. } | ControlMessage::RecordPattern { .. } => {}
            ControlMessage::RunSequencer { command, .. } => self.set_transport(pool, command),
            ControlMessage::PitchBend { value } => {
                self.performance.pitch_bend = value.clamp(-1.0, 1.0);
            }
            ControlMessage::ModWheel { value } => {
                self.performance.mod_wheel = value.clamp(0.0, 1.0);
            }
            ControlMessage::Pressure { value } => {
                self.performance.pressure = value.clamp(0.0, 1.0);
            }
            ControlMessage::SustainPedal { pressed } => {
                self.set_sustain_pedal(pool, pressed);
            }
            ControlMessage::ControlChange { controller, value } => {
                let value = value.clamp(0.0, 1.0);
                match controller {
                    2 => self.performance.breath = value,
                    4 => self.performance.foot = value,
                    11 => self.performance.expression = value,
                    MIDI_CC_FILTER_RESONANCE => {
                        for block in pool.region_mut(self.player.region()) {
                            block.set_filter_resonance(value);
                        }
                    }
                    MIDI_CC_FILTER_CUTOFF => {
                        let cutoff = midi_filter_cutoff_hz(value);
                        for block in pool.region_mut(self.player.region()) {
                            block.set_filter_cutoff(cutoff);
                        }
                    }
                    _ => {}
                }
            }
            ControlMessage::SetEditLayer(_)
            | ControlMessage::SetGlobalParam { .. }
            | ControlMessage::MidiRealtime(_) => {}
        }
    }

    fn release_all(&mut self, pool: &mut VoicePool<PACKS>) {
        self.player.all_notes_off(pool);
        self.arp.all_notes_off();
        let _ = self.pattern.stop();
        let _ = self.pattern.give_up_keys();
        self.silent_keys = 0;
        self.follow_gate(pool);
    }

    /// The note a key plays on this layer, if the transposition leaves it one.
    fn transposed(&self, key: u8) -> Option<u8> {
        u8::try_from(i16::from(key) + i16::from(self.transpose))
            .ok()
            .filter(|&note| note < 128)
    }

    pub(crate) fn note_on(&mut self, pool: &mut VoicePool<PACKS>, key: u8, velocity: f32) {
        let Some(note) = self.transposed(key) else {
            return;
        };
        if self.pattern.has_gate_row() && !self.arp_takes_keys() {
            // The gate first: whether this key joins depends on it.
            let ended = self.pattern.press_key(note);
            self.end_pattern_notes(pool, ended);
            self.follow_gate(pool);
            if self.pattern.steps_with_keys() {
                self.player.press_gated_key(note, velocity);
            } else {
                self.player.note_on(pool, note, velocity);
            }
            return;
        }
        self.handle_note_on_voice(pool, note, velocity);
        if self.arp_takes_keys() {
            // Its notes step the pattern, not the keys.
            return;
        }
        let ended = self.pattern.press_key(note);
        self.end_pattern_notes(pool, ended);
    }

    fn handle_note_on_voice(&mut self, pool: &mut VoicePool<PACKS>, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        if self.arp_takes_keys() {
            self.player.press_key(note, velocity);
            self.arp.note_on(note, velocity);
        } else if self.pattern.takes_keys() {
            self.silent_keys |= 1 << note;
        } else {
            self.player.note_on(pool, note, velocity);
        }
    }

    fn handle_note_off(&mut self, pool: &mut VoicePool<PACKS>, key: u8) {
        let Some(note) = self.transposed(key) else {
            return;
        };
        self.handle_note_off_voice(pool, note);
        if !self.holds_keys() && !self.arp_takes_keys() {
            let ended = self.pattern.set_keys_held(false);
            self.end_pattern_notes(pool, ended);
        }
        self.follow_gate(pool);
    }

    fn handle_note_off_voice(&mut self, pool: &mut VoicePool<PACKS>, note: u8) {
        if note >= 128 {
            return;
        }
        let was_silent = self.silent_keys & (1 << note) != 0;
        self.silent_keys &= !(1 << note);
        // A key that was pressed again without a release may also sound.
        if was_silent && !self.player.keys().iter().any(|(key, _)| key == note) {
            return;
        }
        if self.arp_takes_keys() {
            self.player.release_key(note);
            self.arp.note_off(note);
        } else {
            self.player.note_off(pool, note);
        }
    }

    /// Whether the arpeggiator plays the keys. A pattern that runs free gives
    /// them back to the player.
    fn arp_takes_keys(&self) -> bool {
        self.arp.params().enabled && !self.sequence_active()
    }

    /// Gives the player the Rev2's glide and unison settings in its own terms.
    fn update_player_settings(&mut self) {
        self.player.settings.glide = match (self.glide_enabled, self.glide_mode.is_auto()) {
            (false, _) => KeyGlide::Off,
            (true, false) => KeyGlide::Always,
            (true, true) => KeyGlide::Legato,
        };
        self.player.settings.unison.voicing = match self.unison_mode.voice_count() {
            Some(count) => UnisonVoicing::Stack(count),
            None => UnisonVoicing::Chord(self.unison_chord),
        };
    }

    fn rebuild_sounding_notes(&mut self, pool: &mut VoicePool<PACKS>) {
        if self.pattern.is_in_use() {
            self.player.restart_notes(pool, !self.arp.params().enabled);
            return;
        }
        self.player.silence(pool);
        if !self.arp.params().enabled {
            self.player.replay_keys(pool);
        }
    }

    fn set_sustain_pedal(&mut self, pool: &mut VoicePool<PACKS>, pressed: bool) {
        let arpeggiated = self.arp.params().enabled;
        // A lifted pedal reaches both: the arpeggiator or its settings may have
        // changed since it was pressed.
        if arpeggiated || !pressed {
            self.arp.set_sustain_pedal(pressed);
        }
        if arpeggiated && pressed && !self.arp.sustain_forward() {
            return;
        }
        self.player.set_sustain_pedal(pool, pressed);
        if self.player.gates_keys() && !self.holds_keys() && !self.arp_takes_keys() {
            let ended = self.pattern.set_keys_held(false);
            self.end_pattern_notes(pool, ended);
            self.follow_gate(pool);
        }
    }

    pub(crate) fn set_param(&mut self, pool: &mut VoicePool<PACKS>, id: ParamId, value: f32) {
        match id {
            ParamId::Voice(VoiceParam::UnisonEnabled) => {
                let enabled = value >= 0.5;
                let unison = &mut self.player.settings.unison;
                if enabled != unison.enabled {
                    unison.enabled = enabled;
                    self.rebuild_sounding_notes(pool);
                }
                return;
            }
            ParamId::Voice(VoiceParam::UnisonMode) => {
                let mode = UnisonMode::from_index(value as usize);
                if mode != self.unison_mode {
                    self.unison_mode = mode;
                    self.update_player_settings();
                    if self.player.settings.unison.enabled {
                        self.rebuild_sounding_notes(pool);
                    }
                }
                return;
            }
            ParamId::Voice(VoiceParam::UnisonDetune) => {
                self.player.settings.unison.detune_cents =
                    value.clamp(0.0, UNISON_DETUNE_MAX_CENTS);
                self.player.refresh_detune(pool);
                return;
            }
            ParamId::Voice(VoiceParam::KeyMode) => {
                self.player.settings.key_mode = KeyMode::from_index(value as usize);
                self.player.reselect_key(pool);
                return;
            }
            ParamId::Voice(VoiceParam::GlideEnabled) => {
                self.glide_enabled = value >= 0.5;
                self.update_player_settings();
            }
            ParamId::Voice(VoiceParam::GlideMode) => {
                self.glide_mode = GlideMode::from_index(value as usize);
                self.update_player_settings();
            }
            ParamId::Lfo(slot, LfoParam::Depth) => {
                self.modulation.set_lfo_depth(slot.index(), value)
            }
            ParamId::Lfo(slot, LfoParam::Destination) => self
                .modulation
                .set_lfo_destination(slot.index(), ModDestination::from_index(value as usize)),
            ParamId::AuxEnv(AuxEnvParam::Destination) => self
                .modulation
                .set_aux_destination(ModDestination::from_index(value as usize)),
            ParamId::Env(EnvId::Aux, EnvParam::Amount) => self.modulation.set_aux_amount(value),
            ParamId::Arp(ArpParam::Enabled) => {
                let became_enabled = value >= 0.5 && !self.arp.params().enabled;
                self.arp.set_enabled(value >= 0.5);
                if became_enabled {
                    // Repopulate arp held_notes from currently pressed keys, since
                    // the arp's clear() on disable wiped its internal state.
                    for (note, velocity) in self.player.keys_down() {
                        self.arp.note_on(note, velocity);
                    }
                }
                self.hand_keys_to_pattern_or_arp(pool);
                self.rebuild_sounding_notes(pool);
                return;
            }
            ParamId::Arp(ArpParam::Mode) => {
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    mode: noctum_core::arp::ArpMode::from_index(value as usize),
                    ..self.arp.params().clone()
                });
                return;
            }
            ParamId::Arp(ArpParam::Range) => {
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    range: (value as u8).clamp(0, 2) + 1,
                    ..self.arp.params().clone()
                });
                return;
            }
            ParamId::Arp(ArpParam::Repeats) => {
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    repeats: (value as u8).clamp(0, 2) + 1,
                    ..self.arp.params().clone()
                });
                return;
            }
            ParamId::Arp(ArpParam::Relatch) => {
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    relatch: value >= 0.5,
                    ..self.arp.params().clone()
                });
                return;
            }
            ParamId::Arp(ArpParam::Hold) => {
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    hold: value >= 0.5,
                    ..self.arp.params().clone()
                });
                return;
            }
            ParamId::Arp(ArpParam::BeatSync) => {
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    beat_sync: value >= 0.5,
                    ..self.arp.params().clone()
                });
                return;
            }
            ParamId::Arp(ArpParam::SustainMode) => {
                let mode = match value as usize {
                    0 => noctum_core::arp::ArpSustainMode::ArpHold,
                    2 => noctum_core::arp::ArpSustainMode::ArpHoldMom,
                    _ => noctum_core::arp::ArpSustainMode::Sustain,
                };
                self.arp.set_params(&noctum_core::arp::ArpParams {
                    sustain_mode: mode,
                    ..self.arp.params().clone()
                });
                return;
            }
            _ => {}
        }
        for block in pool.region_mut(self.player.region()) {
            block.set_param(id, value);
        }
        if matches!(id, ParamId::Lfo(_, LfoParam::Depth | LfoParam::Destination)) {
            self.sync_lfo_engines(pool);
        }
    }

    pub(crate) fn set_tempo_bpm(&mut self, pool: &mut VoicePool<PACKS>, bpm: f32) {
        self.tempo_bpm = bpm.clamp(30.0, 250.0);
        self.effects.set_tempo_bpm(self.tempo_bpm);
        for block in pool.region_mut(self.player.region()) {
            block.set_tempo_bpm(self.tempo_bpm);
        }
        self.arp.set_tempo_bpm(self.tempo_bpm);
        self.pattern.set_tempo_bpm(self.tempo_bpm);
    }

    pub(crate) fn set_clock_division(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        division: ClockDivision,
    ) {
        self.clock_division = division;
        for block in pool.region_mut(self.player.region()) {
            block.set_clock_division(division);
        }
        self.arp.set_clock_division(division);
    }

    pub(crate) fn set_external_clock(&mut self, external: bool) {
        self.arp.set_external_clock(external);
        self.pattern.set_external_clock(external);
    }

    pub(crate) fn midi_clock_tick(&mut self) {
        self.arp.midi_clock_tick();
        self.pattern.midi_clock_tick();
    }

    pub(crate) fn set_transport(&mut self, pool: &mut VoicePool<PACKS>, command: TransportCommand) {
        let was_active = self.sequence_active();
        match command {
            TransportCommand::Start => {
                self.stop_pattern(pool);
                let _ = self.pattern.start();
                self.follow_gate(pool);
                // Also when a pattern was running: after a program change the
                // held keys still have to sound.
                if self.sequence_active() {
                    self.give_keys_to_player(pool);
                }
                return;
            }
            TransportCommand::Continue => self.pattern.resume(),
            TransportCommand::Stop => self.stop_pattern(pool),
        }
        self.follow_gate(pool);
        self.update_routing_transition(pool, was_active);
    }

    fn stop_pattern(&mut self, pool: &mut VoicePool<PACKS>) {
        let was_active = self.sequence_active();
        let ended = self.pattern.stop();
        self.end_changed_pattern_notes(pool, ended, was_active);
    }

    fn give_keys_to_player(&mut self, pool: &mut VoicePool<PACKS>) {
        if !self.arp.params().enabled {
            return;
        }
        if let Some(note) = self.arp.current_note() {
            self.player.stop_note(pool, note);
        }
        self.arp.all_notes_off();
        self.player.play_keys_as_notes(pool);
    }

    fn give_keys_to_arp(&mut self, pool: &mut VoicePool<PACKS>) {
        if !self.arp.params().enabled {
            return;
        }
        self.player.give_up_keys(pool);
        self.arp.all_notes_off();
        for (note, velocity) in self.player.keys_down() {
            self.arp.note_on(note, velocity);
        }
    }

    /// Moves the keys between the arpeggiator and the player when a pattern
    /// started or stopped.
    fn update_routing_transition(&mut self, pool: &mut VoicePool<PACKS>, was_active: bool) {
        match (was_active, self.sequence_active()) {
            (true, false) => self.give_keys_to_arp(pool),
            (false, true) => self.give_keys_to_player(pool),
            _ => {}
        }
    }

    #[cfg(any(test, not(feature = "render-phases")))]
    pub(crate) fn next<'a>(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        patterns: impl Fn() -> Option<&'a PatternBank>,
        ctx: &mut RenderContext<'_>,
    ) -> (f32, f32) {
        if self.is_pattern_switch_due()
            && let Some(bank) = patterns()
        {
            self.switch_pattern(pool, bank);
        }
        self.advance_sequencers(pool, patterns);
        let control = VoiceControl {
            performance: PerformanceModulation {
                rows: self.pattern.values(),
                ..self.performance
            },
            modulation: &self.modulation,
        };
        let frame = self.player.render(pool, control, ctx);
        self.last_effect_modulation = EffectModulation::mean(&frame);
        (frame.left, frame.right)
    }

    pub fn effect_modulation(&self) -> EffectModulation {
        self.last_effect_modulation
    }

    pub fn active_notes(&self, pool: &VoicePool<PACKS>) -> ActiveNotes<PACKS> {
        let mut notes = ActiveNotes::<PACKS>::new();
        self.for_each_active_note(pool, |note| {
            notes.push(note);
        });
        notes
    }

    pub fn active_notes_into(&self, pool: &VoicePool<PACKS>, out: &mut [u8]) -> usize {
        let mut len = 0;
        self.for_each_active_note(pool, |note| {
            if len < out.len() {
                out[len] = note;
                len += 1;
            }
        });
        len
    }

    pub fn for_each_active_note(&self, pool: &VoicePool<PACKS>, f: impl FnMut(u8)) {
        self.player.for_each_active_note(pool, f);
    }

    pub fn active_voice_count(&self, pool: &VoicePool<PACKS>) -> usize {
        self.player.active_voice_count(pool)
    }

    /// The physical voices that sound, one bit each: bit `n` is voice `n` of
    /// the pool, counted pack by pack.
    pub fn active_voice_mask(&self, pool: &VoicePool<PACKS>) -> u32 {
        self.player.active_voice_mask(pool)
    }

    pub fn lowest_active_note(&self, pool: &VoicePool<PACKS>) -> Option<u8> {
        self.player.lowest_active_note(pool)
    }

    pub fn set_filter_oversampling(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        oversampling: FilterOversampling,
    ) {
        for block in pool.region_mut(self.player.region()) {
            block.set_filter_oversampling(oversampling);
        }
    }

    pub fn set_filter_type(&mut self, pool: &mut VoicePool<PACKS>, filter_type: FilterType) {
        for block in pool.region_mut(self.player.region()) {
            block.set_filter_type(filter_type);
        }
    }

    pub fn set_two_pole_self_oscillation(&mut self, pool: &mut VoicePool<PACKS>, enabled: bool) {
        for block in pool.region_mut(self.player.region()) {
            block.set_two_pole_self_oscillation(enabled);
        }
    }

    pub fn set_output_saturation(&mut self, pool: &mut VoicePool<PACKS>, enabled: bool) {
        for block in pool.region_mut(self.player.region()) {
            block.set_output_saturation(enabled);
        }
    }

    pub(crate) fn effects_mut(&mut self) -> &mut EffectsState {
        &mut self.effects
    }

    #[cfg(not(feature = "render-phases"))]
    pub(crate) fn effects_and_gains(&mut self) -> (&mut EffectsState, (f32, f32)) {
        let gains = output_gains(&mut self.program_volume, &mut self.pan);
        (&mut self.effects, gains)
    }

    pub(crate) fn set_program_volume(&mut self, volume: f32) {
        self.program_volume.set_target(volume.clamp(0.0, 1.0));
    }

    #[cfg(test)]
    pub(crate) fn program_volume(&self) -> f32 {
        self.program_volume.target()
    }

    #[cfg(test)]
    pub(crate) fn program_volume_current(&self) -> f32 {
        self.program_volume.value()
    }

    #[cfg(test)]
    pub(crate) fn has_pressed_key(&self, note: u8) -> bool {
        self.player
            .keys()
            .iter()
            .any(|(pressed, _)| pressed == note)
    }

    pub(crate) fn tempo_bpm(&self) -> f32 {
        self.tempo_bpm
    }

    pub(crate) fn local_tempo_bpm(&self) -> f32 {
        self.local_tempo_bpm
    }

    pub(crate) fn set_local_tempo_bpm(&mut self, bpm: f32) {
        self.local_tempo_bpm = bpm.clamp(30.0, 250.0);
    }
}

#[cfg(test)]
pub(crate) use test_support::TestLayer;

#[cfg(test)]
mod test_support {
    use noctum_core::{
        ClockDivision, VOICE_PACKS,
        profiling::RenderContext,
        sequencer::{BankEdit, Pattern, PatternBank, PatternEdit},
    };

    use crate::instrument::{
        ControlMessage, LayerPatch,
        voice::{PerformanceModulation, VoiceBlock},
    };

    use super::{ActiveNotes, Layer, VoicePool};

    pub(crate) struct TestLayer<const PACKS: usize = VOICE_PACKS> {
        pool: VoicePool<PACKS>,
        layer: Layer<PACKS>,
        patterns: PatternBank,
    }

    impl<const PACKS: usize> TestLayer<PACKS> {
        pub(crate) fn new(sample_rate: f32) -> Self {
            Self {
                pool: VoicePool::new(sample_rate),
                layer: Layer::new(sample_rate),
                patterns: PatternBank::default(),
            }
        }

        pub(crate) fn handle_control(&mut self, message: impl Into<ControlMessage>) {
            self.layer.handle_control(&mut self.pool, message);
        }

        pub(crate) fn apply_patch(&mut self, patch: &LayerPatch) {
            self.apply_patch_with_pattern(patch, &Pattern::default());
        }

        pub(crate) fn apply_patch_with_pattern(&mut self, patch: &LayerPatch, pattern: &Pattern) {
            self.apply_patch_with_patterns(patch, pattern.clone().into());
        }

        pub(crate) fn apply_patch_with_patterns(
            &mut self,
            patch: &LayerPatch,
            patterns: PatternBank,
        ) {
            self.patterns = patterns;
            self.layer
                .apply_patch(&mut self.pool, patch, Some(&self.patterns));
        }

        /// Edits the first pattern.
        pub(crate) fn edit_pattern(&mut self, edit: PatternEdit) {
            self.edit_patterns(BankEdit::Pattern { pattern: 0, edit });
        }

        pub(crate) fn edit_patterns(&mut self, edit: BankEdit) {
            self.layer
                .edit_pattern(&mut self.pool, &mut self.patterns, edit);
        }

        pub(crate) fn record_patterns(&mut self, recording: bool) {
            self.layer
                .record_pattern(&mut self.pool, &self.patterns, recording);
        }

        pub(crate) fn next(&mut self, ctx: &mut RenderContext<'_>) -> (f32, f32) {
            self.layer
                .next(&mut self.pool, || Some(&self.patterns), ctx)
        }

        pub(crate) fn active_voice_mask(&self) -> u32 {
            self.layer.active_voice_mask(&self.pool)
        }

        /// Semitones by which modulation moves oscillator 1 of the first voice.
        pub(crate) fn osc1_pitch_modulation(&self) -> f32 {
            let performance = PerformanceModulation {
                rows: self.layer.pattern.values(),
                ..self.layer.performance
            };
            let driver = &self.pool.blocks()[0].driver;
            driver.osc1_pitch_modulation(performance, &self.layer.modulation)
        }

        pub(crate) fn active_notes(&self) -> ActiveNotes<PACKS> {
            self.layer.active_notes(&self.pool)
        }

        /// Applies only oscillator controls, without advancing voice clocks or audio.
        pub(crate) fn update_oscillator_controls(&mut self) {
            let mut context = noctum_core::create_render_context!();
            for block in self.pool.region_mut(self.layer.player.region()) {
                block.driver.source.update_control(
                    None,
                    &crate::instrument::voice::OscillatorModulation::default(),
                    &mut context,
                );
            }
        }

        pub(crate) fn active_voice_count(&self) -> usize {
            self.layer.active_voice_count(&self.pool)
        }

        pub(crate) fn set_clock_division(&mut self, division: ClockDivision) {
            self.layer.set_clock_division(&mut self.pool, division);
        }

        pub(crate) fn iter(&self) -> core::slice::Iter<'_, VoiceBlock> {
            self.pool.region(self.layer.player.region()).iter()
        }
    }

    impl<const PACKS: usize> core::ops::Deref for TestLayer<PACKS> {
        type Target = Layer<PACKS>;

        fn deref(&self) -> &Self::Target {
            &self.layer
        }
    }

    impl<const PACKS: usize> core::ops::DerefMut for TestLayer<PACKS> {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.layer
        }
    }

    impl<const PACKS: usize> core::ops::Index<usize> for TestLayer<PACKS> {
        type Output = VoiceBlock;

        fn index(&self, index: usize) -> &Self::Output {
            &self.pool.region(self.layer.player.region())[index]
        }
    }

    impl<const PACKS: usize> core::ops::IndexMut<usize> for TestLayer<PACKS> {
        fn index_mut(&mut self, index: usize) -> &mut Self::Output {
            &mut self.pool.region_mut(self.layer.player.region())[index]
        }
    }
}

/// Snapshot of MIDI notes currently sounding across all voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveNotes<const PACKS: usize = VOICE_PACKS> {
    notes: [[u8; VOICES_PER_BLOCK]; PACKS],
    len: usize,
}

impl<const PACKS: usize> Default for ActiveNotes<PACKS> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const PACKS: usize> ActiveNotes<PACKS> {
    pub const fn new() -> Self {
        Self {
            notes: [[0; VOICES_PER_BLOCK]; PACKS],
            len: 0,
        }
    }

    pub fn push(&mut self, note: u8) -> bool {
        if self.len >= self.capacity() {
            return false;
        }

        let (block, lane) = block_layout::voice_location(self.len);
        self.notes[block][lane] = note;
        self.len += 1;
        true
    }

    pub const fn capacity(&self) -> usize {
        PACKS * VOICES_PER_BLOCK
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn contains(&self, note: &u8) -> bool {
        self.iter().any(|held| held == *note)
    }

    pub fn iter(&self) -> ActiveNotesIter<'_, PACKS> {
        ActiveNotesIter {
            notes: self,
            index: 0,
        }
    }
}

pub struct ActiveNotesIter<'a, const PACKS: usize> {
    notes: &'a ActiveNotes<PACKS>,
    index: usize,
}

impl<const PACKS: usize> Iterator for ActiveNotesIter<'_, PACKS> {
    type Item = u8;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.notes.len {
            return None;
        }

        let (block, lane) = block_layout::voice_location(self.index);
        let note = self.notes.notes[block][lane];
        self.index += 1;
        Some(note)
    }
}

/// The cutoff [`MIDI_CC_FILTER_CUTOFF`] asks for, `value` from 0 to 1.
pub fn midi_filter_cutoff_hz(value: f32) -> f32 {
    let raw = F32(value.clamp(0.0, 1.0) * 127.0).round().as_f32() as u16;
    cutoff_raw_to_hz(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noctum_core::{
        VOICE_COUNT,
        sequencer::{NoteStep, Pattern, PatternEdit, RowSettings, StepLength},
        voice::{VoiceAllocator, VoiceLocation, unison_detune_cents},
    };

    use crate::instrument::{
        AmpParam, ArpParam, EnvId, EnvParam, FilterParam, LayerTarget, LfoParam, LfoSlot,
        ModDestination, ModMatrixSlot, ModRoute, ModSource, ModulationParam, OscParam, OscSlot,
        ParamId, VoiceParam, voice::REV2_VOICE_PAN_POSITIONS,
    };

    /// A pattern whose steps all play `notes` for half a step.
    fn chord(notes: &[u8]) -> Pattern {
        let mut pattern = Pattern::default();
        for (row, &note) in notes.iter().enumerate() {
            pattern.apply(PatternEdit::InsertRow {
                row: row as u8,
                settings: RowSettings::for_note(note),
            });
            pattern.rows[row].note_steps_mut().fill(NoteStep {
                on: true,
                length: StepLength::HALF,
                ..NoteStep::default()
            });
        }
        pattern
    }

    fn run<const PACKS: usize>(voices: &mut TestLayer<PACKS>, command: TransportCommand) {
        voices.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command,
        });
    }

    fn process_frames<const PACKS: usize>(voices: &mut TestLayer<PACKS>, frames: usize) {
        let mut ctx = noctum_core::create_render_context!();
        for _ in 0..frames {
            voices.next(&mut ctx);
        }
    }

    fn render_once<const PACKS: usize>(voices: &mut TestLayer<PACKS>) {
        process_frames(voices, 1);
    }

    fn find_gated_note<const PACKS: usize>(
        voices: &TestLayer<PACKS>,
        note: u8,
    ) -> Option<(usize, usize)> {
        for (block_idx, block) in voices.iter().enumerate() {
            for lane in 0..VOICES_PER_BLOCK {
                if block.lanes().gate(lane) && block.lanes().note(lane) == note {
                    return Some((block_idx, lane));
                }
            }
        }
        None
    }

    fn enable_unison<const PACKS: usize>(voices: &mut TestLayer<PACKS>, mode: UnisonMode) {
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonMode),
            mode.index() as f32,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            1.0,
        ));
    }

    #[test]
    fn a_key_sounds_without_a_pattern() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
        voices.apply_patch(&LayerPatch::default());
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        render_once(&mut voices);
        assert!(find_gated_note(&voices, 60).is_some());
    }

    #[test]
    fn stopping_a_pattern_leaves_the_same_note_of_a_key() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
        voices.apply_patch_with_pattern(&LayerPatch::default(), &chord(&[60]));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        run(&mut voices, TransportCommand::Start);
        render_once(&mut voices);
        assert_eq!(
            voices
                .active_notes()
                .iter()
                .filter(|note| *note == 60)
                .count(),
            2
        );
        run(&mut voices, TransportCommand::Stop);
        assert_eq!(
            voices
                .active_notes()
                .iter()
                .filter(|note| *note == 60)
                .count(),
            1
        );
    }

    #[test]
    fn keys_do_not_transpose_a_pattern_by_default() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(100.0);
        voices.apply_patch_with_pattern(&LayerPatch::default(), &chord(&[60]));
        run(&mut voices, TransportCommand::Start);
        render_once(&mut voices);
        voices.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });

        process_frames(&mut voices, 50);

        assert_eq!(
            voices
                .active_notes()
                .iter()
                .filter(|note| *note == 60)
                .count(),
            1,
            "the pattern must keep its pitch"
        );
        assert_eq!(
            voices
                .active_notes()
                .iter()
                .filter(|note| *note == 72)
                .count(),
            1,
            "the live note must play alongside the pattern"
        );
    }

    #[test]
    fn unison_chord_memory_voices_each_note_of_a_pattern() {
        let patch = LayerPatch {
            unison_enabled: true,
            unison_mode: UnisonMode::Chord,
            unison_chord: ChordMemory::from_notes([60, 64, 67]),
            ..LayerPatch::default()
        };
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
        voices.apply_patch_with_pattern(&patch, &chord(&[62]));
        run(&mut voices, TransportCommand::Start);

        render_once(&mut voices);

        let notes: heapless::Vec<u8, 16> = voices.active_notes().iter().collect();
        assert_eq!(notes.as_slice(), &[62, 66, 69]);

        // A released key must hand the stack back to the pattern, not silence it.
        voices.handle_control(ControlMessage::NoteOn {
            note: 50,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: 50 });
        process_frames(&mut voices, 480);
        for note in [62, 66, 69] {
            assert!(find_gated_note(&voices, note).is_some());
        }

        run(&mut voices, TransportCommand::Stop);
        for note in [62, 66, 69] {
            assert!(find_gated_note(&voices, note).is_none());
        }
    }

    #[test]
    fn a_chord_of_a_pattern_that_steals_voices_leaves_no_note_behind() {
        for mut voices in [TestLayer::<1>::new(48_000.0), TestLayer::<1>::new(48_000.0)] {
            let pattern = chord(&[60, 61, 62, 63, 64, 65]);
            voices.apply_patch_with_pattern(&LayerPatch::default(), &pattern);
            run(&mut voices, TransportCommand::Start);
            render_once(&mut voices);
            assert_eq!(voices.active_notes().len(), 6.min(VOICES_PER_BLOCK));
            run(&mut voices, TransportCommand::Stop);
            assert!(voices.active_notes().is_empty());
        }
    }

    #[test]
    fn a_stopped_pattern_ignores_the_pedal_and_the_arpeggiator_plays_again() {
        let mut patch = LayerPatch::default();
        patch.arp.enabled = true;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
        voices.apply_patch_with_pattern(&patch, &chord(&[67]));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::SustainPedal { pressed: true });
        run(&mut voices, TransportCommand::Start);
        render_once(&mut voices);
        assert!(voices.active_notes().contains(&67));
        run(&mut voices, TransportCommand::Stop);
        assert!(!voices.active_notes().contains(&67));
        render_once(&mut voices);
        assert!(voices.active_notes().contains(&60));
    }

    #[test]
    fn repeated_play_stop_and_program_changes_leave_no_note_behind() {
        let mut voices = TestLayer::<2>::new(48_000.0);
        let patterns = [chord(&[60, 64, 67]), chord(&[61, 65, 68])];
        let patch = LayerPatch::default();
        voices.apply_patch_with_pattern(&patch, &patterns[0]);
        for iteration in 0..256 {
            run(&mut voices, TransportCommand::Start);
            render_once(&mut voices);
            if iteration % 3 == 0 {
                voices.apply_patch_with_pattern(&patch, &patterns[iteration / 3 % 2]);
            }
            run(&mut voices, TransportCommand::Stop);
            process_frames(&mut voices, 8);
            assert!(voices.active_notes().is_empty(), "iteration {iteration}");
        }
    }

    fn configure_glide<const PACKS: usize>(voices: &mut TestLayer<PACKS>, mode: GlideMode) {
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::GlideMode),
            mode.index() as f32,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::GlideEnabled),
            1.0,
        ));
    }

    fn gated_note_frequency<const PACKS: usize>(voices: &mut TestLayer<PACKS>, note: u8) -> f32 {
        voices.update_oscillator_controls();
        let (block, lane) = find_gated_note(voices, note).expect("note should be gated");
        voices[block].source().osc1_frequency_hz().lane(lane)
    }

    #[test]
    fn allocation_and_stealing_stay_inside_the_assigned_region() {
        let mut pool = VoicePool::<4>::new(44_100.0);
        let mut layer = Layer::<4>::new(44_100.0);
        layer.player.set_region(VoiceRegion::from_packs(1, 2));

        for note in 36..60 {
            layer.handle_control(
                &mut pool,
                ControlMessage::NoteOn {
                    note,
                    velocity: 1.0,
                },
            );
        }
        let mut ctx = noctum_core::create_render_context!();
        for _ in 0..512 {
            layer.next(&mut pool, || None, &mut ctx);
        }

        assert_eq!(pool.blocks()[0].active_lane_count(), 0);
        assert_eq!(pool.blocks()[3].active_lane_count(), 0);
        assert_eq!(
            layer.active_voice_count(&pool),
            layer.player.region().voice_capacity()
        );
        assert!(
            layer
                .active_notes(&pool)
                .iter()
                .all(|note| (36..60).contains(&note))
        );
    }

    #[test]
    fn auto_glide_requires_a_physically_held_key() {
        let mut staccato = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        configure_glide(&mut staccato, GlideMode::FixedTimeAuto);
        staccato.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        staccato.handle_control(ControlMessage::NoteOff { note: 60 });
        staccato.handle_control(ControlMessage::SustainPedal { pressed: true });
        staccato.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });
        assert!(
            (gated_note_frequency(&mut staccato, 72) - noctum_core::tuning::midi_to_hz(72)).abs()
                < 0.1
        );

        let mut legato = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        configure_glide(&mut legato, GlideMode::FixedTimeAuto);
        legato.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        legato.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });
        assert!(
            (gated_note_frequency(&mut legato, 72) - noctum_core::tuning::midi_to_hz(60)).abs()
                < 0.1
        );
    }

    #[test]
    fn non_auto_glide_uses_the_previous_staccato_note() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        configure_glide(&mut voices, GlideMode::FixedTime);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        voices.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });

        assert!(
            (gated_note_frequency(&mut voices, 72) - noctum_core::tuning::midi_to_hz(60)).abs()
                < 0.1
        );
    }

    #[test]
    fn polyphonic_note_on_does_not_cancel_a_sibling_lane_glide() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        configure_glide(&mut voices, GlideMode::FixedTime);
        for note in [60, 72] {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        process_frames(&mut voices, 1_000);
        let before = gated_note_frequency(&mut voices, 72);
        assert!(before > noctum_core::tuning::midi_to_hz(60));
        assert!(before < noctum_core::tuning::midi_to_hz(72));

        voices.handle_control(ControlMessage::NoteOn {
            note: 76,
            velocity: 1.0,
        });

        let after = gated_note_frequency(&mut voices, 72);
        assert!((after - before).abs() < 0.001);
        process_frames(&mut voices, 1);
        assert!(gated_note_frequency(&mut voices, 72) > after);
    }

    #[test]
    fn every_unison_stack_size_uses_the_requested_voice_count() {
        for (index, mode) in UnisonMode::ALL[..16].iter().copied().enumerate() {
            let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
            enable_unison(&mut voices, mode);
            voices.handle_control(ControlMessage::NoteOn {
                note: 60,
                velocity: 1.0,
            });
            assert_eq!(voices.active_voice_count(), index + 1, "{}", mode.name());
            assert!(voices.active_notes().iter().all(|note| note == 60));
        }
    }

    #[test]
    #[cfg(feature = "wide-4")]
    fn unison_detune_is_symmetric_and_centered() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonDetune),
            16.0,
        ));
        enable_unison(&mut voices, UnisonMode::V4);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        let tuning: [f32; 4] = core::array::from_fn(|voice| {
            unison_detune_cents(voice, 4, voices.player.settings.unison.detune_cents)
        });
        assert_eq!(tuning[0], -16.0);
        assert!((tuning[1] + 16.0 / 3.0).abs() < 0.001);
        assert!((tuning[2] - 16.0 / 3.0).abs() < 0.001);
        assert_eq!(tuning[3], 16.0);
        assert!((tuning.iter().sum::<f32>()).abs() < 0.001);
        voices.update_oscillator_controls();
        let frequencies = voices[0]
            .source()
            .osc1_frequency_hz()
            .into_array::<{ VOICES_PER_BLOCK }>();
        let center = noctum_core::tuning::midi_to_hz(60);
        assert!(frequencies[0] < center);
        assert!(frequencies[3] > center);
        assert!((frequencies[0] * frequencies[3] - center * center).abs() < 1.0);
    }

    #[test]
    fn low_priority_retunes_legato_and_falls_back_on_release() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        enable_unison(&mut voices, UnisonMode::V2);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 8);
        let age = voices[0].lanes().age(0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 0.8,
        });
        assert!(voices.active_notes().iter().all(|note| note == 60));
        assert_eq!(
            voices[0].lanes().age(0),
            age,
            "legato note must not retrigger"
        );

        voices.handle_control(ControlMessage::NoteOn {
            note: 55,
            velocity: 0.7,
        });
        assert!(voices.active_notes().iter().all(|note| note == 55));
        assert_eq!(voices[0].lanes().age(0), age);
        voices.handle_control(ControlMessage::NoteOff { note: 55 });
        assert!(voices.active_notes().iter().all(|note| note == 60));
    }

    #[test]
    fn retrigger_key_modes_restart_unison_group_in_place() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::KeyMode),
            KeyMode::LowRetrigger.index() as f32,
        ));
        enable_unison(&mut voices, UnisonMode::V2);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 8);
        assert!(voices[0].lanes().age(0) > 0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 0.5,
        });
        assert!(!voices[0].has_pending_note(0));
        assert!(voices.active_notes().iter().all(|note| note == 60));
        assert_eq!(voices[0].lanes().age(0), 0);
    }

    #[test]
    fn last_retrigger_unison_glides_without_a_pending_voice_steal() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::KeyMode),
            KeyMode::LastRetrigger.index() as f32,
        ));
        configure_glide(&mut voices, GlideMode::FixedTime);
        enable_unison(&mut voices, UnisonMode::V4);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });

        assert!(!voices[0].has_pending_note(0));
        assert!(voices.active_notes().iter().all(|note| note == 72));
        let start = gated_note_frequency(&mut voices, 72);
        assert!((start - noctum_core::tuning::midi_to_hz(60)).abs() < 0.1);
        process_frames(&mut voices, 1_000);
        let progressed = gated_note_frequency(&mut voices, 72);
        assert!(progressed > start);
        assert!(progressed < noctum_core::tuning::midi_to_hz(72));
    }

    #[test]
    fn unison_last_retrigger_legato_does_not_click_from_dsp_reset() {
        let sample_rate = 44_100.0;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);
        let mut patch = LayerPatch::default();
        patch.osc1.waveform = 3;
        patch.osc1.enabled = true;
        patch.osc1.note_reset = false;
        patch.osc1.shape_mod = 0.67;
        patch.osc1.frequency = 24.0;
        patch.osc2.enabled = false;
        patch.osc_mix = 0.0;
        patch.sub_osc_level = 0.9;
        patch.noise_level = 0.0;
        patch.filter.cutoff = 211.0;
        patch.filter.resonance = 0.26;
        patch.filter.key_track = 0.386;
        patch.filter.env_amount = 0.118;
        patch.filter.eg_attack = 0.0005;
        patch.filter.eg_decay = 2.0;
        patch.filter.eg_sustain = 0.575;
        patch.amplifier.eg_attack = 0.0005;
        patch.amplifier.eg_decay = 0.0005;
        patch.amplifier.eg_sustain = 1.0;
        patch.amplifier.env_amount = 1.0;
        patch.key_mode = KeyMode::LastRetrigger;
        patch.unison_enabled = true;
        patch.unison_mode = UnisonMode::V7;
        patch.unison_detune = 4.0;
        patch.glide_enabled = true;
        patch.glide_mode = GlideMode::FixedRateAuto;
        patch.osc1.glide = 0.9;
        patch.osc2.glide = 0.9;
        voices.apply_patch(&patch);

        voices.handle_control(ControlMessage::NoteOn {
            note: 36,
            velocity: 1.0,
        });

        let mut ctx = noctum_core::create_render_context!();
        let settle = (sample_rate * 0.05) as usize;
        let mut prev = 0.0f32;
        for _ in 0..settle {
            let (left, right) = voices.next(&mut ctx);
            prev = left + right;
        }

        let mut baseline_max_delta = 0.0f32;
        for _ in 0..128 {
            let (left, right) = voices.next(&mut ctx);
            let sample = left + right;
            baseline_max_delta = baseline_max_delta.max((sample - prev).abs());
            prev = sample;
        }

        voices.handle_control(ControlMessage::NoteOn {
            note: 43,
            velocity: 1.0,
        });

        let mut retrigger_max_delta = 0.0f32;
        for _ in 0..16 {
            let (left, right) = voices.next(&mut ctx);
            let sample = left + right;
            retrigger_max_delta = retrigger_max_delta.max((sample - prev).abs());
            prev = sample;
        }

        assert!(
            retrigger_max_delta < baseline_max_delta.max(0.02) * 3.0 + 0.05,
            "in-place unison retrigger must not invent a click from DSP reset, key-track snap, or velocity jump, \
             baseline_max_delta={baseline_max_delta} retrigger_max_delta={retrigger_max_delta}"
        );
    }

    #[test]
    fn legato_velocity_change_does_not_click_amp_gain() {
        let sample_rate = 44_100.0;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);
        let mut patch = LayerPatch::default();
        patch.osc1.waveform = 3;
        patch.osc1.enabled = true;
        patch.osc1.note_reset = false;
        patch.osc1.shape_mod = 0.67;
        patch.osc1.frequency = 24.0;
        patch.osc2.enabled = false;
        patch.osc_mix = 0.0;
        patch.sub_osc_level = 0.9;
        patch.filter.cutoff = 211.0;
        patch.filter.resonance = 0.26;
        patch.filter.key_track = 0.386;
        patch.filter.env_amount = 0.0;
        patch.amplifier.velocity = 0.441;
        patch.amplifier.eg_attack = 0.0005;
        patch.amplifier.eg_decay = 0.0005;
        patch.amplifier.eg_sustain = 1.0;
        patch.amplifier.env_amount = 1.0;
        patch.key_mode = KeyMode::LastRetrigger;
        patch.unison_enabled = true;
        patch.unison_mode = UnisonMode::V7;
        patch.unison_detune = 4.0;
        patch.glide_enabled = true;
        patch.glide_mode = GlideMode::FixedRateAuto;
        patch.osc1.glide = 0.9;
        voices.apply_patch(&patch);

        voices.handle_control(ControlMessage::NoteOn {
            note: 36,
            velocity: 1.0,
        });
        let mut ctx = noctum_core::create_render_context!();
        let settle = (sample_rate * 0.05) as usize;
        let mut prev = 0.0f32;
        for _ in 0..settle {
            let (left, right) = voices.next(&mut ctx);
            prev = left + right;
        }
        let mut baseline_max_delta = 0.0f32;
        for _ in 0..128 {
            let (left, right) = voices.next(&mut ctx);
            let sample = left + right;
            baseline_max_delta = baseline_max_delta.max((sample - prev).abs());
            prev = sample;
        }

        voices.handle_control(ControlMessage::NoteOn {
            note: 43,
            velocity: 0.7,
        });
        let mut retrigger_max_delta = 0.0f32;
        for _ in 0..256 {
            let (left, right) = voices.next(&mut ctx);
            let sample = left + right;
            retrigger_max_delta = retrigger_max_delta.max((sample - prev).abs());
            prev = sample;
        }

        assert!(
            retrigger_max_delta < baseline_max_delta.max(0.02) * 3.0 + 0.05,
            "legato velocity changes must ramp amp gain instead of clicking, \
             baseline_max_delta={baseline_max_delta} retrigger_max_delta={retrigger_max_delta}"
        );
    }

    #[cfg(any(feature = "wide-4", feature = "wide-8"))]
    #[test]
    fn repeated_unison_note_waits_for_click_safe_shutdown_and_keeps_detune() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonDetune),
            12.0,
        ));
        enable_unison(&mut voices, UnisonMode::V4);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 8);
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });

        for lane in 0..4 {
            assert!(voices[0].has_pending_note(lane));
        }

        process_frames(&mut voices, 256);
        for lane in 0..4 {
            assert!(!voices[0].has_pending_note(lane));
        }
        voices.update_oscillator_controls();
        let frequencies = voices[0]
            .source()
            .osc1_frequency_hz()
            .into_array::<{ VOICES_PER_BLOCK }>();
        let center = noctum_core::tuning::midi_to_hz(60);
        assert!(frequencies[0] < center);
        assert!(frequencies[3] > center);
    }

    #[test]
    fn high_and_last_priority_follow_the_documented_selection_rules() {
        for (mode, expected, fallback) in [(KeyMode::High, 67, 60), (KeyMode::Last, 55, 67)] {
            let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
            voices.handle_control(ControlMessage::edit_param(
                ParamId::Voice(VoiceParam::KeyMode),
                mode.index() as f32,
            ));
            enable_unison(&mut voices, UnisonMode::V2);
            for note in [60, 67, 55] {
                voices.handle_control(ControlMessage::NoteOn {
                    note,
                    velocity: 1.0,
                });
            }
            assert!(voices.active_notes().iter().all(|note| note == expected));
            voices.handle_control(ControlMessage::NoteOff { note: expected });
            assert!(voices.active_notes().iter().all(|note| note == fallback));
        }
    }

    #[cfg(any(feature = "wide-4", feature = "wide-8"))]
    #[test]
    fn live_detune_update_changes_pitch_without_retriggering() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        enable_unison(&mut voices, UnisonMode::V2);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 8);
        let age = voices[0].lanes().age(0);
        let before = voices[0]
            .source()
            .osc1_frequency_hz()
            .into_array::<{ VOICES_PER_BLOCK }>();
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonDetune),
            12.0,
        ));
        voices.update_oscillator_controls();
        let after = voices[0]
            .source()
            .osc1_frequency_hz()
            .into_array::<{ VOICES_PER_BLOCK }>();
        assert_eq!(voices[0].lanes().age(0), age);
        assert!(after[0] < before[0]);
        assert!(after[1] > before[1]);
    }

    #[test]
    fn chord_memory_transposes_voicing_and_omits_overflow() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        let chord = ChordMemory::from_notes([60, 64, 67]);
        voices.handle_control(ControlMessage::edit_unison_chord(chord));
        enable_unison(&mut voices, UnisonMode::Chord);
        voices.handle_control(ControlMessage::NoteOn {
            note: 62,
            velocity: 1.0,
        });
        let notes: heapless::Vec<u8, 16> = voices.active_notes().iter().collect();
        assert_eq!(notes.as_slice(), &[62, 66, 69]);

        voices.handle_control(ControlMessage::NoteOff { note: 62 });
        voices.handle_control(ControlMessage::NoteOn {
            note: 124,
            velocity: 1.0,
        });
        let notes: heapless::Vec<u8, 16> = voices.active_notes().iter().collect();
        assert_eq!(notes.as_slice(), &[124]);
    }

    #[test]
    fn unison_sustain_holds_group_until_pedal_release() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        enable_unison(&mut voices, UnisonMode::V4);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::SustainPedal { pressed: true });
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        assert_eq!(voices.active_notes().len(), 4);
        voices.handle_control(ControlMessage::SustainPedal { pressed: false });
        assert!(voices.active_notes().is_empty());
    }

    #[test]
    fn disabling_unison_revoices_all_physically_held_keys_polyphonically() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::KeyMode),
            KeyMode::Last.index() as f32,
        ));
        enable_unison(&mut voices, UnisonMode::V4);
        for note in [60, 64] {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        assert!(voices.active_notes().iter().all(|note| note == 64));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            0.0,
        ));
        let notes = voices.active_notes();
        assert_eq!(notes.len(), 2);
        assert!(notes.contains(&60));
        assert!(notes.contains(&64));
    }

    #[test]
    fn repeated_note_on_retriggers_existing_voice() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 0.7,
        });

        let active_notes = voices.active_notes();
        let mut notes = active_notes.iter();
        assert_eq!(notes.next(), Some(60));
        assert_eq!(
            notes.next(),
            None,
            "repeated note-on should not allocate duplicate voices for the same key"
        );
    }

    #[test]
    fn note_on_reuses_silent_voice_before_stealing_held_voice() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 62,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: 62 });
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });

        let held_notes = voices.active_notes();

        assert!(held_notes.contains(&60), "held note 60 was stolen");
        assert!(held_notes.contains(&64), "new note 64 was not allocated");
    }

    #[test]
    #[cfg(not(any(
        feature = "voice-block-3",
        feature = "voice-block-2",
        feature = "voice-block-1"
    )))]
    fn four_notes_are_rendered_as_distinct_simd_lanes() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        for note in [60, 64, 67, 72] {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        assert_eq!(voices.iter().len(), VOICE_PACKS);
        voices.update_oscillator_controls();
        let block = &voices[0];
        let gates = block.lanes().gates_array();
        assert_eq!(gates[..4], [true, true, true, true]);
        assert!(
            gates[4..].iter().all(|gate| !gate),
            "unused voices stay closed"
        );
        assert_eq!(block.lanes().notes_array()[..4], [60, 64, 67, 72]);

        for lane in 0..4 {
            let expected = noctum_core::tuning::midi_to_hz(block.lanes().notes_array()[lane]);
            let osc1_freq = block.source().osc1_frequency_hz().lane(lane);
            assert!(
                (osc1_freq - expected).abs() < 0.1,
                "lane {lane} should keep its own pitch, got {} expected {expected}",
                osc1_freq
            );
        }
    }

    #[test]
    fn pitch_bend_transposes_both_oscillators_by_two_semitones() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::PitchBend { value: 1.0 });

        render_once(&mut voices);

        let expected = noctum_core::tuning::midi_to_hz(62);
        let block = &voices[0];
        let osc1 = block.source().osc1_frequency_hz().lane(0);
        assert!(
            (osc1 - expected).abs() < 0.1,
            "osc 1 was {osc1}, expected {expected}"
        );
    }

    #[test]
    fn pitch_bend_remains_available_as_a_mod_matrix_source() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            slot: ModRoute::Free(0).slot(),
            route: ModMatrixSlot {
                enabled: true,
                source: ModSource::PitchBend,
                destination: ModDestination::Osc1Frequency,
                amount: 0.5,
            }
            .into(),
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::PitchBend { value: 1.0 });

        render_once(&mut voices);

        let block = &voices[0];
        let osc1 = block.source().osc1_frequency_hz().lane(0);
        let matrix_semitones = 0.5 * crate::instrument::units::MATRIX_OSC_FREQ_SEMITONES_AT_FULL;
        let expected_osc1 = noctum_core::tuning::midi_to_hz(60)
            * F32((2.0 + matrix_semitones) / 12.0).exp2().as_f32();
        assert!(
            (osc1 - expected_osc1).abs() < 0.1,
            "matrix-routed osc 1 was {osc1}, expected {expected_osc1}"
        );
    }

    #[test]
    fn physical_voices_use_the_rev2_pan_pattern() {
        let voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        for voice_index in 0..VOICE_COUNT {
            let VoiceLocation {
                block_index: block,
                lane,
            } = VoiceAllocator::<{ noctum_core::VOICE_PACKS }>::voice_location(voice_index);
            // The Rev2's own table at its 16 voices, the same rule elsewhere.
            let pan = if VOICE_COUNT == REV2_VOICE_PAN_POSITIONS.len() {
                REV2_VOICE_PAN_POSITIONS[voice_index]
            } else {
                noctum_core::voice::voice_pan_position(voice_index, VOICE_COUNT)
            };
            assert_eq!(voices[block].lanes().pan_positions_array()[lane], pan);
        }
    }

    #[test]
    #[cfg(any(feature = "voice-block-4", feature = "wide-4"))]
    fn pan_pattern_scales_with_configured_voice_count() {
        let four_voices = TestLayer::<1>::new(44_100.0);
        assert_eq!(
            four_voices[0].lanes().pan_positions_array(),
            [1.0, -1.0, 0.5, -0.5]
        );

        let eight_voices = TestLayer::<2>::new(44_100.0);
        assert_eq!(
            eight_voices[0].lanes().pan_positions_array(),
            [1.0, -1.0, 0.75, -0.75]
        );
        assert_eq!(
            eight_voices[1].lanes().pan_positions_array(),
            [0.5, -0.5, 0.25, -0.25]
        );
    }

    #[test]
    #[cfg(not(any(
        feature = "wide-4",
        feature = "voice-block-4",
        feature = "voice-block-3",
        feature = "voice-block-2",
        feature = "voice-block-1"
    )))]
    fn pan_pattern_scales_with_configured_voice_count() {
        let eight_voices = TestLayer::<1>::new(44_100.0);
        assert_eq!(
            eight_voices[0].lanes().pan_positions_array(),
            [1.0, -1.0, 0.75, -0.75, 0.5, -0.5, 0.25, -0.25]
        );

        let sixteen_voices = TestLayer::<2>::new(44_100.0);
        assert_eq!(
            sixteen_voices[0].lanes().pan_positions_array(),
            [1.0, -1.0, 0.875, -0.875, 0.75, -0.75, 0.625, -0.625]
        );
        assert_eq!(
            sixteen_voices[1].lanes().pan_positions_array(),
            [0.5, -0.5, 0.375, -0.375, 0.25, -0.25, 0.125, -0.125]
        );
    }

    #[test]
    fn lfo_key_sync_restarts_only_the_voice_that_starts_a_note() {
        if VOICES_PER_BLOCK < 2 {
            return;
        }
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
            25.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
            1.0,
        ));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 64);
        let first_voice_before = voices[0].lfos()[0].output().lane(0);
        assert!(
            first_voice_before.abs() > 0.01,
            "LFO should have advanced before the second note"
        );

        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });
        process_frames(&mut voices, 1);
        let outputs = voices[0].lfos()[0]
            .output()
            .into_array::<{ VOICES_PER_BLOCK }>();
        assert!(
            outputs[0].abs() > 0.01,
            "a later note must not restart the voice that is already playing, got {}",
            outputs[0]
        );
        let second_voice = usize::from(VOICES_PER_BLOCK > 1);
        assert!(
            outputs[second_voice].abs() < 1.0e-6,
            "the voice that starts a note must restart its key-synced LFO, got {}",
            outputs[second_voice]
        );
    }

    #[test]
    fn lfo_key_sync_phase_is_independent_for_voices_in_other_blocks() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
            25.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
            1.0,
        ));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 64);
        for note in 61..(61 + VOICES_PER_BLOCK as u8) {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        process_frames(&mut voices, 1);

        let first_block = voices[0].lfos()[0].output().lane(0);
        let second_block = voices[1].lfos()[0].output().lane(0);
        assert!(
            first_block.abs() > 0.01,
            "the first voice keeps its own LFO phase, got {first_block}"
        );
        assert!(
            second_block.abs() < 1.0e-6,
            "a voice in another block restarts from its own key press, got {second_block}"
        );
    }

    #[test]
    fn rebuilding_held_notes_does_not_reset_key_synced_lfos() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
            25.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
            1.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 64);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            1.0,
        ));
        process_frames(&mut voices, 1);

        assert!(
            voices[0].lfos()[0].output().lane(0).abs() > 0.01,
            "rebuilding voices without a key press must preserve LFO phase"
        );
    }

    #[test]
    fn steals_oldest_voice_when_polyphony_exhausted() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 200);
        for note in 61..60 + VOICE_COUNT as u8 {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        assert_eq!(voices.active_voice_count(), VOICE_COUNT);

        voices.handle_control(ControlMessage::NoteOn {
            note: 60 + VOICE_COUNT as u8,
            velocity: 1.0,
        });

        let held = voices.active_notes();
        assert!(
            !held.contains(&60),
            "oldest note 60 should be stolen when polyphony is full"
        );
        assert!(
            held.contains(&(60 + VOICE_COUNT as u8)),
            "the new note should be allocated"
        );
        assert_eq!(
            voices[0].active_note(0),
            Some(60 + VOICE_COUNT as u8),
            "stolen voice should reserve its lane for the new note"
        );
        assert_eq!(
            voices[0].lanes().note(0),
            60,
            "old DSP state should fade first"
        );
        assert!(voices[0].has_pending_note(0));
    }

    #[test]
    fn stolen_voice_starts_after_five_millisecond_shutdown() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        let steal_note = 60 + VOICES_PER_BLOCK as u8;
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 128);
        for note in 61..steal_note {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        voices.handle_control(ControlMessage::NoteOn {
            note: steal_note,
            velocity: 1.0,
        });
        assert!(voices[0].has_pending_note(0));
        assert_eq!(voices[0].lanes().note(0), 60);
        assert!(!voices[0].lanes().gate(0));

        process_frames(&mut voices, 221);
        assert!(voices[0].has_pending_note(0));
        assert_eq!(voices[0].lanes().note(0), 60);

        process_frames(&mut voices, 1);
        assert!(!voices[0].has_pending_note(0));
        assert_eq!(voices[0].lanes().note(0), steal_note);
        assert!(voices[0].lanes().gate(0));
    }

    #[test]
    fn note_off_cancels_a_pending_stolen_note() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        let steal_note = 60 + VOICES_PER_BLOCK as u8;
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        for note in 60..steal_note {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        process_frames(&mut voices, 128);

        voices.handle_control(ControlMessage::NoteOn {
            note: steal_note,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: steal_note });
        process_frames(&mut voices, 128);

        assert!(!voices.active_notes().contains(&steal_note));
        assert!(!voices[0].has_pending_note(0));
        assert_ne!(voices[0].lanes().note(0), steal_note);
    }

    #[test]
    fn sustain_holds_and_then_cancels_a_pending_stolen_note() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        let steal_note = 60 + VOICES_PER_BLOCK as u8;
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Attack),
            0.0005,
        ));
        for note in 60..steal_note {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        process_frames(&mut voices, 128);

        voices.handle_control(ControlMessage::SustainPedal { pressed: true });
        voices.handle_control(ControlMessage::NoteOn {
            note: steal_note,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: steal_note });
        assert!(voices.active_notes().contains(&steal_note));
        assert!(voices[0].has_pending_note(0));

        voices.handle_control(ControlMessage::SustainPedal { pressed: false });
        assert!(!voices.active_notes().contains(&steal_note));
        assert!(!voices[0].has_pending_note(0));
    }

    #[test]
    fn one_voice_pack_limits_polyphony_to_the_block_size() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        let steal_note = 60 + VOICES_PER_BLOCK as u8;
        for note in 60..=steal_note {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        let held = voices.active_notes();
        assert_eq!(voices.iter().len(), 1);
        assert_eq!(voices.active_voice_count(), VOICES_PER_BLOCK);
        assert_eq!(held.len(), VOICES_PER_BLOCK);
        assert!(!held.contains(&60), "oldest note should be stolen");
        assert!(held.contains(&steal_note), "new note should be allocated");
    }

    #[test]
    fn allocates_across_voice_blocks() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        let last_note = 60 + VOICES_PER_BLOCK as u8;
        for note in 60..=last_note {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        assert!(voices[0].lanes().gates_array().iter().all(|gate| *gate));
        assert!(voices[1].lanes().gates_array().iter().any(|gate| *gate));
        assert_eq!(find_gated_note(&voices, last_note), Some((1, 0)));
    }

    #[test]
    fn zero_velocity_note_on_is_note_off() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 0.0,
        });

        assert!(voices.active_notes().is_empty());
        assert_eq!(voices.active_voice_count(), 0);
    }

    #[test]
    fn all_notes_off_clears_active_voices() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        for note in [60, 64, 67] {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }

        voices.handle_control(ControlMessage::AllNotesOff);

        assert!(voices.active_notes().is_empty());
        assert_eq!(voices.active_voice_count(), 0);
    }

    #[test]
    fn standard_filter_control_changes_update_every_voice_block() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);

        voices.handle_control(ControlMessage::ControlChange {
            controller: MIDI_CC_FILTER_CUTOFF,
            value: 0.5,
        });
        voices.handle_control(ControlMessage::ControlChange {
            controller: MIDI_CC_FILTER_RESONANCE,
            value: 0.75,
        });

        let expected_cutoff = cutoff_raw_to_hz(64);
        for block in voices.iter() {
            assert!((block.filter().cutoff() - expected_cutoff).abs() < 0.001);
            assert_eq!(block.filter().resonance(), 0.75);
        }
    }

    #[test]
    fn partial_modulation_updates_activate_complete_routes() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(
            ModulationParam::Source(ModSource::Lfo1).message(LayerTarget::Edit, ModRoute::Free(0)),
        );
        voices.handle_control(
            ModulationParam::Destination(ModDestination::FilterCutoff)
                .message(LayerTarget::Edit, ModRoute::Free(0)),
        );
        voices.handle_control(
            ModulationParam::Amount(0.75).message(LayerTarget::Edit, ModRoute::Free(0)),
        );

        let slot = voices.modulation.test_matrix_slot(0);
        assert!(slot.enabled);
        assert_eq!(slot.source, ModSource::Lfo1);
        assert_eq!(slot.destination, ModDestination::FilterCutoff);
        assert_eq!(slot.amount, 0.75);
    }

    #[test]
    fn sustain_defers_note_off_until_pedal_release() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::SustainPedal { pressed: true });
        voices.handle_control(ControlMessage::NoteOff { note: 60 });

        assert!(voices.active_notes().contains(&60));
        assert!(!(0..VOICES_PER_BLOCK).any(|voice| voices.player.voices().is_held(voice)));
        assert!(voices.player.voices().is_sustained(0));

        voices.handle_control(ControlMessage::SustainPedal { pressed: false });

        assert!(!voices[0].lanes().gate(0));
        assert!(!voices.player.voices().is_sustained(0));
    }

    #[test]
    fn pedal_release_keeps_physically_held_notes_gated() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        voices.handle_control(ControlMessage::SustainPedal { pressed: true });
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });

        voices.handle_control(ControlMessage::SustainPedal { pressed: false });

        assert!(!voices.active_notes().contains(&60));
        assert!(voices.active_notes().contains(&64));
    }

    #[test]
    fn sustained_voice_is_stolen_before_held_voice() {
        let mut voices = TestLayer::<1>::new(44_100.0);
        let steal_note = 60 + VOICES_PER_BLOCK as u8;
        for note in 60..steal_note {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        voices.handle_control(ControlMessage::SustainPedal { pressed: true });
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        voices.handle_control(ControlMessage::NoteOn {
            note: steal_note,
            velocity: 1.0,
        });

        let active = voices.active_notes();
        assert_eq!(active.len(), VOICES_PER_BLOCK);
        assert!(!active.contains(&60));
        for note in 61..=steal_note {
            assert!(active.contains(&note));
        }
    }

    #[test]
    fn retrigger_preserves_physical_voice_pan_position() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Amp(AmpParam::PanSpread),
            1.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        let pan_before = voices[0].lanes().pan_positions_array()[0];
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 0.8,
        });

        assert_eq!(voices[0].lanes().pan_positions_array()[0], pan_before);
    }

    #[test]
    fn reuses_fully_silent_lane_after_release() {
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Amp, EnvParam::Release),
            0.0005,
        ));
        for note in 60..60 + VOICE_COUNT as u8 {
            voices.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        assert_eq!(voices.active_voice_count(), VOICE_COUNT);

        let released_location = find_gated_note(&voices, 61).unwrap();
        voices.handle_control(ControlMessage::NoteOff { note: 61 });
        process_frames(&mut voices, 512);
        assert!(voices[released_location.0].is_lane_silent(released_location.1));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60 + VOICE_COUNT as u8,
            velocity: 1.0,
        });

        assert_eq!(
            find_gated_note(&voices, 60 + VOICE_COUNT as u8),
            Some(released_location),
            "fully silent lane should be reused"
        );
        assert!(!voices.active_notes().contains(&61));
        assert!(voices.active_notes().contains(&(60 + VOICE_COUNT as u8)));
    }

    #[test]
    fn staccato_c3_to_c5_triggers_glide_in_fixed_rate_mode() {
        let mut voices = TestLayer::<4>::new(44_100.0);
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::GlideMode),
            GlideMode::FixedRate.index() as f32,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::GlideEnabled),
            1.0,
        ));

        // Press C3 (MIDI 48), then release it.
        voices.handle_control(ControlMessage::NoteOn {
            note: 48,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOff { note: 48 });
        process_frames(&mut voices, 512);

        // Press C5 (MIDI 72) — should glide from 48→72.
        voices.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });
        process_frames(&mut voices, 1);

        let (_block_idx, _lane) =
            find_gated_note(&voices, 72).expect("note 72 should be gated after C5 press");

        let freq_after_trigger = gated_note_frequency(&mut voices, 72);
        let freq_c3 = noctum_core::tuning::midi_to_hz(48u8);
        let freq_c5 = noctum_core::tuning::midi_to_hz(72u8);

        assert!(
            (freq_after_trigger - freq_c3).abs() / freq_c3 < 0.01,
            "immediately after C5 note-on, osc frequency {freq_after_trigger} should be near C3 ({freq_c3}), not C5 ({freq_c5})"
        );

        // Advance ~57 % through the 4.0 s, 24-semitone FixedRate glide.
        process_frames(&mut voices, 100_000);

        let freq_after_many = gated_note_frequency(&mut voices, 72);

        assert!(
            freq_after_many > freq_after_trigger,
            "after many samples, freq {freq_after_many} should be above initial {freq_after_trigger}"
        );
        assert!(
            freq_after_many < freq_c5,
            "freq {freq_after_many} should still be below C5 ({freq_c5})"
        );
    }

    #[test]
    fn arp_assign_plays_notes_in_press_order() {
        let sample_rate = 44_100.0f32;
        let bps = 120.0 / 60.0;
        let step = (sample_rate / (bps * 1.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Mode),
            noctum_core::arp::ArpMode::Assign.index() as f32,
        ));

        // Simulate pressing C, then E, then G quickly
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        // First step fires immediately
        process_frames(&mut voices, 1);
        let mut seen: heapless::Vec<u8, 6> = heapless::Vec::new();
        if let Some(n) = voices.active_notes().iter().next() {
            let _ = seen.push(n);
        }
        assert_eq!(seen.last().copied(), Some(60), "first immediate step");

        // Advance enough for step 2
        process_frames(&mut voices, step + 10);
        if let Some(n) = voices.active_notes().iter().next() {
            let _ = seen.push(n);
        }
        assert_eq!(seen.last().copied(), Some(64), "second step");

        // Advance for step 3
        process_frames(&mut voices, step + 10);
        if let Some(n) = voices.active_notes().iter().next() {
            let _ = seen.push(n);
        }
        assert_eq!(seen.last().copied(), Some(67), "third step");

        // Wrap back
        process_frames(&mut voices, step + 10);
        if let Some(n) = voices.active_notes().iter().next() {
            let _ = seen.push(n);
        }
        assert_eq!(seen.last().copied(), Some(60), "wrap back to C");
    }

    #[test]
    fn arp_cycles_through_notes_and_each_is_audible() {
        let sample_rate = 44_100.0f32;
        let bps = 120.0 / 60.0;
        let step = (sample_rate / (bps * 1.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        // Keep filter wide open for audibility
        let mut ctx = noctum_core::create_render_context!();
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));

        // Press three notes — first note triggers immediate step
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Mode),
            noctum_core::arp::ArpMode::Up.index() as f32,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        assert_eq!(voices.active_notes().len(), 0);

        // First step fires immediately
        process_frames(&mut voices, 1);
        assert_eq!(voices.active_notes().len(), 1);
        assert!(
            voices.active_notes().contains(&60),
            "first arp step should be 60"
        );

        // Render through the step and verify audio is non-silent
        let mut total_a = 0.0f32;
        for _ in 0..(step / 2) {
            let (l, r) = voices.next(&mut ctx);
            total_a += l.abs() + r.abs();
        }
        assert!(
            total_a > 0.01,
            "first arp note must produce audible output, got {total_a}"
        );

        // Advancing to step 2
        process_frames(&mut voices, step - step / 2);
        assert_eq!(voices.active_notes().len(), 1);
        assert!(
            voices.active_notes().contains(&64),
            "second arp step should be 64"
        );

        // Step 2 audio check
        let mut total_b = 0.0f32;
        for _ in 0..(step / 2) {
            let (l, r) = voices.next(&mut ctx);
            total_b += l.abs() + r.abs();
        }
        assert!(
            total_b > 0.01,
            "second arp note must produce audible output, got {total_b}"
        );

        // Wrap around after step 3
        process_frames(&mut voices, step + step - step / 2);
        assert!(
            voices.active_notes().contains(&60),
            "should have wrapped back to 60"
        );
    }

    #[test]
    fn arp_adding_notes_mid_cycle_eventually_plays_them() {
        let sample_rate = 44_100.0f32;
        let step = (sample_rate / (120.0 / 60.0 * 1.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Mode),
            noctum_core::arp::ArpMode::Assign.index() as f32,
        ));

        // Press C
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        process_frames(&mut voices, 1);
        assert!(voices.active_notes().contains(&60));

        // Run for half a step, then add E mid-cycle
        process_frames(&mut voices, step / 2);
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });

        // Advance past the first step trigger (C again, since step was at 0)
        process_frames(&mut voices, step / 2 + 10);
        // Now we should have stepped either to C or E depending on the rebuild timing
        let note = voices.active_notes().iter().next();
        assert!(note.is_some(), "arp should still have an active note");

        // Advance through several more steps — E must appear eventually
        let mut saw_e = false;
        for _ in 0..4 {
            process_frames(&mut voices, step + 10);
            if let Some(n) = voices.active_notes().iter().next()
                && n == 64
            {
                saw_e = true;
                break;
            }
        }
        assert!(
            saw_e,
            "E must appear within a few cycles after being added mid-cycle"
        );
    }

    #[test]
    fn arp_with_fast_clock_division_steps_quickly() {
        let sample_rate = 44_100.0f32;
        let bps = 120.0 / 60.0;
        // Sixteenth = 4 steps per quarter
        let step = (sample_rate / (bps * 4.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Mode),
            noctum_core::arp::ArpMode::Up.index() as f32,
        ));
        // ClockDivide is routed through Synth, not set_param; call directly
        voices.set_clock_division(noctum_core::tempo::ClockDivision::Sixteenth);

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        assert!(
            step < (sample_rate / (bps * 1.0)) as usize / 2,
            "sixteenth step {step} should be < half of quarter step {}",
            (sample_rate / (bps * 1.0)) as usize
        );

        process_frames(&mut voices, 1);
        assert!(voices.active_notes().contains(&60), "first step");
        process_frames(&mut voices, step + 10);
        assert!(
            voices.active_notes().contains(&64),
            "second step at sixteenth"
        );
        process_frames(&mut voices, step + 10);
        assert!(
            voices.active_notes().contains(&67),
            "third step at sixteenth"
        );
    }

    #[test]
    fn arp_note_off_removes_note_from_cycle() {
        let sample_rate = 44_100.0f32;
        let step = (sample_rate / (120.0 / 60.0 * 1.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Mode),
            noctum_core::arp::ArpMode::Up.index() as f32,
        ));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 64,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        // First step
        process_frames(&mut voices, 1);
        assert!(voices.active_notes().contains(&60));

        // Release middle note
        voices.handle_control(ControlMessage::NoteOff { note: 64 });

        // Advance through several cycles — 64 should never appear
        let mut saw_64 = false;
        for _ in 0..8 {
            process_frames(&mut voices, step + 10);
            if let Some(n) = voices.active_notes().iter().next() {
                saw_64 = saw_64 || n == 64;
            }
        }
        assert!(
            !saw_64,
            "released note 64 must not appear in any subsequent arp step"
        );
    }

    #[test]
    fn arp_with_hold_persists_after_key_release() {
        let sample_rate = 44_100.0f32;
        let step = (sample_rate / (120.0 / 60.0 * 1.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Hold),
            1.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Mode),
            noctum_core::arp::ArpMode::Up.index() as f32,
        ));

        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });
        process_frames(&mut voices, 1);

        // Release all keys — hold should keep them
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        voices.handle_control(ControlMessage::NoteOff { note: 67 });

        // Advance through a cycle — should still have notes
        process_frames(&mut voices, step + 10);
        assert!(
            !voices.active_notes().is_empty(),
            "hold should keep arp running after release"
        );
    }

    #[test]
    fn arp_enable_disable_preserves_held_notes_on_reenable() {
        let sample_rate = 44_100.0f32;
        let _step = (sample_rate / (120.0 / 60.0 * 1.0)) as usize;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(sample_rate);

        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Cutoff),
            MAX_CUTOFF_HZ,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Filter(FilterParam::Resonance),
            0.0,
        ));
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Env(EnvId::Filter, EnvParam::Amount),
            0.0,
        ));

        // Press notes while arp is ON — they go to arp held_notes, not direct allocation
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        voices.handle_control(ControlMessage::NoteOn {
            note: 67,
            velocity: 1.0,
        });

        // Disable arp — should clear internal state but pressed_keys remain
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            0.0,
        ));
        // Notes are still physically held and revoice polyphonically
        assert!(
            !voices.active_notes().is_empty(),
            "poly notes should play after arp disabled"
        );

        // Re-enable arp — pressed_keys are still held, should rebuild from them
        voices.handle_control(ControlMessage::edit_param(
            ParamId::Arp(ArpParam::Enabled),
            1.0,
        ));
        process_frames(&mut voices, 1);
        assert!(
            !voices.active_notes().is_empty(),
            "arp should restart with currently held keys"
        );
    }

    #[test]
    fn unison_glide_releases_every_ordered_note_sequence() {
        let patch = unison_glide_retrigger_patch();
        assert!(patch.unison_enabled && patch.glide_enabled);
        assert_eq!(patch.unison_mode, UnisonMode::V8);
        assert_eq!(patch.key_mode, KeyMode::HighRetrigger);

        let release_orders = [
            [48, 59, 72],
            [48, 72, 59],
            [59, 48, 72],
            [59, 72, 48],
            [72, 48, 59],
            [72, 59, 48],
        ];
        for frames_between_events in [0, 1, 32, 256] {
            for release_order in release_orders {
                let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
                voices.apply_patch(&patch);
                for note in [59, 48, 72] {
                    voices.handle_control(ControlMessage::NoteOn {
                        note,
                        velocity: 1.0,
                    });
                    process_frames(&mut voices, frames_between_events);
                }
                for note in release_order {
                    voices.handle_control(ControlMessage::NoteOff { note });
                    process_frames(&mut voices, frames_between_events);
                }

                assert!(
                    voices.active_notes().is_empty(),
                    "gate or pending note survived release order {release_order:?} with delay {frames_between_events}"
                );
            }
        }
    }

    #[test]
    fn patch_rebuild_cannot_resurrect_released_pending_notes() {
        let patch = unison_glide_retrigger_patch();
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);

        voices.handle_control(ControlMessage::NoteOn {
            note: 59,
            velocity: 1.0,
        });
        voices.apply_patch(&patch);
        voices.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });
        voices.apply_patch(&patch);
        voices.handle_control(ControlMessage::NoteOff { note: 72 });
        voices.handle_control(ControlMessage::NoteOff { note: 59 });
        for _ in 0..512 {
            process_frames(&mut voices, 1);
        }

        assert!(voices.active_notes().is_empty());
    }

    #[test]
    #[cfg(not(feature = "fast-math"))]
    fn last_retrigger_glides_in_place_without_pending_voices() {
        let mut patch = unison_glide_retrigger_patch();
        patch.key_mode = KeyMode::LastRetrigger;
        let mut voices = TestLayer::<{ noctum_core::VOICE_PACKS }>::new(48_000.0);
        voices.apply_patch(&patch);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        let before = voices[0].source().osc1_frequency_hz().lane(0);

        voices.handle_control(ControlMessage::NoteOn {
            note: 72,
            velocity: 1.0,
        });
        let start = voices[0].source().osc1_frequency_hz().lane(0);
        assert!(
            (start - before).abs() < 0.1,
            "glide should start from current pitch; before={before}, start={start}"
        );
        for voice in 0..8 {
            let (block, lane) = block_layout::voice_location(voice);
            assert!(!voices[block].has_pending_note(lane));
        }

        for _ in 0..32 {
            process_frames(&mut voices, 1);
        }
        let progressing = voices[0].source().osc1_frequency_hz().lane(0);
        assert!(progressing > start);
        assert!(progressing < before * 2.0);

        for _ in 0..48_000 {
            process_frames(&mut voices, 1);
        }
        let pre = voices[0].source().osc1_frequency_hz().lane(0);
        for _ in 0..1_000 {
            process_frames(&mut voices, 1);
        }
        let post = voices[0].source().osc1_frequency_hz().lane(0);
        assert!(
            (post - pre).abs() / pre < 1.0e-6,
            "frequency should be stable after glide completes; pre {pre}, post {post}"
        );
    }

    #[test]
    fn unison_glide_final_release_reaches_idle() {
        let patch = unison_glide_retrigger_patch();
        const SAMPLE_RATE: f32 = 1_000.0;
        let mut voices = TestLayer::<2>::new(SAMPLE_RATE);
        voices.apply_patch(&patch);
        voices.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        for _ in 0..SAMPLE_RATE as usize {
            process_frames(&mut voices, 1);
        }
        voices.handle_control(ControlMessage::NoteOff { note: 60 });
        assert!(voices.active_notes().is_empty());
        assert!(
            voices.active_voice_count() > 0,
            "release tail should still render"
        );

        let release_frames = ((patch.amplifier.eg_release + 1.0) * SAMPLE_RATE) as usize;
        for _ in 0..release_frames {
            process_frames(&mut voices, 1);
        }
        assert_eq!(
            voices.active_voice_count(),
            0,
            "release envelope never reached idle"
        );
    }

    #[test]
    #[cfg(any(feature = "wide-4", feature = "wide-8"))]
    fn unison_glide_matches_pressed_key_model_under_adversarial_ordering() {
        let base_patch = unison_glide_retrigger_patch();
        for key_mode in KeyMode::ALL {
            for glide_mode in GlideMode::ALL {
                let mut patch = base_patch.clone();
                patch.key_mode = key_mode;
                patch.glide_mode = glide_mode;
                let mut voices = TestLayer::<2>::new(48_000.0);
                voices.apply_patch(&patch);
                let mut pressed = heapless::Vec::<u8, 128>::new();
                let mut random = 0x6d2b_79f5_u32;

                for event in 0..4_096 {
                    random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let note = 48 + ((random >> 16) % 25) as u8;
                    if random & 1 == 0 {
                        if let Some(index) = pressed.iter().position(|held| *held == note) {
                            pressed.remove(index);
                        }
                        pressed.push(note).unwrap();
                        voices.handle_control(ControlMessage::NoteOn {
                            note,
                            velocity: 1.0,
                        });
                    } else {
                        if let Some(index) = pressed.iter().position(|held| *held == note) {
                            pressed.remove(index);
                        }
                        voices.handle_control(ControlMessage::NoteOff { note });
                    }
                    for _ in 0..((random >> 8) & 3) {
                        process_frames(&mut voices, 1);
                    }

                    let active = voices.active_notes();
                    if pressed.is_empty() {
                        assert!(
                            active.is_empty(),
                            "{key_mode:?}/{glide_mode:?} event {event}: unpressed note remained gated or pending"
                        );
                        continue;
                    }
                    let selected = match key_mode {
                        KeyMode::Low | KeyMode::LowRetrigger => *pressed.iter().min().unwrap(),
                        KeyMode::High | KeyMode::HighRetrigger => *pressed.iter().max().unwrap(),
                        KeyMode::Last | KeyMode::LastRetrigger => *pressed.last().unwrap(),
                    };
                    assert_eq!(
                        active.len(),
                        8,
                        "{key_mode:?}/{glide_mode:?} event {event}: incomplete unison group"
                    );
                    assert!(
                        active.iter().all(|note| note == selected),
                        "{key_mode:?}/{glide_mode:?} event {event}: selected {selected}, active {active:?}, pressed={pressed:?}"
                    );
                }

                voices.handle_control(ControlMessage::AllNotesOff);
                assert!(voices.active_notes().is_empty());
            }
        }
    }

    fn unison_glide_retrigger_patch() -> LayerPatch {
        let mut patch = LayerPatch::default();
        let _ = patch.name.push_str("UnisonGlideHR");
        patch.unison_enabled = true;
        patch.unison_mode = UnisonMode::V8;
        patch.key_mode = KeyMode::HighRetrigger;
        patch.glide_enabled = true;
        patch.glide_mode = GlideMode::FixedRate;
        patch.osc1.glide = 64.0 / 127.0;
        patch.osc2.glide = 64.0 / 127.0;
        patch.amplifier.eg_release = 21.415_247;
        patch
    }
}
