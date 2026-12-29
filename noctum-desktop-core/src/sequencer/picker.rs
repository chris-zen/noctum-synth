//! The choice of a layer's pattern in the bar, where the list of patterns is not
//! shown: segmented buttons for a few short names, else a drop-down.

use std::ops::RangeInclusive;

use eframe::egui::{self, TextWrapMode};

use crate::{
    sequencer::{
        SequencerHost,
        list::{BankEditor, PatternMarks, pattern_help, pattern_name},
    },
    widgets::segmented::{segment, segmented},
};

/// Numbers of patterns that can be segments.
const SEGMENTS: RangeInclusive<usize> = 2..=6;
/// Characters that the names of the segments have together at most, so that the
/// segments stay in one line.
const SEGMENT_CHARS: usize = 36;
/// Enough for most names in the drop-down; a longer one widens it.
const WIDTH: f32 = 140.0;

/// The pattern that was clicked, and whether to play it now.
type Choice = Option<(u8, bool)>;

pub(super) fn show(ui: &mut egui::Ui, host: &mut impl SequencerHost, layer: usize) {
    let playing = host
        .playback(layer)
        .pattern
        .map(|position| position.pattern);
    let mut patterns = BankEditor { host, layer };
    let chosen = if fits_segments(&patterns) {
        segments(ui, &patterns, playing)
    } else {
        drop_down(ui, &patterns, playing)
    };
    if let Some((pattern, now)) = chosen {
        patterns.select(pattern, now);
    }
}

fn fits_segments(patterns: &BankEditor<'_, impl SequencerHost>) -> bool {
    let shown = patterns.bank().patterns();
    let chars: usize = shown
        .iter()
        .map(|pattern| pattern_name(patterns.host, pattern).chars().count())
        .sum();
    SEGMENTS.contains(&shown.len()) && chars <= SEGMENT_CHARS
}

fn segments(
    ui: &mut egui::Ui,
    patterns: &BankEditor<'_, impl SequencerHost>,
    playing: Option<u8>,
) -> Choice {
    let selected = patterns.bank().selected_index();
    let mut chosen = None;
    ui.label("Pattern");
    let count = patterns.bank().patterns().len();
    segmented(ui, |ui| {
        for pattern in 0..count as u8 {
            let marks = PatternMarks::new(patterns, pattern, playing);
            let button = egui::Button::selectable(pattern == selected, marks.text);
            let button = segment(ui, button, pattern.into(), count);
            if ui
                .add(button)
                .on_hover_text(pattern_help(marks.waits))
                .clicked()
            {
                chosen = Some((pattern, marks.waits));
            }
        }
    });
    chosen
}

