//! Recording notes into the pattern, and the settings for it.

use eframe::egui;

use noctum_core::sequencer::{
    BankEdit, KeyEvent, PatternBank, PatternEdit, PatternRecorder, RecordCursor, RecordMode,
};

use crate::{
    sequencer::{
        SequencerHost,
        view::{Cursor, PatternEditor, PatternView, switch},
    },
    theme,
    widgets::segmented::{segment, segmented},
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
        recorder.fixed_rows = self.drums;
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
        let response = ui.add(button).on_hover_text(if self.drums {
            "Stopped, each hit fills the step at the cursor. While the pattern plays, hits go \
             where you play them (R)"
        } else {
            "Stopped, each key or chord fills the step at the cursor. While the pattern plays, \
             notes go where you play them. Keys neither run nor transpose the pattern (R)"
        });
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
        if !self.drums {
            record_mode(ui, &mut PatternEditor::new(host, layer));
        }
        if ui
            .add(switch(self.replace, "Replace"))
            .on_hover_text(
                "Stopped, a new note takes the place of what was in the step. While the pattern \
                 plays, the first new note clears the old ones. Off, notes are added",
            )
            .clicked()
        {
            self.replace = !self.replace;
        }
        if ui
            .add(switch(self.on_grid, "Quantize"))
            .on_hover_text("Puts notes exactly on the steps, however they were played")
            .clicked()
        {
            self.on_grid = !self.on_grid;
        }
        let stopped = playback.recording && playback.pattern.is_none();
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

/// How keys choose the rows of their notes.
fn record_mode(ui: &mut egui::Ui, editor: &mut PatternEditor<'_, impl SequencerHost>) {
    let mut mode = editor.pattern().record;
    segmented(ui, |ui| {
        let options = [RecordMode::RowPerNote, RecordMode::Mono, RecordMode::Chord];
        for (index, option) in options.into_iter().enumerate() {
            let button = switch(mode == option, record_name(option));
            let button = segment(ui, button, index, options.len());
            if ui.add(button).on_hover_text(record_help(option)).clicked() {
                mode = option;
            }
        }
    });
    if mode != editor.pattern().record {
        editor.apply(PatternEdit::SetRecordMode(mode));
    }
}

const fn record_name(mode: RecordMode) -> &'static str {
    match mode {
        RecordMode::RowPerNote => "Per pitch",
        RecordMode::Mono => "Mono",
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
