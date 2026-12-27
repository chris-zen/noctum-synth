//! The bar with tempo and transport, above the pattern editor and wherever else
//! an instrument wants it, and the space bar that plays and stops.

use eframe::egui;

use synth_core::ClockDivision;

use crate::sequencer::{PatternView, SequencerHost, Tempo, picker};

const TRANSPORT_BUTTON_WIDTH: f32 = 72.0;
const SECTION_LABEL_WIDTH: f32 = 72.0;

pub fn sequencer_control_bar(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    host: &mut impl SequencerHost,
    layer: usize,
) {
    control_bar_with_picker(ui, view, host, layer, true);
}

/// [`sequencer_control_bar`], with or without the drop-down of patterns.
pub(super) fn control_bar_with_picker(
    ui: &mut egui::Ui,
    view: &mut PatternView,
    host: &mut impl SequencerHost,
    layer: usize,
    with_picker: bool,
) {
    control_bar(ui, "Sequencer", |ui| {
        tempo(ui, host, layer);
        arpeggiator_division(ui, host, layer);
        ui.separator();
        let running = host.playback(layer).running;
        let label = if running { "Stop" } else { "Play" };
        let button = egui::Button::new(label).min_size(egui::vec2(TRANSPORT_BUTTON_WIDTH, 0.0));
        if ui.add(button).clicked() {
            play_or_stop(host, layer);
        }
        view.record_button(ui, host, layer);
        if with_picker {
            ui.separator();
            picker::show(ui, host, layer);
        }
        if let Some(notice) = host.notice(layer) {
            ui.separator();
            ui.colored_label(ui.visuals().warn_fg_color, notice.text)
                .on_hover_text(notice.explanation);
        }
    });
}

/// The frame of a bar with tempo: its title, a line, then what `add` draws.
pub fn control_bar(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    let available_width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            // Both margins and both borders, so the bars line up on the right.
            ui.set_min_width((available_width - 22.0).max(0.0));
            ui.horizontal_wrapped(|ui| {
                section_label(ui, title, ui.spacing().interact_size.y);
                ui.separator();
                add(ui);
            });
        });
}

/// Starts the sequencers that play with `layer`, or stops them.
pub fn play_or_stop(host: &mut impl SequencerHost, layer: usize) {
    let running = host.playback(layer).running;
    host.run(layer, !running);
}

/// Removes the space bar from `input` before egui sees it, so that it does not
/// also press the focused button. Returns whether it was pressed.
pub fn take_play_key(input: &mut egui::RawInput) -> bool {
    let mut pressed = false;
    input.events.retain(|event| match event {
        egui::Event::Text(text) => text != " ",
        egui::Event::Key {
            key: egui::Key::Space,
            pressed: true,
            repeat,
            modifiers,
            ..
        } if modifiers.is_none() => {
            pressed |= !repeat;
            false
        }
        _ => true,
    });
    pressed
}

fn tempo(ui: &mut egui::Ui, host: &mut impl SequencerHost, layer: usize) {
    let tempo = host.tempo(layer);
    if let (_, Some(bpm)) = tempo_drag(ui, tempo) {
        host.set_bpm(layer, bpm);
    }
}

/// `BPM` and its number, held while a MIDI clock is followed. Returns it with the
/// tempo the user set, if any.
pub fn tempo_drag(ui: &mut egui::Ui, tempo: Tempo) -> (egui::Response, Option<f32>) {
    ui.label("BPM");
    let Tempo {
        mut bpm,
        follows_clock,
    } = tempo;
    let response = ui.add_enabled(
        !follows_clock,
        egui::DragValue::new(&mut bpm)
            .range(30.0..=250.0)
            .speed(0.5)
            .fixed_decimals(0),
    );
    let set = (!follows_clock && response.changed()).then_some(bpm);
    let response = response.on_hover_text(if follows_clock {
        "Effective BPM estimated from MIDI clock; switch MIDI Clock away from Slave to edit"
    } else {
        "Beats per minute (30–250)"
    });
    (response, set)
}

fn arpeggiator_division(ui: &mut egui::Ui, host: &mut impl SequencerHost, layer: usize) {
    let Some(current) = host.arp_division(layer) else {
        return;
    };
    let help = "Steps of the arpeggiator. Each row of a pattern has its own rate";
    if let Some(division) = division_combo(ui, "Arp Div", help, current).inner {
        host.set_arp_division(layer, division);
    }
}

/// `label` and the length of a clock step. Returns the one the user chose, if any,
/// with the response of the list.
pub fn division_combo(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    current: ClockDivision,
) -> egui::InnerResponse<Option<ClockDivision>> {
    ui.label(label).on_hover_text(help);
    let mut chosen = None;
    let combo = egui::ComboBox::from_id_salt("sequencer_bar_clock_divide")
        .width(72.0)
        .selected_text(current.name())
        .show_ui(ui, |ui| {
            for division in ClockDivision::ALL {
                if ui
                    .selectable_label(current == division, division.name())
                    .clicked()
                {
                    chosen = Some(division);
                    ui.close();
                }
            }
        });
    egui::InnerResponse::new(chosen, combo.response.on_hover_text(help))
}

fn section_label(ui: &mut egui::Ui, label: &str, height: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(SECTION_LABEL_WIDTH, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.strong(label);
        },
    );
}

#[cfg(test)]
mod tests {
    use crate::sequencer::test_host::FakeHost;

    use super::*;

    #[test]
    fn the_space_bar_is_taken_from_the_input_once() {
        let space = |repeat| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: egui::Modifiers::NONE,
        };
        let letter = egui::Event::Text("a".to_owned());
        let mut input = egui::RawInput {
            events: vec![
                space(false),
                egui::Event::Text(" ".to_owned()),
                letter.clone(),
            ],
            ..Default::default()
        };
        assert!(take_play_key(&mut input));
        assert_eq!(input.events, [letter]);

        input.events = vec![space(true)];
        assert!(!take_play_key(&mut input));
        assert!(input.events.is_empty());
    }

    #[test]
    fn an_instrument_without_an_arpeggiator_has_no_division_in_the_bar() {
        let ctx = egui::Context::default();
        let mut view = PatternView::default();
        let mut host = FakeHost::default();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            sequencer_control_bar(ui, &mut view, &mut host, 0);
        });
        let texts: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            [
                "Sequencer",
                "BPM",
                "120",
                "Play",
                "Record",
                "Pattern",
                "Empty"
            ]
        );
    }
}
