//! The patterns, which hit the drums and move their parameters.
//!
//! What a pattern moves lies over the kit: the voices and the effects have the kit with it, and the kit
//! itself stays as it is.

use core::borrow::BorrowMut;

use noctum_core::{
    control::TransportCommand,
    sequencer::{
        BankEdit, KeyEvent, MAX_ROWS, ParamTarget, Pattern, PatternBank, PatternEdit, PatternEvent,
        PatternPosition, RowKind,
    },
};

use crate::{
    Synth,
    kit::VOICES,
    laws::coupling_springs,
    param::{ParamId, pattern_target},
    program::{FIRST_ROW_NOTE, free_from_keys, voice_of_row},
};

/// Played drums that wait for the host to record them.
pub(super) const RECORDED_KEYS: usize = 32;

/// The parameter rows of the pattern that plays.
pub(super) type PatternRoutes = heapless::Vec<PatternRoute, MAX_ROWS>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PatternRoute {
    /// Its place in the pattern.
    row: u8,
    target: ParamId,
    /// How far a full value moves the parameter.
    amount: f32,
}

fn routes_of(pattern: Option<&Pattern>) -> PatternRoutes {
    let rows = pattern.map_or(&[][..], |pattern| &pattern.rows);
    let routes = rows.iter().enumerate().filter_map(|(row, settings)| {
        let settings = settings.settings.param()?;
        let ParamTarget::Destination(index) = settings.target else {
            return None;
        };
        let target = pattern_target(index)?;
        let spec = target.spec();
        Some(PatternRoute {
            row: row as u8,
            target,
            amount: settings.amount.share() * (spec.max - spec.min),
        })
    });
    routes.collect()
}

