//! Recording notes into the pattern, and the settings for it.

use eframe::egui;

use noctum_core::sequencer::{
    BankEdit, KeyEvent, PatternBank, PatternEdit, PatternRecorder, RecordCursor, RecordMode,
};

use crate::{
    sequencer::{
        SequencerHost,
        view::{Cursor, PatternEditor, PatternView, keys::PatternKey, switch},
    },
    theme,
};

impl PatternView {
    /// Writes a key that was recorded on a layer into its pattern.
    pub fn record_key(&mut self, host: &mut impl SequencerHost, layer: usize, key: KeyEvent) {
        self.record(host, layer, |recorder, bank, cursor, edits| {
            recorder.handle_key(key, bank, cursor, |edit| edits.push(edit));
        });
    }

    /// Records with `write` at the cursor, which follows.
    pub(super) fn record(
        &mut self,
        host: &mut impl SequencerHost,
        layer: usize,
        write: impl FnOnce(
            &mut PatternRecorder,
            &mut PatternBank,
            &mut RecordCursor,
            &mut Vec<BankEdit>,
        ),
    ) {
        let bank = host.bank_mut(layer);
        let recorder = &mut self.recorders[layer];
        recorder.replace = self.replace;
        recorder.on_grid = self.on_grid;
        let before = self.cursor[layer];
        // Without rows the cursor counts the steps of the row to come.
        let before = before.within(bank.selected()).unwrap_or(before);
        let mut cursor = RecordCursor {
            row: before.row as u8,
            step: before.step as u8,
        };
        let mut edits = Vec::new();
        write(recorder, bank, &mut cursor, &mut edits);
        self.lost_note = recorder.take_lost_note();
        for edit in edits {
            host.send_edit(layer, edit);
        }
        let cursor = Cursor {
            row: cursor.row.into(),
            step: cursor.step.into(),
        };
        if cursor != before {
            self.move_cursor(layer, cursor);
        }
    }

    pub(super) fn toggle_recording(&mut self, host: &mut impl SequencerHost, layer: usize) {
        let recording = host.playback(layer).recording;
        if !recording {
            self.recorders[layer].start();
            self.lost_note = false;
            if host.bank(layer).selected().rows.is_empty() {
                self.cursor[layer] = Cursor::default();
            }
        }
        host.record(layer, !recording);
    }

    pub(in crate::sequencer) fn record_button(
        &mut self,
        ui: &mut egui::Ui,
        host: &mut impl SequencerHost,
        layer: usize,
    ) {
        let recording = host.playback(layer).recording;
        let mut button = switch(recording, "Record");
        if recording {
            button = button.fill(theme::recording(ui.visuals()));
        }
        let response = ui.add(button).on_hover_text(
            "Stopped, each key or chord fills the step at the cursor. While the pattern plays, \
             notes go where you play them. Keys neither run nor transpose the pattern (R)",
        );
        if response.clicked() {
            self.toggle_recording(host, layer);
        }
    }

    /// How notes are recorded.
    pub(super) fn record_settings(
        &mut self,
        ui: &mut egui::Ui,
        host: &mut impl SequencerHost,
        layer: usize,
    ) {
        let playback = host.playback(layer);
        let mut editor = PatternEditor::new(host, layer);
        let mut mode = editor.pattern().record;
        ui.label("Rows");
        egui::ComboBox::from_id_salt("pattern_record_mode")
            .width(150.0)
            .selected_text(record_name(mode))
            .show_ui(ui, |ui| {
                for option in [RecordMode::RowPerNote, RecordMode::Mono, RecordMode::Chord] {
                    ui.selectable_value(&mut mode, option, record_name(option))
                        .on_hover_text(record_help(option));
                }
            })
            .response
            .on_hover_text(record_help(mode));
        if mode != editor.pattern().record {
            editor.apply(PatternEdit::SetRecordMode(mode));
        }
        ui.checkbox(&mut self.replace, "Replace").on_hover_text(
            "Stopped, a new note takes the place of what was in the step. While the pattern \
                 plays, the first new note clears the old ones. Off, notes are added",
        );
        ui.checkbox(&mut self.on_grid, "On the grid")
            .on_hover_text("Puts notes exactly on the steps, however they were played");
        let stopped = playback.recording && playback.pattern.is_none();
        let mut button = |label: &str, help: &str| {
            ui.add_enabled(stopped, egui::Button::new(label))
                .on_hover_text(help)
                .on_disabled_hover_text("For recording while the pattern is stopped")
                .clicked()
        };
        let rest = button("Rest", "Leaves the step empty (-)");
        let tie = button("Tie", "Has the last notes sound for another step (=)");
        for (clicked, key) in [(rest, PatternKey::Rest), (tie, PatternKey::Tie)] {
            if clicked {
                self.handle_key(key, host, layer);
            }
        }
        if stopped {
            let cursor = self.cursor[layer];
            let pattern = host.bank(layer).selected();
            let step = cursor.within(pattern).unwrap_or(cursor).step + 1;
            ui.label(format!("Next: step {step}"));
        }
        if self.lost_note {
            ui.colored_label(ui.visuals().warn_fg_color, "No row for the last note");
        }
    }
}

const fn record_name(mode: RecordMode) -> &'static str {
    match mode {
        RecordMode::RowPerNote => "Drums or piano",
        RecordMode::Mono => "Mono line",
        RecordMode::Chord => "Chords",
    }
}

const fn record_help(mode: RecordMode) -> &'static str {
    match mode {
        RecordMode::RowPerNote => "Each pitch has a row of its own. A new pitch gets a new row",
        RecordMode::Mono => "The selected row plays all notes. The last key counts",
        RecordMode::Chord => "The rows are voices. The notes of a chord fill them from the first",
    }
}
