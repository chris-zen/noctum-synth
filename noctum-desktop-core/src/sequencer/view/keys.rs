//! The keys of the editor, what each does at the cursor, and the step that
//! they copy and paste.

use eframe::egui::{self, Key, Modifiers};

use noctum_core::sequencer::{NoteStep, ParamStep, RowKind, RowSteps};

use crate::sequencer::{
    SequencerHost,
    list::BankEditor,
    view::{
        PatternEditor, PatternView,
        values::{ParamValue, StepValue, full_semitones},
    },
};

/// A key the pattern editor claims from the rest of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternKey {
    /// Move by rows.
    Row(i8),
    /// Move by steps.
    Step(i8),
    Toggle,
    Clear,
    /// Show the setting with this place in the list of the row's kind.
    Show(u8),
    /// Raise or lower the setting shown.
    Change(i8),
    Lengthen(i8),
    Slide,
    Mute,
    Copy,
    Paste,
    /// Select the pattern this many places on.
    Pattern(i8),
    Record,
    Rest,
    Tie,
}

/// Removes the editor's keys from `input` before egui sees them, so they do not
/// also move focus or press the focused button. The keys that play notes stay.
pub fn take_keys(input: &mut egui::RawInput) -> Vec<PatternKey> {
    let mut keys = Vec::new();
    input.events.retain(|event| {
        let key = match event {
            egui::Event::Copy => PatternKey::Copy,
            egui::Event::Paste(_) => PatternKey::Paste,
            egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } => match pattern_key(*key, *modifiers) {
                Some(key) => {
                    // Held down, these would only flip back and forth.
                    if *repeat
                        && matches!(
                            key,
                            PatternKey::Toggle
                                | PatternKey::Slide
                                | PatternKey::Mute
                                | PatternKey::Record
                        )
                    {
                        return false;
                    }
                    key
                }
                None => return true,
            },
            _ => return true,
        };
        keys.push(key);
        false
    });
    keys
}

fn pattern_key(key: Key, modifiers: Modifiers) -> Option<PatternKey> {
    let shift = modifiers == Modifiers::SHIFT;
    if !shift && !modifiers.is_none() {
        return None;
    }
    Some(match (key, shift) {
        (Key::ArrowUp, false) => PatternKey::Row(-1),
        (Key::ArrowDown, false) => PatternKey::Row(1),
        (Key::ArrowLeft, false) => PatternKey::Step(-1),
        (Key::ArrowRight, false) => PatternKey::Step(1),
        (Key::ArrowUp, true) => PatternKey::Change(1),
        (Key::ArrowDown, true) => PatternKey::Change(-1),
        (Key::ArrowLeft, true) => PatternKey::Lengthen(-1),
        (Key::ArrowRight, true) => PatternKey::Lengthen(1),
        (Key::Enter, false) => PatternKey::Toggle,
        (Key::Backspace, false) => PatternKey::Clear,
        (Key::Num1, false) => PatternKey::Show(0),
        (Key::Num2, false) => PatternKey::Show(1),
        (Key::Num3, false) => PatternKey::Show(2),
        (Key::Num4, false) => PatternKey::Show(3),
        (Key::Num5, false) => PatternKey::Show(4),
        (Key::Num6, false) => PatternKey::Show(5),
        (Key::Num7, false) => PatternKey::Slide,
        (Key::M, false) => PatternKey::Mute,
        (Key::R, false) => PatternKey::Record,
        (Key::Minus, false) => PatternKey::Rest,
        (Key::Equals, false) => PatternKey::Tie,
        (Key::PageUp, false) => PatternKey::Pattern(-1),
        (Key::PageDown, false) => PatternKey::Pattern(1),
        _ => return None,
    })
}

