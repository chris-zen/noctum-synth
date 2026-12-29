//! Selkie's sequencer: what the sequencer views of the desktop host ask of it.

use noctum_core::{
    control::ModDestinationIndex,
    sequencer::{BankEdit, Pattern, PatternBank, RowKind},
};
use noctum_desktop_core::sequencer::{Destination, SequencerHost, SequencerPlaybackStatus, Tempo};
use noctum_selkie::{
    ClockDivision, MAX_TIMBRES, Multi, PATTERN_TARGETS, ParamId, glide_seconds, pattern_target,
    pattern_target_index,
};

use crate::{engine::Playback, output::Control};

/// The patterns of the live layers, and the engine that plays them. The hardware has
/// no sequencer, so the MIDI output is told only the tempo.
pub struct SelkieSequencer<'a> {
    pub multi: &'a mut Multi,
    pub control: &'a Control,
    pub playback: Playback,
    /// The tempo of the MIDI clock while one is followed, in place of the patch's.
    pub followed_bpm: Option<f32>,
}

impl SelkieSequencer<'_> {
    fn set_param(&mut self, layer: usize, id: ParamId, value: f32) {
        self.multi.set_param(layer, id, value);
        self.control.set_layer_param(layer, id, value);
    }
}

impl SequencerHost for SelkieSequencer<'_> {
    fn layer_names(&self) -> &'static [&'static str] {
        const NAMES: [&str; MAX_TIMBRES] = ["Layer 1", "Layer 2", "Layer 3", "Layer 4"];
        match self.multi.count() {
            1 => &["Selkie"],
            count => &NAMES[..count],
        }
    }

    fn bank(&self, layer: usize) -> &PatternBank {
        &self.multi.layer(layer).program.patterns
    }

    fn bank_mut(&mut self, layer: usize) -> &mut PatternBank {
        &mut self.multi.layer_mut(layer).program.patterns
    }

    fn send_edit(&mut self, layer: usize, edit: BankEdit) {
        self.control.engine.edit_pattern(layer, edit);
    }

    fn send_change(&mut self, layer: usize, before: &PatternBank) -> bool {
        let patterns = &self.multi.layer(layer).program.patterns;
        self.control.engine.change_patterns(layer, before, patterns)
    }

    fn reload(&mut self, layer: usize) {
        let program = &self.multi.layer(layer).program;
        self.control.engine.play_program(layer, program);
    }

    fn playback(&self, layer: usize) -> SequencerPlaybackStatus {
        self.playback[layer.min(MAX_TIMBRES - 1)]
    }

    fn record(&mut self, layer: usize, recording: bool) {
        self.control.engine.record_pattern(layer, recording);
    }

    /// The layers start and stop together.
    fn run(&mut self, _layer: usize, running: bool) {
        for layer in 0..self.multi.count() {
            self.control.engine.run_sequencer(layer, running);
        }
    }

    fn tempo(&self, layer: usize) -> Tempo {
        Tempo {
            bpm: self
                .followed_bpm
                .unwrap_or(self.multi.layer(layer).program.clock.bpm),
            follows_clock: self.followed_bpm.is_some(),
        }
    }

    /// It leaves them only to a pattern that just moves parameters.
    fn arp_takes_keys(&self, layer: usize) -> bool {
        let program = &self.multi.layer(layer).program;
        let mut rows = program.patterns.selected().rows.iter();
        program.patch.arp.enabled && rows.any(|row| row.settings.param().is_none())
    }

    fn set_bpm(&mut self, layer: usize, bpm: f32) {
        self.set_param(layer, ParamId::Bpm, bpm);
    }

    fn arp_division(&self, layer: usize) -> Option<ClockDivision> {
        Some(self.multi.layer(layer).program.clock.divide)
    }

    /// The length of a synced LFO counts in these steps too.
    fn arp_division_help(&self) -> &'static str {
        ParamId::ClockDivide.spec().description
    }

    fn set_arp_division(&mut self, layer: usize, division: ClockDivision) {
        self.set_param(layer, ParamId::ClockDivide, division.index() as f32);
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
            name: id.spec().label.into(),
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

    use noctum_core::sequencer::{ParamSettings, PatternEdit, RowSettings};
    use noctum_desktop_core::sequencer::{PatternKey, PatternView, sequencer_tab};

    use crate::test_engine::Played;

    use super::*;

    #[test]
    fn edits_of_the_editor_reach_the_program_and_the_engine() {
        let mut played = Played::new();
        let control = played.control();
        let mut program = Multi::default();
        let row = PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::for_note(36),
        };
        program
            .layer_mut(0)
            .program
            .patterns
            .selected_mut()
            .apply(row);
        control.play_multi(&program);
        let mut view = PatternView::default();
        let mut host = host(&mut program, &control);
        for key in [PatternKey::Toggle, PatternKey::Change(1), PatternKey::Mute] {
            view.handle_key(key, &mut host, 0);
        }
        let row = &program.layer(0).program.patterns.selected().rows[0];
        assert!(row.note_steps()[0].on && row.settings.muted);
        played.take();
        assert_eq!(
            played.engine.patterns(),
            Some(&program.layer(0).program.patterns)
        );
    }

    #[test]
    fn the_tempo_and_the_step_reach_the_program_and_the_engine() {
        let mut played = Played::new();
        let control = played.control();
        let mut program = Multi::default();
        let mut host = host(&mut program, &control);
        host.set_bpm(0, 90.0);
        host.set_arp_division(0, ClockDivision::Sixteenth);
        assert_eq!(host.tempo(0).bpm, 90.0);
        host.followed_bpm = Some(97.0);
        let tempo = host.tempo(0);
        assert_eq!((tempo.bpm, tempo.follows_clock), (97.0, true));
        assert_eq!(program.layer(0).program.clock.bpm, 90.0);
        assert_eq!(
            program.layer(0).program.clock.divide,
            ClockDivision::Sixteenth
        );
        played.take();
        assert_eq!(played.engine.patch(), &program.layer(0).program.patch);
    }

    #[test]
    fn every_target_has_a_name_of_its_own_and_patterns_say_what_they_do() {
        let played = Played::new();
        let control = played.control();
        let mut program = Multi::default();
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
        let mut program = Multi::default();
        for settings in [
            RowSettings::for_note(36),
            RowSettings::for_param(ParamSettings::default()),
        ] {
            let edit = PatternEdit::InsertRow { row: 0, settings };
            program
                .layer_mut(0)
                .program
                .patterns
                .selected_mut()
                .apply(edit);
        }
        let mut view = PatternView::default();
        let mut host = host(&mut program, &control);
        host.playback[0].running = true;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                sequencer_tab(ui, &mut view, &mut host, 0);
            });
        }
    }

    fn host<'a>(program: &'a mut Multi, control: &'a Control) -> SelkieSequencer<'a> {
        SelkieSequencer {
            multi: program,
            control,
            playback: Playback::default(),
            followed_bpm: None,
        }
    }
}
