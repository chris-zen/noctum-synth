//! The drop-down in the bar that chooses the pattern of a layer, where the list
//! of patterns is not shown.

use eframe::egui::{self, TextWrapMode};

use crate::sequencer::{
    SequencerHost,
    list::{BankEditor, PatternMarks, pattern_help},
};

/// Enough for most names; a longer one widens it.
const WIDTH: f32 = 140.0;

pub(super) fn show(ui: &mut egui::Ui, host: &mut impl SequencerHost, layer: usize) {
    let playing = host
        .playback(layer)
        .pattern
        .map(|position| position.pattern);
    let mut patterns = BankEditor { host, layer };
    let selected = patterns.bank().selected_index();
    let current = PatternMarks::new(&patterns, selected, playing);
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
                let marks = PatternMarks::new(&patterns, pattern, playing);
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
    if let Some((pattern, now)) = chosen {
        patterns.select(pattern, now);
    }
}

#[cfg(test)]
mod tests {
    use synth_core::sequencer::{
        Pattern, PatternBank, PatternEdit, PatternName, PatternPosition, RowSettings,
    };

    use crate::sequencer::{
        PatternView, sequencer_control_bar, sequencer_tab, test_host::FakeHost,
    };

    #[test]
    fn choosing_a_pattern_selects_it_for_the_end_of_the_loop() {
        let mut bar = Bar::playing_the_first();
        assert_eq!(bar.texts_of_patterns(), ["Empty ▶"]);
        bar.click("Empty ▶");
        assert_eq!(
            bar.texts_of_patterns(),
            ["Empty ▶", "Empty ▶", "Bass", "Pattern"]
        );
        bar.click("Bass");
        assert_eq!(bar.host.banks[0].selected_index(), 1);
        assert_eq!(bar.host.played[0], bar.host.banks[0]);
        assert_eq!(bar.texts_of_patterns(), ["Bass …"]);
    }

    #[test]
    fn choosing_the_waiting_pattern_again_plays_it_now() {
        let mut bar = Bar::playing_the_first();
        bar.click("Empty ▶");
        bar.click("Bass");
        bar.click("Bass …");
        // The list's entry comes after the closed box.
        bar.click_last("Bass …");
        // Only an edit to play now is sent for the selected pattern.
        assert_eq!(bar.host.sent, 2);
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
        /// An empty pattern that plays, one with a name and one with a row.
        fn playing_the_first() -> Self {
            let mut row = Pattern::default();
            row.apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::for_note(36),
            });
            let mut named = row.clone();
            named.name = PatternName::new("Bass");
            let mut host = FakeHost::default();
            host.banks[0] = PatternBank::from_patterns([Pattern::default(), named, row], 0);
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

        /// What the picker and its open list say.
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
            self.click_nth(label, false);
        }

        fn click_last(&mut self, label: &str) {
            self.click_nth(label, true);
        }

        fn click_nth(&mut self, label: &str, last: bool) {
            self.frame(Vec::new());
            let shown = self.frame(Vec::new());
            let mut matching = shown.iter().filter(|(text, _)| text == label);
            let found = if last {
                matching.next_back()
            } else {
                matching.next()
            };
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