impl PatternView {
    /// Does what a key from [`take_keys`] stands for. Returns a text for the
    /// clipboard, if any.
    pub fn handle_key(
        &mut self,
        key: PatternKey,
        host: &mut impl SequencerHost,
        layer: usize,
    ) -> Option<String> {
        match key {
            PatternKey::Record => {
                self.toggle_recording(host, layer);
                return None;
            }
            PatternKey::Rest | PatternKey::Tie => {
                let playback = host.playback(layer);
                if playback.recording && playback.pattern.is_none() {
                    self.record(host, layer, |recorder, bank, cursor, edits| {
                        let send = |edit| edits.push(edit);
                        if key == PatternKey::Rest {
                            recorder.rest(bank, cursor, send);
                        } else {
                            recorder.tie(bank, cursor, send);
                        }
                    });
                }
                return None;
            }
            _ => {}
        }
        if let PatternKey::Pattern(delta) = key {
            let bank = host.bank(layer);
            let last = bank.patterns().len() - 1;
            let pattern = usize::from(bank.selected_index()).saturating_add_signed(delta.into());
            BankEditor { host, layer }.select(pattern.min(last) as u8, false);
            return None;
        }
        let mut editor = PatternEditor::new(host, layer);
        let scale = editor.pattern().scale.scale;
        let cursor = self.cursor[layer].within(editor.pattern())?;
        let mut copied = None;
        match key {
            PatternKey::Row(delta) => {
                self.move_cursor(layer, cursor.other_row(editor.pattern(), delta));
            }
            PatternKey::Step(delta) => {
                self.move_cursor(layer, cursor.other_step(editor.pattern(), delta));
            }
            PatternKey::Toggle => {
                editor.change_step(cursor, |step| step.on = !step.on, |step| step.on = !step.on);
            }
            PatternKey::Clear => editor.change_step(
                cursor,
                |step| *step = NoteStep::default(),
                |step| *step = ParamStep::default(),
            ),
            PatternKey::Show(index) => {
                let index = usize::from(index);
                match editor.pattern().rows[cursor.row].settings.kind {
                    RowKind::Note { .. } | RowKind::Gate => {
                        self.shown = *StepValue::ALL.get(index).unwrap_or(&self.shown);
                    }
                    RowKind::Param(_) => {
                        self.shown_param = *ParamValue::ALL.get(index).unwrap_or(&self.shown_param);
                    }
                }
            }
            PatternKey::Change(delta) => {
                let (shown, shown_param) = (self.shown, self.shown_param);
                let settings = editor.pattern().rows[cursor.row].settings;
                let full = full_semitones(editor.host, &settings);
                editor.change_step(
                    cursor,
                    |step| match (shown, settings.kind, scale) {
                        (StepValue::Pitch, RowKind::Note { note, fixed: false }, Some(scale)) => {
                            let next = scale.next(step.note(note), delta > 0);
                            step.pitch = (i16::from(next) - i16::from(note)) as i8;
                        }
                        _ => shown.change(step, delta),
                    },
                    |step| {
                        step.on = true;
                        shown_param.change(full, step, delta);
                    },
                );
            }
            PatternKey::Lengthen(delta) => {
                editor.change_step(cursor, |step| StepValue::Length.change(step, delta), |_| {});
            }
            PatternKey::Slide => editor.change_step(
                cursor,
                |step| step.slide = !step.slide,
                |step| {
                    step.on = true;
                    step.glide = !step.glide;
                },
            ),
            PatternKey::Mute => editor.change_row(cursor.row, |row| row.muted = !row.muted),
            PatternKey::Copy => {
                self.copied = Some(match &editor.pattern().rows[cursor.row].steps {
                    RowSteps::Notes(steps) => CopiedStep::Note(steps[cursor.step]),
                    RowSteps::Params(steps) => CopiedStep::Param(steps[cursor.step]),
                });
                // The clipboard must hold something, or the window system
                // reports no paste.
                copied = Some(format!("Noctum step {}", cursor.step + 1));
            }
            PatternKey::Paste => match self.copied {
                // A step fits only rows of its own kind.
                Some(CopiedStep::Note(copied)) => {
                    editor.change_step(cursor, |step| *step = copied, |_| {});
                }
                Some(CopiedStep::Param(copied)) => {
                    editor.change_step(cursor, |_| {}, |step| *step = copied);
                }
                None => {}
            },
            PatternKey::Pattern(_) | PatternKey::Record | PatternKey::Rest | PatternKey::Tie => {}
        }
        copied
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum CopiedStep {
    Note(NoteStep),
    Param(ParamStep),
}
