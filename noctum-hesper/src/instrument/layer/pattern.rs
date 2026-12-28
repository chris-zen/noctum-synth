//! The layer's patterns, which play on the same voices as the keys. Keys can
//! run and transpose them. The arpeggiator then waits for a pattern that runs free, and
//! takes the keys from one that needs them.

use noctum_core::{
    sequencer::{
        BankEdit, GateChange, KeyEvent, MAX_ROWS, PatternBank, PatternEvent, PatternPosition,
        RowMask,
    },
    voice::SequenceSlides,
};

use crate::instrument::layer::{LayerEngine, VoicePool};

impl<const PACKS: usize> LayerEngine<PACKS> {
    pub(super) fn apply_pattern_event(&mut self, pool: &mut VoicePool<PACKS>, event: PatternEvent) {
        self.end_pattern_notes(pool, event.note_off);
        if event.note_on != 0 {
            let notes: [_; MAX_ROWS] = core::array::from_fn(|lane| event.started(lane));
            let slides = SequenceSlides {
                lanes: event.slide,
                glide: self.glide_enabled,
            };
            self.player.play_sequence(pool, &notes, slides);
        }
        match event.gate {
            Some(GateChange::Open {
                pitch,
                velocity,
                slide,
            }) => {
                let velocity = f32::from(velocity) / 127.0;
                if slide {
                    let glide = self.glide_enabled;
                    self.player.slide_gate(pool, pitch, velocity, glide);
                } else {
                    self.player.open_gate(pool, pitch, velocity);
                }
            }
            Some(GateChange::Close) => self.player.close_gate(pool),
            None => {}
        }
    }

    /// Has the keys sound through the gate row, or as usual, and closes the gate
    /// if the pattern did. For everything that changes the pattern or the keys
    /// between two frames.
    pub(super) fn follow_gate(&mut self, pool: &mut VoicePool<PACKS>) {
        let gated = self.pattern.gates_keys();
        if !gated && !self.player.gates_keys() {
            return;
        }
        let arpeggiated = self.arp_takes_keys();
        if self.player.gates_keys() != gated {
            self.gate_keys(pool, gated);
            if !gated && !arpeggiated {
                self.player.replay_keys(pool);
            }
        }
        if gated {
            self.player.gate_arpeggio(arpeggiated);
            if !self.pattern.is_gate_open() {
                self.player.close_gate(pool);
            }
        }
    }

    /// Has the keys sound through the gate row, or as usual. That drops the keys
    /// which only the pedal held, so the pattern may have lost its last one.
    pub(super) fn gate_keys(&mut self, pool: &mut VoicePool<PACKS>, gated: bool) {
        self.player.gate_keys(pool, gated);
        if !gated && !self.holds_keys() && !self.arp_takes_keys() {
            let ended = self.pattern.set_keys_held(false);
            self.end_pattern_notes(pool, ended);
        }
    }

    pub(super) fn end_pattern_notes(&mut self, pool: &mut VoicePool<PACKS>, ended: RowMask) {
        self.end_changed_pattern_notes(pool, ended, self.sequence_active());
    }

    /// Ends notes after a change that may have stopped the pattern. If it was
    /// active, the player had the keys until now, so in unison one sounds until
    /// [`Self::update_routing_transition`] takes them away.
    pub(super) fn end_changed_pattern_notes(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        ended: RowMask,
        was_active: bool,
    ) {
        if ended != 0 {
            let lanes: [_; MAX_ROWS] = core::array::from_fn(|lane| ended & (1 << lane) != 0);
            let keys = was_active || !self.arp_takes_keys();
            self.player.stop_sequence(pool, &lanes, keys);
        }
    }

    /// Edits `bank`, the one the layer plays.
    pub(crate) fn edit_pattern(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        bank: &mut PatternBank,
        edit: BankEdit,
    ) {
        let was_active = self.sequence_active();
        let ended = self.pattern.edit(bank, edit);
        self.end_changed_pattern_notes(pool, ended, was_active);
        // After the pattern that plays was removed, the switch does it.
        if !self.is_pattern_switch_due() {
            self.follow_parameter_rows(pool, bank);
        }
        self.follow_gate(pool);
        self.update_routing_transition(pool, was_active);
    }

    /// Starts or stops telling the host about the keys, see
    /// [`Self::key_press`]. `bank` is the one the layer plays.
    pub(crate) fn record_pattern(
        &mut self,
        pool: &mut VoicePool<PACKS>,
        bank: &PatternBank,
        recording: bool,
    ) {
        let was_active = self.sequence_active();
        self.pattern.set_recording(bank, recording);
        self.follow_gate(pool);
        self.update_routing_transition(pool, was_active);
    }

    pub(crate) fn is_recording_pattern(&self) -> bool {
        self.pattern.is_recording()
    }

    /// What the host records of a key that is pressed now.
    pub(crate) fn key_press(&self, bank: &PatternBank, note: u8, velocity: f32) -> KeyEvent {
        KeyEvent::Press {
            note,
            velocity: libm::roundf(velocity * 127.0).clamp(1.0, 127.0) as u8,
            place: self.pattern.key_place(bank),
        }
    }

