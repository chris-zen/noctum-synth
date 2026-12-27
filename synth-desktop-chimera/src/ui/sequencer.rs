//! Chimera's sequencer: what the sequencer views of the desktop host ask of it.

use synth_chimera::{
    ClockDivision, PATTERN_TARGETS, ParamId, Program, glide_seconds, pattern_target,
    pattern_target_index,
};
use synth_core::{
    control::ModDestinationIndex,
    sequencer::{BankEdit, Pattern, PatternBank, RowKind},
};
use synth_desktop_core::sequencer::{Destination, SequencerHost, SequencerPlaybackStatus, Tempo};

use crate::output::Control;

/// The patterns of the live program, and the engine that plays them. Chimera is one
/// layer. Its hardware has no sequencer, so the MIDI output is told only the tempo.
pub struct ChimeraSequencer<'a> {
    pub program: &'a mut Program,
    pub control: &'a Control,
    pub playback: SequencerPlaybackStatus,
    /// The tempo of the MIDI clock while one is followed, in place of the patch's.
    pub followed_bpm: Option<f32>,
}

impl ChimeraSequencer<'_> {
    fn set_param(&mut self, id: ParamId, value: f32) {
        self.program.set_param(id, value);
        self.control.set_param(id, value);
    }
}

impl SequencerHost for ChimeraSequencer<'_> {
    fn layer_names(&self) -> &'static [&'static str] {
        &["Chimera"]
    }

    fn bank(&self, _layer: usize) -> &PatternBank {
        &self.program.patterns
    }

    fn bank_mut(&mut self, _layer: usize) -> &mut PatternBank {
        &mut self.program.patterns
    }

    fn send_edit(&mut self, _layer: usize, edit: BankEdit) {
        self.control.engine.edit_pattern(edit);
    }

    fn send_change(&mut self, _layer: usize, before: &PatternBank) -> bool {
        let engine = &self.control.engine;
        engine.change_patterns(before, &self.program.patterns)
    }

    fn reload(&mut self, _layer: usize) {
        self.control.engine.play_program(self.program);
    }

    fn playback(&self, _layer: usize) -> SequencerPlaybackStatus {
        self.playback
    }

    fn record(&mut self, _layer: usize, recording: bool) {
        self.control.engine.record_pattern(recording);
    }

    fn run(&mut self, _layer: usize, running: bool) {
        self.control.engine.run_sequencer(running);
    }

    fn tempo(&self, _layer: usize) -> Tempo {
        Tempo {
            bpm: self.followed_bpm.unwrap_or(self.program.clock.bpm),
            follows_clock: self.followed_bpm.is_some(),
        }
    }

    fn set_bpm(&mut self, _layer: usize, bpm: f32) {
        self.set_param(ParamId::Bpm, bpm);
    }

    fn arp_division(&self, _layer: usize) -> Option<ClockDivision> {
        Some(self.program.clock.divide)
    }

    /// The length of a synced LFO counts in these steps too.
    fn arp_division_help(&self) -> &'static str {
        ParamId::ClockDivide.spec().description
    }

    fn set_arp_division(&mut self, _layer: usize, division: ClockDivision) {
        self.set_param(ParamId::ClockDivide, division.index() as f32);
    }

    fn unnamed_pattern(&self, pattern: &Pattern) -> &'static str {
        let has =
            |kind: fn(&RowKind) -> bool| pattern.rows.iter().any(|row| kind(&row.settings.kind));
        if has(|kind| matches!(kind, RowKind::Note { .. })) {
            "Notes"
        } else if has(|kind| matches!(kind, RowKind::Gate)) {
            "Gate"
        } else if pattern.rows.is_empty() {
            "Empty"
        } else {
            "Movement"
        }
    }

    fn destinations(&self) -> impl Iterator<Item = ModDestinationIndex> {
        PATTERN_TARGETS.into_iter().map(pattern_target_index)
    }

    fn destination(&self, index: ModDestinationIndex) -> Option<Destination> {
        pattern_target(index).map(|id| Destination {
            name: id.spec().label,
            semitones: None,
        })
    }

    fn glide_seconds(&self, time: f32) -> f32 {
        glide_seconds(time)
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use synth_core::sequencer::{ParamSettings, PatternEdit, RowSettings};
    use synth_desktop_core::sequencer::{PatternKey, PatternView, sequencer_tab};

    use crate::test_engine::Played;

    use super::*;

    #[test]
    fn edits_of_the_editor_reach_the_program_and_the_engine() {
        let mut played = Played::new();
        let control = played.control();
        let mut program = Program::default();
        let row = PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::for_note(36),
        };
        program.patterns.selected_mut().apply(row);
        control.play_program(&program);
        let mut view = PatternView::default();
        let mut host = host(&mut program, &control);
        for key in [PatternKey::Toggle, PatternKey::Change(1), PatternKey::Mute] {
            view.handle_key(key, &mut host, 0);
        }
        let row = &program.patterns.selected().rows[0];
        assert!(row.note_steps()[0].on && row.settings.muted);
        played.take();
        assert_eq!(played.engine.patterns(), Some(&program.patterns));
    }

    #[test]
    fn the_tempo_and_the_step_reach_the_program_and_the_engine() {
        let mut played = Played::new();
        let control = played.control();
        let mut program = Program::default();
        let mut host = host(&mut program, &control);
        host.set_bpm(0, 90.0);
        host.set_arp_division(0, ClockDivision::Sixteenth);
        assert_eq!(host.tempo(0).bpm, 90.0);
        host.followed_bpm = Some(97.0);
        let tempo = host.tempo(0);
        assert_eq!((tempo.bpm, tempo.follows_clock), (97.0, true));
        assert_eq!(program.clock.bpm, 90.0);
        assert_eq!(program.clock.divide, ClockDivision::Sixteenth);
        played.take();
        assert_eq!(played.engine.patch(), &program.patch);
    }

    #[test]
    fn every_target_has_a_name_of_its_own_and_patterns_say_what_they_do() {
        let played = Played::new();
        let control = played.control();
        let mut program = Program::default();
        let host = host(&mut program, &control);
        let mut names: Vec<_> = host
            .destinations()
            .map(|index| host.destination(index).unwrap().name)
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!((names.len(), count), (count, PATTERN_TARGETS.len()));

        let mut pattern = Pattern::default();
        assert_eq!(host.unnamed_pattern(&pattern), "Empty");
        for (settings, name) in [
            (RowSettings::for_param(ParamSettings::default()), "Movement"),
            (RowSettings::for_note(36), "Notes"),
        ] {
            pattern.apply(PatternEdit::InsertRow { row: 0, settings });
            assert_eq!(host.unnamed_pattern(&pattern), name);
        }
    }

    #[test]
    fn the_page_draws_a_running_pattern() {
        let played = Played::new();
        let control = played.control();
        let mut program = Program::default();
        for settings in [
            RowSettings::for_note(36),
            RowSettings::for_param(ParamSettings::default()),
        ] {
            let edit = PatternEdit::InsertRow { row: 0, settings };
            program.patterns.selected_mut().apply(edit);
        }
        let mut view = PatternView::default();
        let mut host = host(&mut program, &control);
        host.playback.running = true;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                sequencer_tab(ui, &mut view, &mut host, 0);
            });
        }
    }

    fn host<'a>(program: &'a mut Program, control: &'a Control) -> ChimeraSequencer<'a> {
        ChimeraSequencer {
            program,
            control,
            playback: SequencerPlaybackStatus::default(),
            followed_bpm: None,
        }
    }
}