/// What a host does with patterns.
impl<Memory, Patterns> Synth<Memory, Patterns>
where
    Memory: AsMut<[f32]>,
    Patterns: BorrowMut<PatternBank>,
{
    /// Plays other patterns, or none. They are neither copied nor checked in full, only
    /// their settings are brought into range, and keys do nothing to them: see
    /// [`PatternBank::validate`] and [`free_from_keys`]. If the transport is on, the
    /// selected one starts at once. Those it played come back from
    /// [`Self::take_used_patterns`].
    pub fn set_patterns(&mut self, mut patterns: Option<Patterns>) {
        if let Some(patterns) = &mut patterns {
            let bank = patterns.borrow_mut();
            bank.validate_settings();
            free_from_keys(bank);
        }
        self.release_recorded();
        let bank = patterns.as_ref().map(|patterns| patterns.borrow());
        // Drums end by themselves, so what ends here and below is of no interest.
        let _ = self.pattern.set_patterns(bank);
        self.routes = routes_of(bank.map(PatternBank::selected));
        self.patterns.replace(patterns);
        self.send_kit();
    }

    /// The patterns as edited so far, if there are any.
    pub fn patterns(&self) -> Option<&PatternBank> {
        self.patterns.current().map(|patterns| patterns.borrow())
    }

    /// Patterns that [`Self::set_patterns`] replaced, which the host may use again. What
    /// it does not collect may be dropped here.
    pub fn take_used_patterns(&mut self) -> Option<Patterns> {
        self.patterns.take_used()
    }

    /// Changes the patterns, which play on. Without patterns there is nowhere to put the
    /// edit. One that has keys run or transpose a pattern is ignored, so a host does not
    /// make it in its own copy either.
    pub fn edit_pattern(&mut self, edit: BankEdit) {
        let sets_keys = matches!(
            edit,
            BankEdit::Pattern {
                edit: PatternEdit::SetKeys(_),
                ..
            }
        );
        let Some(patterns) = self.patterns.current_mut().filter(|_| !sets_keys) else {
            return;
        };
        let bank = patterns.borrow_mut();
        let _ = self.pattern.edit(bank, edit);
        // After the pattern that plays was removed, the switch does it.
        if !self.pattern.is_switch_due() {
            self.routes = routes_of(bank.get(self.pattern.playing()));
        }
        self.send_kit();
    }

    pub fn run_patterns(&mut self, command: TransportCommand) {
        match command {
            TransportCommand::Start => {
                let _ = self.pattern.stop() | self.pattern.start();
            }
            TransportCommand::Continue => self.pattern.resume(),
            TransportCommand::Stop => _ = self.pattern.stop(),
        }
        self.follow_values();
    }

    /// Whether the transport is on.
    pub fn sequencer_running(&self) -> bool {
        self.pattern.is_started()
    }

    /// Where the pattern plays, or `None` while it is stopped.
    pub fn pattern_position(&self) -> Option<PatternPosition> {
        let is_running = self.pattern.is_running();
        is_running.then(|| self.pattern.position())
    }

    /// Starts or stops keeping played drums for [`Self::pop_recorded_key`].
    pub fn record_pattern(&mut self, recording: bool) {
        if !recording {
            self.release_recorded();
        }
        if let Some(patterns) = self.patterns.current() {
            self.pattern.set_recording(patterns.borrow(), recording);
        }
        self.follow_values();
    }

    pub fn pattern_recording(&self) -> bool {
        self.pattern.is_recording()
    }

    /// Takes the oldest played drum, with the note of the row of its voice, for a
    /// [`PatternRecorder`](noctum_core::sequencer::PatternRecorder) whose rows are fixed. A
    /// host that records collects them after every render call, as the queue is short.
    pub fn pop_recorded_key(&mut self) -> Option<KeyEvent> {
        self.recorded_keys.pop_front()
    }

    /// Tells the host that `note` hit a voice, if it records.
    pub(super) fn record_press(&mut self, voice: usize, note: u8, velocity: f32) {
        let Some(patterns) = self.patterns.current() else {
            return;
        };
        if !self.pattern.is_recording() || velocity.is_nan() || velocity <= 0.0 {
            return;
        }
        let press = KeyEvent::Press {
            note: FIRST_ROW_NOTE + voice as u8,
            velocity: libm::roundf(velocity * 127.0).clamp(1.0, 127.0) as u8,
            place: self.pattern.key_place(patterns.borrow()),
        };
        if self.recorded_keys.push_back(press).is_ok() {
            self.recorded_down[voice] = Some(note);
        }
    }

    pub(super) fn record_release(&mut self, voice: usize) {
        self.recorded_down[voice] = None;
        if self.recorded_keys.is_full() {
            // Without its release a note would never be written.
            let _ = self.recorded_keys.pop_front();
        }
        let _ = self.recorded_keys.push_back(KeyEvent::Release {
            note: FIRST_ROW_NOTE + voice as u8,
            tick: self.pattern.tick(),
        });
    }

    /// The host writes the drums whose keys are held as if they ended now.
    fn release_recorded(&mut self) {
        for voice in 0..VOICES {
            if self.recorded_down[voice].is_some() {
                self.record_release(voice);
            }
        }
    }

    /// Plays what falls due in the next frame.
    #[inline]
    pub(super) fn advance_pattern(&mut self) {
        if self.pattern.is_switch_due() {
            self.switch_pattern();
        }
        if !self.pattern.is_running() {
            return;
        }
        let Some(patterns) = self.patterns.current() else {
            return;
        };
        let event = self.pattern.advance(patterns.borrow());
        // A drum starts with the values of its step.
        self.follow_values();
        if let Some(event) = event {
            self.play_event(&event);
        }
    }

    // Rare, so kept out of the fast memory of the code around it.
    #[inline(never)]
    fn switch_pattern(&mut self) {
        let Some(patterns) = self.patterns.current() else {
            return;
        };
        let bank = patterns.borrow();
        let _ = self.pattern.switch(bank);
        self.routes = routes_of(bank.get(self.pattern.playing()));
        self.send_kit();
    }

    #[inline(never)]
    fn play_event(&mut self, event: &PatternEvent) {
        for lane in 0..MAX_ROWS {
            let Some((note, velocity)) = event.started(lane) else {
                continue;
            };
            // The note has the pitch of the step in it, so only the row tells the drum.
            let Some(row_note) = self.note_of_lane(lane) else {
                continue;
            };
            if let Some(voice) = voice_of_row(row_note) {
                let semitones = f32::from(note) - f32::from(row_note);
                self.play(voice, velocity, semitones, event.slides(lane));
            }
        }
    }

    fn note_of_lane(&self, lane: usize) -> Option<u8> {
        let bank: &PatternBank = self.patterns.current()?.borrow();
        let row = self.pattern.row_on_lane(lane)?;
        let row = bank
            .get(self.pattern.playing())?
            .rows
            .get(usize::from(row))?;
        match row.settings.kind {
            RowKind::Note { note, .. } => Some(note),
            RowKind::Gate | RowKind::Param(_) => None,
        }
    }

    /// Moves the parameters if the values of the rows have changed.
    #[inline]
    fn follow_values(&mut self) {
        if self.pattern.take_changed_values().is_some() && !self.routes.is_empty() {
            self.send_kit();
        }
    }

    /// Gives the voices and the effects the kit with what the pattern moves. Rows on the same parameter
    /// add up before it comes to its end.
    #[inline(never)]
    pub(super) fn send_kit(&mut self) {
        let mut kit = self.kit;
        let values = self.pattern.values();
        for (index, route) in self.routes.iter().enumerate() {
            let same = |other: &&PatternRoute| other.target == route.target;
            if self.routes[..index].iter().any(|other| same(&other)) {
                continue;
            }
            let rows = self.routes[index..].iter().filter(same);
            let by: f32 = rows
                .map(|route| route.amount * values[usize::from(route.row)])
                .sum();
            kit.set_param(route.target, self.kit.param(route.target) + by);
        }
        for (voice, settings) in self.voices.iter_mut().zip(&kit.voices) {
            voice.set(settings);
        }
        self.coupling = kit.coupling;
        self.coupler.set_amount(coupling_springs(kit.coupling));
        if kit.coupling == 0.0 {
            self.coupler.stop();
        }
        self.drive.set_target(kit.drive);
        self.level.set_target(kit.level);
        if self.is_silent() {
            // The first hit of another kit has its sound from the start.
            self.drive.snap(kit.drive);
            self.level.snap(kit.level);
        }
        self.effects.set(&kit.delay, &kit.reverb, self.tempo_bpm);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{boxed::Box, vec, vec::Vec};

    use noctum_core::{
        ControlMessage,
        control::LayerTarget,
        midi::clock::{MidiClockMode, MidiRealtimeEvent},
        sequencer::{
            KeySettings, NoteStep, ParamSettings, ParamStep, PatternRecorder, PatternRow, Percent,
            RecordCursor, RowSettings, RunMode, Scale, ScaleKind, ScaleSettings,
        },
    };

    use crate::{
        engine::effects_memory_len,
        kit::Kit,
        midi::{PatternChange, decode, default_knob},
        model::Model,
        param::{VoiceParam, pattern_target_index},
        program::{drum_pattern, drum_row},
    };

    use super::*;

    const RATE: f32 = 48_000.0;
    /// Frames of a sixteenth note at 120 beats per minute.
    const SIXTEENTH: usize = 6_000;

    type Engine = Synth<Vec<f32>, Box<PatternBank>>;

    #[test]
    fn each_row_hits_its_voice_whatever_the_pitch_of_its_step() {
        for voice in 0..VOICES {
            for pitch in [-7, 0, 2, 12] {
                let mut pattern = drum_pattern();
                pattern.rows[voice].note_steps_mut()[1] = NoteStep { pitch, ..hit() };
                let mut engine = engine(vec![pattern]);
                engine.run_patterns(TransportCommand::Start);
                assert_eq!(hits(&mut engine, SIXTEENTH - 10), [0; VOICES]);
                let mut expected = [0; VOICES];
                expected[voice] = 1;
                assert_eq!(hits(&mut engine, 20), expected, "{voice} {pitch}");
            }
        }
    }

    #[test]
    fn a_step_sounds_as_a_hit_at_its_pitch() {
        let mut pattern = drum_pattern();
        pattern.rows[0].note_steps_mut()[0] = NoteStep {
            pitch: 7,
            velocity: 127,
            ..hit()
        };
        let mut sequenced = engine(vec![pattern]);
        sequenced.run_patterns(TransportCommand::Start);
        let mut played = engine(vec![drum_pattern()]);
        played.hit(0, 1.0, 7.0);
        assert!(render(&mut sequenced, 5_000) == render(&mut played, 5_000));
    }

    #[test]
    fn a_hit_starts_with_the_values_of_its_step_and_the_kit_stays() {
        let target = ParamId::Voice(1, VoiceParam::Tune);
        let mut pattern = drum_pattern();
        let mut row = param_row(target);
        for (step, percent) in [(0, 0.0), (1, 30.0), (2, -200.0)] {
            row.param_steps_mut()[step] = ParamStep {
                on: true,
                value: Percent::from_percent(percent),
                ..ParamStep::default()
            };
        }
        // The smallest builds have no room for a ninth row.
        pattern.rows[7] = row;
        let mut engine = engine(vec![pattern]);
        let base = engine.kit().param(target);
        engine.run_patterns(TransportCommand::Start);
        let tune = |engine: &Engine| engine.voices[1].settings().knobs.tune;
        render(&mut engine, 1);
        assert_eq!(tune(&engine), base);
        render(&mut engine, SIXTEENTH);
        assert!((tune(&engine) - base - 0.3).abs() < 1e-4);
        render(&mut engine, SIXTEENTH);
        assert_eq!(tune(&engine), 0.0);
        assert_eq!(engine.kit().param(target), base);
        engine.run_patterns(TransportCommand::Stop);
        assert_eq!(tune(&engine), base);
    }

    #[test]
    fn keys_and_the_scale_leave_the_patterns_alone() {
        let mut pattern = pattern_of(0);
        pattern.keys.run = RunMode::KeyStep;
        pattern.scale = ScaleSettings {
            scale: Some(Scale {
                root: 1,
                kind: ScaleKind::Major,
            }),
        };
        let mut engine = engine(vec![pattern]);
        engine.edit_pattern(BankEdit::Pattern {
            pattern: 0,
            edit: PatternEdit::SetKeys(KeySettings {
                run: RunMode::KeyStep,
                ..KeySettings::default()
            }),
        });
        engine.run_patterns(TransportCommand::Start);
        engine.note_on(39, 1.0);
        assert_eq!(hits(&mut engine, 16 * SIXTEENTH)[0], 1);
        assert!(engine.sequencer_running());
    }

    #[test]
    fn a_midi_note_changes_the_pattern_at_the_end_of_the_loop() {
        let mut engine = engine((0..2).map(pattern_of).collect());
        engine.run_patterns(TransportCommand::Start);
        assert_eq!(hits(&mut engine, 4 * SIXTEENTH)[..2], [1, 0]);
        select(&mut engine, 1, PatternChange::LoopEnd);
        assert_eq!(hits(&mut engine, 12 * SIXTEENTH - 10), [0; VOICES]);
        assert_eq!(hits(&mut engine, 20)[..2], [0, 1]);
        assert_eq!(engine.pattern_position().unwrap().pattern, 1);
        assert_eq!(engine.patterns().unwrap().selected_index(), 1);
    }

    #[test]
    fn a_midi_note_just_after_the_beat_takes_the_loop_over() {
        let mut engine = engine((0..2).map(pattern_of).collect());
        engine.run_patterns(TransportCommand::Start);
        hits(&mut engine, 1_000);
        select(&mut engine, 1, PatternChange::LoopEnd);
        assert_eq!(hits(&mut engine, 100)[..2], [0, 1]);
        // It kept the beat.
        assert_eq!(hits(&mut engine, 16 * SIXTEENTH - 1_110), [0; VOICES]);
        assert_eq!(hits(&mut engine, 20)[..2], [0, 1]);
    }

    #[test]
    fn a_midi_note_can_change_the_pattern_at_once_and_one_for_none_does_nothing() {
        let mut engine = engine((0..2).map(pattern_of).collect());
        engine.run_patterns(TransportCommand::Start);
        hits(&mut engine, 5 * SIXTEENTH);
        select(&mut engine, 2, PatternChange::Now);
        assert_eq!(hits(&mut engine, 100), [0; VOICES]);
        select(&mut engine, 1, PatternChange::Now);
        assert_eq!(hits(&mut engine, 100)[..2], [0, 1]);
    }

    #[test]
    fn midi_start_and_clock_run_the_patterns() {
        let mut engine = engine(vec![pattern_of(0)]);
        let mode = MidiClockMode::ALL
            .into_iter()
            .find(|mode| mode.receives_start_stop())
            .unwrap();
        engine.set_midi_clock_mode(mode);
        engine.midi_realtime(MidiRealtimeEvent::Start);
        assert_eq!(hits(&mut engine, 2_000), [0; VOICES]);
        // 96 pulses are a loop, at 120 beats a minute.
        let mut played = 0;
        for pulse in 0..97 {
            engine.midi_realtime(MidiRealtimeEvent::TimingClock {
                timestamp_micros: pulse * 20_833,
            });
            played += hits(&mut engine, 1_000)[0];
        }
        assert_eq!(played, 2);
        assert!((engine.tempo_bpm() - 120.0).abs() < 0.1);
        engine.midi_realtime(MidiRealtimeEvent::Stop);
        assert!(!engine.sequencer_running());
    }

    #[test]
    fn with_midi_clock_a_note_changes_the_pattern_on_the_first_beat_too() {
        // Pulses are 1,000 frames apart, and 96 are a loop.
        for (selected_after, expected) in [(1, 1), (40, 96)] {
            let mut engine = engine((0..2).map(pattern_of).collect());
            let mode = MidiClockMode::ALL
                .into_iter()
                .find(|mode| mode.receives_start_stop())
                .unwrap();
            engine.set_midi_clock_mode(mode);
            engine.midi_realtime(MidiRealtimeEvent::Start);
            let mut first = None;
            for pulse in 0..100 {
                engine.midi_realtime(MidiRealtimeEvent::TimingClock {
                    timestamp_micros: pulse * 20_833,
                });
                if pulse == selected_after {
                    select(&mut engine, 1, PatternChange::LoopEnd);
                }
                if hits(&mut engine, 1_000)[1] > 0 {
                    first = first.or(Some(pulse));
                }
            }
            assert_eq!(first, Some(expected), "{selected_after}");
        }
    }

    #[test]
    fn played_drums_are_recorded_into_the_rows_of_their_voices() {
        let mut engine = engine(vec![Pattern::default()]);
        let mut bank = PatternBank::default();
        let mut recorder = PatternRecorder::default();
        recorder.on_grid = true;
        recorder.fixed_rows = true;
        engine.record_pattern(true);
        engine.run_patterns(TransportCommand::Start);
        let snare = engine.kit().voices[1].note;
        for step in [0, 4] {
            engine.note_on(snare, 0.5);
            render(&mut engine, 100);
            engine.note_off(snare);
            render(&mut engine, 4 * SIXTEENTH - 100);
            let mut cursor = RecordCursor::default();
            while let Some(key) = engine.pop_recorded_key() {
                let mut edits = Vec::new();
                recorder.handle_key(key, &mut bank, &mut cursor, |edit| edits.push(edit));
                edits.into_iter().for_each(|edit| engine.edit_pattern(edit));
            }
            assert!(bank.selected().rows[0].note_steps()[step].on);
        }
        assert_eq!(bank.selected().rows.len(), 1);
        assert_eq!(bank.selected().rows[0].settings.kind, drum_row(1).kind);
        assert_eq!(engine.patterns(), Some(&bank));
        // The next loop plays them.
        render(&mut engine, 8 * SIXTEENTH - 10);
        assert_eq!(hits(&mut engine, 5 * SIXTEENTH)[1], 2);
        engine.record_pattern(false);
        engine.note_on(snare, 0.5);
        assert_eq!(engine.pop_recorded_key(), None);
    }

    /// A pad says which voice it means, also where two have the same note.
    #[test]
    fn a_pad_plays_and_records_its_own_voice_only() {
        let mut engine = engine(vec![Pattern::default()]);
        let mut kit = *engine.kit();
        kit.voices[1].note = kit.voices[0].note;
        engine.set_kit(&kit);
        engine.record_pattern(true);
        assert_eq!(engine.active_voice_count(), 0);
        engine.press(1, 0.5);
        assert_eq!(engine.active_voice_count(), 1);
        render(&mut engine, 100);
        engine.release(1);
        let note = FIRST_ROW_NOTE + 1;
        let keys: Vec<_> = std::iter::from_fn(|| engine.pop_recorded_key()).collect();
        assert!(matches!(
            keys[..],
            [
                KeyEvent::Press { note: pressed, velocity: 64, .. },
                KeyEvent::Release { note: released, .. },
            ] if pressed == note && released == note
        ));
    }

    #[test]
    fn another_kit_and_other_patterns_come_back_and_play() {
        let mut engine = engine(vec![pattern_of(0)]);
        engine.run_patterns(TransportCommand::Start);
        render(&mut engine, 100);
        let mut kit = Kit::default();
        kit.voices[3].change_model(Model::Bar);
        kit.bpm = 60.0;
        engine.set_kit(&kit);
        engine.set_patterns(Some(Box::new(pattern_of(3).into())));
        assert_eq!(hits(&mut engine, 100)[..4], [0, 0, 0, 1]);
        assert_eq!(hits(&mut engine, 31 * SIXTEENTH), [0; VOICES]);
        let used = engine.take_used_patterns().unwrap();
        assert_eq!(*used, pattern_of(0).into());
        engine.set_patterns(None);
        assert_eq!(hits(&mut engine, 32 * SIXTEENTH), [0; VOICES]);
    }

    #[test]
    fn control_messages_reach_the_patterns() {
        let mut engine = engine(vec![pattern_of(0)]);
        engine.handle_control(ControlMessage::RunSequencer {
            target: LayerTarget::Edit,
            command: TransportCommand::Start,
        });
        assert!(engine.sequencer_running());
        engine.handle_control(ControlMessage::AllNotesOff);
        assert!(!engine.sequencer_running());
        assert_eq!(engine.pattern_position(), None);
    }

    fn engine(patterns: Vec<Pattern>) -> Engine {
        let mut engine = Engine::with_patterns(RATE, vec![0.0; effects_memory_len(RATE)]).unwrap();
        engine.set_patterns(Some(Box::new(PatternBank::from_patterns(patterns, 0))));
        engine
    }

    /// Hits `voice` on its first step.
    fn pattern_of(voice: usize) -> Pattern {
        let mut pattern = drum_pattern();
        pattern.rows[voice].note_steps_mut()[0] = hit();
        pattern
    }

    fn hit() -> NoteStep {
        NoteStep {
            on: true,
            ..NoteStep::default()
        }
    }

    fn param_row(target: ParamId) -> PatternRow {
        PatternRow::new(RowSettings::for_param(ParamSettings {
            target: ParamTarget::Destination(pattern_target_index(target).unwrap()),
            ..ParamSettings::default()
        }))
    }

    fn select(engine: &mut Engine, pattern: u8, change: PatternChange) {
        let message = decode(&[0x90, pattern, 100], change, default_knob).unwrap();
        engine.handle_control(message);
    }

    /// How often each voice is hit in that many frames.
    fn hits(engine: &mut Engine, frames: usize) -> [u64; VOICES] {
        let count = |engine: &Engine| engine.voices.each_ref().map(|voice| voice.hit_count());
        let before = count(engine);
        render(engine, frames);
        let after = count(engine);
        core::array::from_fn(|voice| after[voice] - before[voice])
    }

    fn render(engine: &mut Engine, frames: usize) -> Vec<f32> {
        let mut played = vec![0.0; 2 * frames];
        engine.process_interleaved(&mut played, 2);
        played
    }
}