    pub(crate) fn key_release(&self, note: u8) -> KeyEvent {
        KeyEvent::Release {
            note,
            tick: self.pattern.tick(),
        }
    }

    /// Whether another pattern plays from the next frame on. The caller then
    /// calls [`Self::switch_pattern`] before it plans or renders that frame.
    #[inline(always)]
    pub(crate) fn is_pattern_switch_due(&self) -> bool {
        self.pattern.is_switch_due()
    }

    // Rare, so kept out of the per-sample code and its fast memory.
    #[inline(never)]
    pub(crate) fn switch_pattern(&mut self, pool: &mut VoicePool<PACKS>, bank: &PatternBank) {
        let was_active = self.sequence_active();
        let held = !self.arp.params().enabled && self.holds_keys();
        let ended = self.pattern.set_keys_held(held) | self.pattern.switch(bank);
        self.end_changed_pattern_notes(pool, ended, was_active);
        self.follow_parameter_rows(pool, bank);
        self.follow_gate(pool);
        self.update_routing_transition(pool, was_active);
    }

    /// Has the parameter rows of the pattern that plays move their parameters.
    fn follow_parameter_rows(&mut self, pool: &mut VoicePool<PACKS>, bank: &PatternBank) {
        if self
            .modulation
            .set_pattern(bank.get(self.pattern.playing()))
        {
            self.sync_lfo_engines(pool);
        }
    }

    /// Whether any key is held, sounding or not.
    pub(super) fn holds_keys(&self) -> bool {
        self.silent_keys != 0 || !self.player.keys().is_empty()
    }

    /// Lets keys run the pattern unless the arpeggiator is on, after that
    /// changed.
    pub(super) fn hand_keys_to_pattern_or_arp(&mut self, pool: &mut VoicePool<PACKS>) {
        let ended = if self.arp.params().enabled {
            self.pattern.give_up_keys()
        } else {
            self.pattern.set_keys_held(self.holds_keys())
        };
        self.end_pattern_notes(pool, ended);
        self.follow_gate(pool);
    }

    /// Whether a pattern that runs free plays.
    pub(super) fn sequence_active(&self) -> bool {
        self.pattern.is_running() && self.pattern.is_in_use() && self.pattern.runs_free()
    }

    pub(crate) fn transport_running(&self) -> bool {
        self.pattern.is_started()
    }

    /// See [`PatternPlayer::set_pulses_before_beat`](noctum_core::sequencer::PatternPlayer::set_pulses_before_beat).
    pub(crate) fn set_pulses_before_beat(&mut self, pulses: u8) {
        self.pattern.set_pulses_before_beat(pulses);
    }

    /// Has a pattern that was just started wait for the beat of the MIDI clock.
    pub(crate) fn start_pattern_on_beat(&mut self, pulses_to_skip: u8) {
        self.pattern.skip_midi_clock_ticks(pulses_to_skip);
    }

    pub(crate) fn pattern_position(&self) -> Option<PatternPosition> {
        self.pattern.is_running().then(|| self.pattern.position())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use noctum_core::{
        control::ModDestinationIndex,
        create_render_context,
        sequencer::{
            KeySettings, NoteStep, ParamSettings, ParamStep, ParamTarget, Pattern, PatternEdit,
            Percent, RowKind, RowSettings, RunMode, StepLength, Transpose,
        },
    };

    use crate::instrument::{
        ArpParam, ControlMessage, LayerPatch, LayerTarget, ModDestination, ModMatrixSlot,
        ModSource, ParamId, TransportCommand, VoiceParam, layer::TestLayerEngine,
        units::MATRIX_OSC_FREQ_SEMITONES_AT_FULL,
    };

    use super::*;

    /// At the default 120 bpm a sixteenth note lasts 100 frames.
    const SAMPLE_RATE: f32 = 800.0;
    const STEP: usize = 100;

    #[test]
    fn a_pattern_plays_its_rows_on_the_voices() {
        let mut layer = layer(&LayerPatch::default(), &[(60, &[0, 2]), (64, &[0])]);
        play(&mut layer, STEP);
        assert!(sounding(&layer).is_empty(), "stopped");
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, STEP / 2);
        assert_eq!(sounding(&layer), [60, 64]);
        play(&mut layer, STEP);
        assert!(sounding(&layer).is_empty());
        play(&mut layer, STEP);
        assert_eq!(sounding(&layer), [60]);
        transport(&mut layer, TransportCommand::Stop);
        assert!(sounding(&layer).is_empty());
        assert!(!layer.transport_running());
    }