fn drop_down(
    ui: &mut egui::Ui,
    patterns: &BankEditor<'_, impl SequencerHost>,
    playing: Option<u8>,
) -> Choice {
    let selected = patterns.bank().selected_index();
    let current = PatternMarks::new(patterns, selected, playing);
    let help = pattern_help(current.waits);
    let mut chosen = None;
    ui.label("Pattern").on_hover_text(help);
    egui::ComboBox::from_id_salt("sequencer_bar_pattern")
        .width(WIDTH)
        // Without this the name breaks into lines in a bar that wraps.
        .wrap_mode(TextWrapMode::Extend)
        .selected_text(current.text)
        .show_ui(ui, |ui| {
            for pattern in 0..patterns.bank().patterns().len() as u8 {
                let marks = PatternMarks::new(patterns, pattern, playing);
                if ui
                    .selectable_label(pattern == selected, marks.text)
                    .on_hover_text(pattern_help(marks.waits))
                    .clicked()
                {
                    chosen = Some((pattern, marks.waits));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(help);
    chosen
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::{
        Pattern, PatternBank, PatternEdit, PatternName, PatternPosition, RowSettings,
    };

    use crate::sequencer::{
        PatternView, sequencer_control_bar, sequencer_tab, test_host::FakeHost,
    };

    #[test]
    fn choosing_a_segment_selects_its_pattern_for_the_end_of_the_loop() {
        let mut bar = Bar::playing_the_first(3);
        assert_eq!(bar.texts_of_patterns(), ["Empty ▶", "Bass", "Pattern"]);
        bar.click("Bass");
        assert_eq!(bar.host.banks[0].selected_index(), 1);
        assert_eq!(bar.host.played[0], bar.host.banks[0]);
        assert_eq!(bar.texts_of_patterns(), ["Empty ▶", "Bass …", "Pattern"]);
    }

    #[test]
    fn choosing_the_waiting_pattern_again_plays_it_now() {
        let mut bar = Bar::playing_the_first(3);
        bar.click("Bass");
        bar.click("Bass …");
        // Only an edit to play now is sent for the selected pattern.
        assert_eq!(bar.host.sent, 2);
    }

    #[test]
    fn many_patterns_are_chosen_from_a_drop_down() {
        let mut bar = Bar::playing_the_first(7);
        assert_eq!(bar.texts_of_patterns(), ["Empty ▶"]);
        bar.click("Empty ▶");
        bar.click("Bass");
        assert_eq!(bar.host.banks[0].selected_index(), 1);
        assert_eq!(bar.texts_of_patterns(), ["Bass …"]);
    }

    #[test]
    fn long_names_are_chosen_from_a_drop_down() {
        let mut bar = Bar::playing_the_first(3);
        let long = PatternName::new("A name too long for segments ...");
        for pattern in 1..3 {
            bar.host.banks[0].get_mut(pattern).unwrap().name = long;
        }
        assert_eq!(bar.texts_of_patterns(), ["Empty ▶"]);
    }

    #[test]
    fn the_bar_of_the_sequencer_tab_has_no_picker() {
        let ctx = egui::Context::default();
        let mut view = PatternView::default();
        let mut host = FakeHost::default();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            sequencer_tab(ui, &mut view, &mut host, 0);
        });
        // The name of the only pattern is on its tile alone.
        let names = texts(&output)
            .into_iter()
            .filter(|(text, _)| text == "Empty");
        assert_eq!(names.count(), 1);
    }

    /// The bar as a page other than the Sequencer tab has it.
    struct Bar {
        ctx: egui::Context,
        view: PatternView,
        host: FakeHost,
    }

    impl Bar {
        /// An empty pattern that plays, one with a name, and then ones with a
        /// row, `count` in all.
        fn playing_the_first(count: usize) -> Self {
            let mut row = Pattern::default();
            row.apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::for_note(36),
            });
            let mut named = row.clone();
            named.name = PatternName::new("Bass");
            let mut host = FakeHost::default();
            let patterns = [Pattern::default(), named]
                .into_iter()
                .chain(std::iter::repeat(row));
            host.banks[0] = PatternBank::from_patterns(patterns.take(count), 0);
            host.played = host.banks.clone();
            host.playback[0].pattern = Some(PatternPosition::default());
            Self {
                ctx: egui::Context::default(),
                view: PatternView::default(),
                host,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Vec<(String, egui::Rect)> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let output = self.ctx.run_ui(input, |ui| {
                sequencer_control_bar(ui, &mut self.view, &mut self.host, 0);
            });
            texts(&output)
        }

        /// What the picker and its open list say of patterns.
        fn texts_of_patterns(&mut self) -> Vec<String> {
            self.frame(Vec::new());
            self.frame(Vec::new())
                .into_iter()
                .map(|(text, _)| text)
                .filter(|text| {
                    ["Empty", "Bass", "Pattern"]
                        .iter()
                        .any(|name| text.starts_with(name))
                })
                // The label of the picker.
                .skip(1)
                .collect()
        }

        fn click(&mut self, label: &str) {
            self.frame(Vec::new());
            let shown = self.frame(Vec::new());
            // An entry of an open list comes after the closed box.
            let found = shown.iter().rev().find(|(text, _)| text == label);
            let pos = found.expect(label).1.center();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos), button(true)]);
            self.frame(vec![button(false)]);
        }
    }

    /// Everything written in a frame, with where.
    fn texts(output: &egui::FullOutput) -> Vec<(String, egui::Rect)> {
        output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    text.galley.rect.translate(text.pos.to_vec2()),
                )),
                _ => None,
            })
            .collect()
    }
}