    #[test]
    fn a_slide_keeps_the_voice() {
        let voices_around = |slide| {
            let mut pattern = pattern(&[(60, &[0, 1])]);
            pattern.rows[0].note_steps_mut()[1].pitch = 7;
            pattern.rows[0].note_steps_mut()[1].slide = slide;
            let mut layer = TestLayerEngine::new(SAMPLE_RATE);
            layer.apply_patch_with_pattern(&LayerPatch::default(), &pattern);
            transport(&mut layer, TransportCommand::Start);
            play(&mut layer, STEP - 1);
            let voices = layer.active_voice_mask();
            play(&mut layer, 4);
            assert_eq!(sounding(&layer), [67]);
            (voices, layer.active_voice_mask())
        };
        let (before, after) = voices_around(true);
        assert_eq!(before, after);
        let (before, after) = voices_around(false);
        assert_ne!(before, after, "a new note takes another voice");
    }

    #[test]
    fn keys_play_beside_the_pattern_and_the_arpeggiator_waits() {
        let mut patch = LayerPatch::default();
        patch.arp.enabled = true;
        let mut layer = layer(&patch, &[(60, &[1])]);
        transport(&mut layer, TransportCommand::Start);
        for note in [40, 45] {
            layer.handle_control(ControlMessage::NoteOn {
                note,
                velocity: 1.0,
            });
        }
        play(&mut layer, STEP + STEP / 2);
        assert_eq!(sounding(&layer), [40, 45, 60]);
        transport(&mut layer, TransportCommand::Stop);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer).len(), 1, "the arpeggiator has the keys");
    }

    #[test]
    fn a_new_program_leaves_no_note_behind_and_keeps_running() {
        let mut layer = layer(&LayerPatch::default(), &[]);
        let mut long = pattern(&[(60, &[0])]);
        long.rows[0].note_steps_mut()[0].length = StepLength::from_steps(8.0);
        layer.apply_patch_with_pattern(&LayerPatch::default(), &long);
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, 10);
        layer.apply_patch_with_pattern(&LayerPatch::default(), &pattern(&[(65, &[0])]));
        play(&mut layer, 10);
        assert_eq!(sounding(&layer), [65]);
        layer.handle_control(ControlMessage::AllNotesOff);
        play(&mut layer, 10);
        assert!(sounding(&layer).is_empty());
        assert!(!layer.transport_running());
    }

    #[test]
    fn a_parameter_row_moves_its_parameter_only_while_the_pattern_plays() {
        let mut layer = layer(&LayerPatch::default(), &[]);
        edit(
            &mut layer,
            insert_param(ModDestination::Osc1Frequency, 100.0),
        );
        edit(&mut layer, set_value(0, 80.0));
        assert_eq!(moved_pitch(&mut layer), 0.0);
        transport(&mut layer, TransportCommand::Start);
        assert_ne!(moved_pitch(&mut layer), 0.0);
        transport(&mut layer, TransportCommand::Stop);
        assert_eq!(moved_pitch(&mut layer), 0.0);
    }

    #[test]
    fn a_full_value_moves_a_pitch_by_half_semitones_and_the_amount_scales_it() {
        for (amount, semitones) in [(100.0, 7.0), (50.0, 3.5), (-100.0, -7.0)] {
            let mut layer = layer(&LayerPatch::default(), &[]);
            edit(
                &mut layer,
                insert_param(ModDestination::Osc1Frequency, amount),
            );
            // The 14th half semitone of a track of the Rev2.
            edit(&mut layer, set_value(0, 14.0 * 0.8));
            transport(&mut layer, TransportCommand::Start);
            let moved = moved_pitch(&mut layer);
            assert!((moved - semitones).abs() < 1.0e-5, "{moved}");
        }
    }

    #[test]
    fn the_first_parameter_rows_are_the_matrix_sources_of_the_gated_tracks() {
        let mut patch = LayerPatch::default();
        for (slot, source) in [ModSource::Seq1, ModSource::Seq2].into_iter().enumerate() {
            patch.mod_matrix.free_slots[slot] = ModMatrixSlot {
                enabled: true,
                source,
                destination: ModDestination::Osc1Frequency,
                amount: 0.5,
            };
        }
        let mut layer = layer(&patch, &[(60, &[0])]);
        transport(&mut layer, TransportCommand::Start);
        assert_eq!(moved_pitch(&mut layer), 0.0);
        // Its own amount and destination do not matter to the matrix.
        edit(&mut layer, insert_param(ModDestination::Off, 10.0));
        edit(&mut layer, set_value(0, 50.0));
        transport(&mut layer, TransportCommand::Start);
        let expected = 0.5 * 0.5 * MATRIX_OSC_FREQ_SEMITONES_AT_FULL;
        let moved = moved_pitch(&mut layer);
        assert!((moved - expected).abs() < 1.0e-5, "{moved}");
        // As the third parameter row it is Seq 3, which no slot has.
        edit(&mut layer, insert_param(ModDestination::Off, 10.0));
        edit(&mut layer, insert_param(ModDestination::Off, 10.0));
        assert_eq!(moved_pitch(&mut layer), 0.0);
        edit(&mut layer, PatternEdit::MoveRow { row: 2, to: 1 });
        let moved = moved_pitch(&mut layer);
        assert!((moved - expected).abs() < 1.0e-5, "{moved}");
        edit(&mut layer, PatternEdit::RemoveRow { row: 1 });
        assert_eq!(moved_pitch(&mut layer), 0.0);
    }

    #[test]
    fn a_destination_that_the_rev2_does_not_have_does_nothing() {
        let mut layer = layer(&LayerPatch::default(), &[]);
        let target = ParamTarget::Destination(ModDestinationIndex(200));
        let settings = RowSettings::for_param(ParamSettings {
            target,
            ..ParamSettings::default()
        });
        edit(&mut layer, PatternEdit::InsertRow { row: 0, settings });
        edit(&mut layer, set_value(0, 50.0));
        transport(&mut layer, TransportCommand::Start);
        assert_eq!(moved_pitch(&mut layer), 0.0);
    }

    #[test]
    fn a_parameter_row_opens_an_lfo_that_is_closed() {
        let mut patch = LayerPatch::default();
        patch.lfos[0].depth = 0.0;
        patch.lfos[0].rate_hz = 5.0;
        patch.lfos[0].destination = ModDestination::Osc1Frequency;
        let mut layer = layer(&patch, &[]);
        transport(&mut layer, TransportCommand::Start);
        layer.handle_control(ControlMessage::NoteOn {
            note: 60,
            velocity: 1.0,
        });
        play(&mut layer, 40);
        assert_eq!(moved_pitch(&mut layer), 0.0);
        edit(&mut layer, insert_param(ModDestination::Lfo1Amount, 100.0));
        edit(&mut layer, set_value(0, 100.0));
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, 40);
        assert_ne!(moved_pitch(&mut layer), 0.0);
    }

    #[test]
    fn the_position_follows_the_transport() {
        let mut layer = layer(&LayerPatch::default(), &[(60, &[0])]);
        assert_eq!(layer.pattern_position(), None);
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, 2 * STEP + 1);
        assert_eq!(layer.pattern_position().unwrap().steps[0], Some(2));
    }

    #[test]
    fn keys_that_transpose_do_not_sound() {
        let mut layer = with_keys(RunMode::Free, Transpose::On);
        press(&mut layer, 48);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [48], "stopped, a key is a key");
        release(&mut layer, 48);
        transport(&mut layer, TransportCommand::Start);
        press(&mut layer, 67);
        play(&mut layer, 10);
        assert_eq!(sounding(&layer), [67], "the note 60 of the row, a fifth up");
        release(&mut layer, 67);
        play(&mut layer, STEP);
        assert_eq!(sounding(&layer), [69]);
    }

    #[test]
    fn a_silent_key_never_sounds_even_when_others_go() {
        let patch = LayerPatch {
            unison_enabled: true,
            ..LayerPatch::default()
        };
        let mut layer = TestLayerEngine::new(SAMPLE_RATE);
        let mut pattern = pattern(&[(60, &[])]);
        pattern.keys.transpose = Transpose::On;
        layer.apply_patch_with_pattern(&patch, &pattern);
        press(&mut layer, 40);
        transport(&mut layer, TransportCommand::Start);
        press(&mut layer, 45);
        transport(&mut layer, TransportCommand::Stop);
        release(&mut layer, 40);
        play(&mut layer, 1);
        assert!(sounding(&layer).is_empty());
        release(&mut layer, 45);
        assert!(!layer.holds_keys());
    }

    #[test]
    fn a_key_pressed_again_without_a_release_ends_when_it_turned_silent() {
        let mut layer = with_keys(RunMode::Free, Transpose::Off);
        transport(&mut layer, TransportCommand::Start);
        press(&mut layer, 40);
        edit(
            &mut layer,
            PatternEdit::SetKeys(KeySettings {
                run: RunMode::Free,
                transpose: Transpose::On,
            }),
        );
        press(&mut layer, 40);
        release(&mut layer, 40);
        transport(&mut layer, TransportCommand::Stop);
        play(&mut layer, 1);
        assert!(sounding(&layer).is_empty());
        assert!(!layer.holds_keys());
    }

    #[test]
    fn key_start_plays_from_the_first_key_to_the_last() {
        let mut layer = with_keys(RunMode::KeyStart { rewind: false }, Transpose::Off);
        press(&mut layer, 40);
        press(&mut layer, 43);
        play(&mut layer, 10);
        assert_eq!(sounding(&layer), [40, 43, 60]);
        release(&mut layer, 40);
        play(&mut layer, STEP);
        assert_eq!(sounding(&layer), [43, 62]);
        release(&mut layer, 43);
        play(&mut layer, 1);
        assert!(sounding(&layer).is_empty());
        assert_eq!(layer.pattern_position(), None);
    }

    #[test]
    fn a_program_with_key_start_plays_while_a_key_is_held() {
        let mut layer = layer(&LayerPatch::default(), &[]);
        press(&mut layer, 40);
        let mut pattern = melody();
        pattern.keys.run = RunMode::KeyStart { rewind: true };
        layer.apply_patch_with_pattern(&LayerPatch::default(), &pattern);
        play(&mut layer, 10);
        assert!(sounding(&layer).contains(&60));
        layer.handle_control(ControlMessage::AllNotesOff);
        play(&mut layer, 10);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn the_arpeggiator_takes_the_keys_from_a_pattern_that_needs_them() {
        let mut layer = with_keys(RunMode::KeyStart { rewind: true }, Transpose::On);
        press(&mut layer, 48);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [48], "60 an octave down");
        layer.handle_control(set_arpeggiator(1.0));
        assert_eq!(layer.pattern_position(), None);
        release(&mut layer, 48);
        press(&mut layer, 72);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [72]);
        layer.handle_control(set_arpeggiator(0.0));
        release(&mut layer, 72);
        press(&mut layer, 72);
        play(&mut layer, 1);
        assert!(layer.pattern_position().is_some());
    }

    #[test]
    fn each_note_of_the_arpeggiator_plays_a_step_with_key_step() {
        let mut layer = with_keys(RunMode::KeyStep, Transpose::Off);
        layer.handle_control(set_arpeggiator(1.0));
        press(&mut layer, 40);
        press(&mut layer, 45);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [40, 60]);
        play(&mut layer, 4 * STEP);
        assert_eq!(sounding(&layer), [45, 62]);
        release(&mut layer, 40);
        release(&mut layer, 45);
        play(&mut layer, 4 * STEP);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn a_pattern_note_that_ends_leaves_the_keys_to_the_arpeggiator() {
        let mut layer = with_keys(RunMode::KeyStep, Transpose::Off);
        layer.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            1.0,
        ));
        press(&mut layer, 40);
        layer.handle_control(set_arpeggiator(1.0));
        play(&mut layer, 6 * STEP);
        release(&mut layer, 40);
        play(&mut layer, 4 * STEP);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn the_gate_row_plays_the_notes_of_the_arpeggiator_with_key_step() {
        for unison_enabled in [false, true] {
            let mut layer = gated(RunMode::KeyStep, |steps| {
                steps[1].on = false;
                steps[2].pitch = 12;
            });
            layer.handle_control(ControlMessage::edit_param(
                ParamId::Voice(VoiceParam::UnisonEnabled),
                f32::from(unison_enabled),
            ));
            layer.handle_control(set_arpeggiator(1.0));
            press(&mut layer, 40);
            press(&mut layer, 45);
            let mut played = Vec::new();
            for _ in 0..4 {
                play(&mut layer, 1);
                played.push(sounding(&layer));
                play(&mut layer, 4 * STEP - 1);
            }
            assert_eq!(
                played,
                [[40].to_vec(), Vec::new(), [52].to_vec(), [45].to_vec()]
            );
            release(&mut layer, 40);
            release(&mut layer, 45);
            play(&mut layer, 1);
            assert!(sounding(&layer).is_empty());
        }
    }

    #[test]
    fn a_gate_row_plays_the_held_keys_together() {
        let mut layer = gated(RunMode::KeyStart { rewind: false }, |steps| {
            steps[1].on = false;
            steps[2].pitch = -5;
            steps[2].length = StepLength::from_steps(0.5);
        });
        press(&mut layer, 60);
        press(&mut layer, 64);
        assert!(sounding(&layer).is_empty(), "they wait for the first step");
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [60, 64]);
        press(&mut layer, 67);
        assert_eq!(sounding(&layer), [60, 64, 67], "the gate is open");
        play(&mut layer, STEP);
        assert!(sounding(&layer).is_empty());
        press(&mut layer, 72);
        assert!(sounding(&layer).is_empty(), "the gate is closed");
        play(&mut layer, STEP);
        assert_eq!(sounding(&layer), [55, 59, 62, 67]);
        release(&mut layer, 64);
        assert_eq!(sounding(&layer), [55, 62, 67]);
        play(&mut layer, STEP / 2);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn every_key_starts_a_gated_pattern_again_if_it_rewinds() {
        let mut layer = gated(RunMode::KeyStart { rewind: true }, |steps| {
            steps[0].pitch = 12;
        });
        press(&mut layer, 60);
        play(&mut layer, STEP + STEP / 2);
        assert_eq!(sounding(&layer), [60]);
        press(&mut layer, 64);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [72, 76]);
    }

    #[test]
    fn with_key_step_the_gate_stays_open_until_the_next_key_or_none() {
        let mut layer = gated(RunMode::KeyStep, |steps| steps[2].on = false);
        press(&mut layer, 60);
        play(&mut layer, 20 * STEP);
        assert_eq!(sounding(&layer), [60]);
        press(&mut layer, 64);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [60, 64]);
        press(&mut layer, 67);
        play(&mut layer, 1);
        assert!(sounding(&layer).is_empty(), "the step is off");
        press(&mut layer, 69);
        release(&mut layer, 69);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [60, 64, 67]);
        for note in [60, 64, 67] {
            release(&mut layer, note);
        }
        assert!(sounding(&layer).is_empty());
        assert!(!layer.pattern.is_gate_open());
    }

    #[test]
    fn the_pedal_holds_keys_for_the_gate_but_no_step() {
        let pedal = |layer: &mut TestLayerEngine, pressed| {
            layer.handle_control(ControlMessage::SustainPedal { pressed });
        };
        for unison_enabled in [false, true] {
            let mut layer = gated(RunMode::KeyStart { rewind: false }, |steps| {
                for step in steps {
                    step.length = StepLength::from_steps(0.5);
                }
            });
            layer.handle_control(ControlMessage::edit_param(
                ParamId::Voice(VoiceParam::UnisonEnabled),
                f32::from(unison_enabled),
            ));
            pedal(&mut layer, true);
            press(&mut layer, 60);
            release(&mut layer, 60);
            play(&mut layer, 1);
            assert_eq!(sounding(&layer), [60]);
            play(&mut layer, STEP / 2);
            assert!(sounding(&layer).is_empty());
            play(&mut layer, STEP / 2);
            assert_eq!(sounding(&layer), [60]);
            pedal(&mut layer, false);
            assert!(sounding(&layer).is_empty());
            assert_eq!(layer.pattern_position(), None);
        }
    }

    #[test]
    fn a_pattern_stops_when_it_loses_the_keys_that_only_the_pedal_held() {
        type Change = fn(&mut TestLayerEngine);
        let changes: [Change; 4] = [
            |layer| edit(layer, PatternEdit::RemoveRow { row: 1 }),
            |layer| {
                let pattern = pattern_that_keys_run();
                layer.apply_patch_with_pattern(&LayerPatch::default(), &pattern);
            },
            |layer| {
                layer.edit_patterns(BankEdit::Select {
                    pattern: 1,
                    now: true,
                });
            },
            |layer| {
                layer.record_patterns(true);
                play(layer, 1);
                layer.record_patterns(false);
            },
        ];
        for (index, change) in changes.into_iter().enumerate() {
            let mut gated = pattern_that_keys_run();
            gated.apply(PatternEdit::InsertRow {
                row: 1,
                settings: RowSettings {
                    kind: RowKind::Gate,
                    ..RowSettings::default()
                },
            });
            let patterns = [gated, pattern_that_keys_run()];
            let mut layer = TestLayerEngine::new(SAMPLE_RATE);
            layer.apply_patch_with_patterns(
                &LayerPatch::default(),
                PatternBank::from_patterns(patterns, 0),
            );
            layer.handle_control(ControlMessage::SustainPedal { pressed: true });
            press(&mut layer, 48);
            play(&mut layer, 10);
            release(&mut layer, 48);
            play(&mut layer, 1);
            assert!(layer.pattern_position().is_some(), "{index}");
            change(&mut layer);
            play(&mut layer, 2);
            assert_eq!(layer.pattern_position(), None, "{index}");
            assert!(sounding(&layer).is_empty(), "{index}");
        }
    }

    #[test]
    fn the_gate_row_counts_after_all_notes_off() {
        let mut layer = gated(RunMode::KeyStep, |steps| {
            steps.fill(NoteStep::default());
        });
        layer.handle_control(set_arpeggiator(1.0));
        for _ in 0..2 {
            press(&mut layer, 48);
            play(&mut layer, STEP / 2);
            assert!(sounding(&layer).is_empty(), "the steps are off");
            layer.handle_control(ControlMessage::AllNotesOff);
            layer.clear_note_state();
        }
    }

    #[test]
    fn keys_sound_as_usual_while_the_gate_row_is_muted_or_stopped() {
        let mut layer = gated(RunMode::Free, |steps| steps[0].on = false);
        press(&mut layer, 60);
        assert_eq!(sounding(&layer), [60], "stopped");
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, 1);
        assert!(sounding(&layer).is_empty());
        let muted = |muted| PatternEdit::SetRow {
            row: 0,
            settings: RowSettings {
                kind: RowKind::Gate,
                muted,
                ..RowSettings::default()
            },
        };
        edit(&mut layer, muted(true));
        assert_eq!(sounding(&layer), [60]);
        edit(&mut layer, muted(false));
        assert!(sounding(&layer).is_empty());
        play(&mut layer, STEP);
        assert_eq!(sounding(&layer), [60]);
        transport(&mut layer, TransportCommand::Stop);
        assert_eq!(sounding(&layer), [60]);
        release(&mut layer, 60);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn keys_that_transpose_sound_through_the_gate() {
        let mut layer = with_keys(RunMode::KeyStart { rewind: true }, Transpose::On);
        edit(&mut layer, insert_gate());
        edit(&mut layer, set_on(0));
        press(&mut layer, 67);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [67, 67]);
        release(&mut layer, 67);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn a_slide_of_the_gate_moves_the_notes_on_their_voices() {
        for unison_enabled in [false, true] {
            let patch = LayerPatch {
                unison_enabled,
                ..LayerPatch::default()
            };
            let mut pattern = Pattern::default();
            pattern.apply(insert_gate());
            pattern.keys.run = RunMode::KeyStart { rewind: false };
            for step in [0, 1] {
                pattern.apply(set_on(step));
            }
            pattern.rows[0].note_steps_mut()[1].slide = true;
            pattern.rows[0].note_steps_mut()[1].pitch = 4;
            let mut layer = TestLayerEngine::new(SAMPLE_RATE);
            layer.apply_patch_with_pattern(&patch, &pattern);
            press(&mut layer, 60);
            if !unison_enabled {
                press(&mut layer, 64);
            }
            play(&mut layer, STEP - 1);
            let voices = layer.active_voice_mask();
            play(&mut layer, 3);
            assert_eq!(layer.active_voice_mask(), voices);
            let expected: &[u8] = if unison_enabled { &[64] } else { &[64, 68] };
            assert_eq!(sounding(&layer), expected);
        }
    }

    #[test]
    fn the_gate_gives_the_stack_to_the_key_that_the_key_mode_selects() {
        let mut layer = gated(RunMode::KeyStart { rewind: false }, |_| {});
        layer.handle_control(ControlMessage::edit_param(
            ParamId::Voice(VoiceParam::UnisonEnabled),
            1.0,
        ));
        press(&mut layer, 60);
        press(&mut layer, 55);
        play(&mut layer, 1);
        assert_eq!(sounding(&layer), [55]);
        release(&mut layer, 55);
        assert_eq!(sounding(&layer), [60]);
    }

    #[test]
    fn switching_unison_keeps_the_notes_of_the_pattern() {
        for gate_is_open in [false, true] {
            let mut layer = gated(RunMode::Free, |steps| steps[0].on = gate_is_open);
            edit(
                &mut layer,
                PatternEdit::InsertRow {
                    row: 1,
                    settings: settings(60),
                },
            );
            let value = NoteStep {
                length: StepLength::from_steps(8.0),
                ..step_on()
            };
            edit(
                &mut layer,
                PatternEdit::SetNoteStep {
                    row: 1,
                    step: 0,
                    value,
                },
            );
            press(&mut layer, 40);
            transport(&mut layer, TransportCommand::Start);
            let both = if gate_is_open {
                [40, 60].to_vec()
            } else {
                [60].to_vec()
            };
            // The stack prefers a key that sounds.
            let stack = if gate_is_open { [40] } else { [60] };
            for (unison, expected) in [(0.0, &both[..]), (1.0, &stack), (0.0, &both)] {
                layer.handle_control(ControlMessage::edit_param(
                    ParamId::Voice(VoiceParam::UnisonEnabled),
                    unison,
                ));
                play(&mut layer, 10);
                assert_eq!(sounding(&layer), expected, "open: {gate_is_open}, {unison}");
            }
        }
    }

    #[test]
    fn switching_unison_keeps_the_gated_note_of_the_arpeggiator() {
        let mut layer = gated(RunMode::KeyStep, |_| {});
        layer.handle_control(set_arpeggiator(1.0));
        press(&mut layer, 40);
        for unison in [0.0, 1.0, 0.0] {
            layer.handle_control(ControlMessage::edit_param(
                ParamId::Voice(VoiceParam::UnisonEnabled),
                unison,
            ));
            play(&mut layer, 10);
            assert_eq!(sounding(&layer), [40]);
        }
    }

    #[test]
    fn a_recording_lets_keys_sound_past_the_gate() {
        let mut layer = gated(RunMode::Free, |steps| steps[0].on = false);
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, 1);
        press(&mut layer, 60);
        assert!(sounding(&layer).is_empty());
        layer.record_patterns(true);
        assert_eq!(sounding(&layer), [60]);
        layer.record_patterns(false);
        assert!(sounding(&layer).is_empty());
    }

    #[test]
    fn another_pattern_moves_its_own_parameters() {
        let first = {
            let mut pattern = Pattern::default();
            pattern.apply(insert_param(ModDestination::Osc1Frequency, 100.0));
            pattern.apply(set_value(0, 50.0));
            pattern
        };
        let mut second = Pattern::default();
        second.apply(insert_param(ModDestination::Osc1Frequency, 10.0));
        second.apply(set_value(0, 50.0));
        let mut layer = TestLayerEngine::new(SAMPLE_RATE);
        let bank = PatternBank::from_patterns([first, second], 0);
        layer.apply_patch_with_patterns(&LayerPatch::default(), bank);
        transport(&mut layer, TransportCommand::Start);
        let far = moved_pitch(&mut layer);
        let select = |now| BankEdit::Select { pattern: 1, now };
        layer.edit_patterns(select(false));
        assert_eq!(moved_pitch(&mut layer), far, "it waits");
        play(&mut layer, 16 * STEP - 2);
        assert!((moved_pitch(&mut layer) - far / 10.0).abs() < 1.0e-4);
        layer.edit_patterns(BankEdit::Remove { pattern: 1 });
        assert_eq!(moved_pitch(&mut layer), far);
    }

    #[test]
    fn an_empty_pattern_is_silence_while_another_has_rows() {
        let mut layer = TestLayerEngine::new(SAMPLE_RATE);
        let bank = PatternBank::from_patterns([melody(), Pattern::default()], 1);
        layer.apply_patch_with_patterns(&LayerPatch::default(), bank);
        transport(&mut layer, TransportCommand::Start);
        play(&mut layer, 10);
        assert!(sounding(&layer).is_empty());
    }

    /// A layer whose pattern has only a gate row, with its steps on at the full
    /// velocity and then changed.
    fn gated(run: RunMode, change: impl Fn(&mut [NoteStep])) -> TestLayerEngine {
        let mut pattern = Pattern::default();
        pattern.apply(insert_gate());
        pattern.keys.run = run;
        let steps = pattern.rows[0].note_steps_mut();
        steps.fill(NoteStep {
            velocity: 127,
            ..step_on()
        });
        change(steps);
        let mut layer = TestLayerEngine::new(SAMPLE_RATE);
        layer.apply_patch_with_pattern(&LayerPatch::default(), &pattern);
        layer
    }

    fn insert_gate() -> PatternEdit {
        PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings {
                kind: RowKind::Gate,
                ..RowSettings::default()
            },
        }
    }

    /// A layer that plays [`melody`], stopped.
    fn with_keys(run: RunMode, transpose: Transpose) -> TestLayerEngine {
        let mut pattern = melody();
        pattern.keys = KeySettings { run, transpose };
        let mut layer = TestLayerEngine::new(SAMPLE_RATE);
        layer.apply_patch_with_pattern(&LayerPatch::default(), &pattern);
        layer
    }

    fn pattern_that_keys_run() -> Pattern {
        let mut pattern = melody();
        pattern.keys.run = RunMode::KeyStart { rewind: true };
        pattern
    }

    /// Whole tones up from 60.
    fn melody() -> Pattern {
        let mut pattern = pattern(&[(60, &[0, 1, 2, 3])]);
        for (step, value) in pattern.rows[0].note_steps_mut()[..4].iter_mut().enumerate() {
            value.pitch = 2 * step as i8;
        }
        pattern
    }

    fn set_arpeggiator(value: f32) -> ControlMessage {
        ControlMessage::edit_param(ParamId::Arp(ArpParam::Enabled), value)
    }

    fn press(layer: &mut TestLayerEngine, note: u8) {
        layer.handle_control(ControlMessage::NoteOn {
            note,
            velocity: 1.0,
        });
    }

    fn release(layer: &mut TestLayerEngine, note: u8) {
        layer.handle_control(ControlMessage::NoteOff { note });
    }

    fn layer(patch: &LayerPatch, rows: &[(u8, &[u8])]) -> TestLayerEngine {
        let mut layer = TestLayerEngine::new(SAMPLE_RATE);
        layer.apply_patch_with_pattern(patch, &pattern(rows));
        layer
    }

    fn pattern(rows: &[(u8, &[u8])]) -> Pattern {
        let mut pattern = Pattern::default();
        for (index, (note, steps)) in rows.iter().enumerate() {
            let row = index as u8;
            pattern.apply(PatternEdit::InsertRow {
                row,
                settings: settings(*note),
            });
            for &step in *steps {
                pattern.apply(PatternEdit::SetNoteStep {
                    row,
                    step,
                    value: step_on(),
                });
            }
        }
        pattern
    }

    fn insert_param(destination: ModDestination, amount: f32) -> PatternEdit {
        PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::for_param(ParamSettings {
                target: ParamTarget::Destination(destination.into()),
                amount: Percent::from_percent(amount),
                ..ParamSettings::default()
            }),
        }
    }

    fn set_value(step: u8, percent: f32) -> PatternEdit {
        PatternEdit::SetParamStep {
            row: 0,
            step,
            value: ParamStep {
                on: true,
                value: Percent::from_percent(percent),
                ..ParamStep::default()
            },
        }
    }

    /// Semitones by which modulation moves oscillator 1 after a frame.
    fn moved_pitch(layer: &mut TestLayerEngine) -> f32 {
        play(layer, 1);
        layer.osc1_pitch_modulation()
    }

    fn settings(note: u8) -> RowSettings {
        RowSettings::for_note(note)
    }

    fn set_on(step: u8) -> PatternEdit {
        PatternEdit::SetNoteStep {
            row: 0,
            step,
            value: step_on(),
        }
    }

    fn step_on() -> NoteStep {
        NoteStep {
            on: true,
            ..NoteStep::default()
        }
    }

    fn edit(layer: &mut TestLayerEngine, edit: PatternEdit) {
        layer.edit_pattern(edit);
    }

    fn transport(layer: &mut TestLayerEngine, command: TransportCommand) {
        layer.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command,
        });
    }

    fn play(layer: &mut TestLayerEngine, frames: usize) {
        let mut context = create_render_context!();
        for _ in 0..frames {
            layer.next(&mut context);
        }
    }

    fn sounding(layer: &TestLayerEngine) -> Vec<u8> {
        let mut notes: Vec<_> = layer.active_notes().iter().collect();
        notes.sort_unstable();
        notes
    }
}
