//! The layers of a sound that has several: which one is edited, and where on the
//! keys and in the mix each of them is.

use eframe::egui;

use crate::widgets::segmented::{segment, segmented};

use crate::note_name::NoteNaming;

/// Where one layer is played.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerZone {
    pub low: u8,
    pub high: u8,
    /// MIDI channel from 1 to 16, or 0 for every channel.
    pub channel: u8,
    pub level: f32,
    /// From -1 left to 1 right.
    pub pan: f32,
    pub transpose: i8,
}

/// What the user did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct LayerStripResponse {
    /// Another number of layers.
    pub count: Option<usize>,
    /// Another layer to edit.
    pub select: Option<usize>,
    /// A sound to give to a layer, by its place in the list.
    pub load: Option<(usize, usize)>,
}

/// The buttons that choose the edited layer, numbered from 1.
pub fn layer_tabs(ui: &mut egui::Ui, count: usize, edit: usize) -> Option<usize> {
    let mut selected = None;
    segmented(ui, |ui| {
        for layer in 0..count {
            let button = egui::Button::selectable(layer == edit, format!("Layer {}", layer + 1));
            if ui.add(segment(ui, button, layer, count)).clicked() && layer != edit {
                selected = Some(layer);
            }
        }
    });
    selected
}

/// Draws the count, and with several layers a row for each with its zone, which this
/// changes in place. `counts` are the numbers of layers to choose from, `sounds` what a
/// layer can be given, and `transpose` the semitones it may move either way.
pub fn layer_strip(
    ui: &mut egui::Ui,
    counts: &[usize],
    zones: &mut [LayerZone],
    edit: usize,
    sounds: &[String],
    transpose: i8,
) -> LayerStripResponse {
    let mut response = LayerStripResponse::default();
    let count = zones.len();
    let width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width((width - 20.0).max(0.0));
            ui.horizontal_wrapped(|ui| {
                ui.strong("Layers");
                segmented(ui, |ui| {
                    for (index, &choice) in counts.iter().enumerate() {
                        let button = egui::Button::selectable(choice == count, choice.to_string());
                        let button = segment(ui, button, index, counts.len());
                        if ui.add(button).clicked() && choice != count {
                            response.count = Some(choice);
                        }
                    }
                });
            });
            if count < 2 {
                return;
            }
            egui::Grid::new("layer_zones")
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    for heading in [
                        "Edit",
                        "Keys",
                        "",
                        "Channel",
                        "Level",
                        "Pan",
                        "Transpose",
                        "",
                    ] {
                        ui.weak(heading);
                    }
                    ui.end_row();
                    for (index, zone) in zones.iter_mut().enumerate() {
                        let name = format!("Layer {}", index + 1);
                        if ui.selectable_label(index == edit, name).clicked() && index != edit {
                            response.select = Some(index);
                        }
                        note(ui, &mut zone.low);
                        note(ui, &mut zone.high);
                        channel(ui, index, &mut zone.channel);
                        ui.add(egui::Slider::new(&mut zone.level, 0.0..=1.0).fixed_decimals(2));
                        ui.add(egui::Slider::new(&mut zone.pan, -1.0..=1.0).fixed_decimals(2));
                        let range = -transpose..=transpose;
                        ui.add(egui::DragValue::new(&mut zone.transpose).range(range));
                        ui.menu_button("Sound…", |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(320.0)
                                .show(ui, |ui| {
                                    for (sound, name) in sounds.iter().enumerate() {
                                        if ui.button(name).clicked() {
                                            response.load = Some((index, sound));
                                            ui.close();
                                        }
                                    }
                                });
                        });
                        ui.end_row();
                    }
                });
        });
    response
}

/// A key, dragged by its MIDI number and shown by its name.
fn note(ui: &mut egui::Ui, note: &mut u8) {
    let name = |value: f64| NoteNaming::Keyboard.name(value as i32).to_string();
    ui.add(
        egui::DragValue::new(note)
            .range(0..=127)
            .speed(0.25)
            .custom_formatter(move |value, _| name(value))
            .custom_parser(|text| {
                crate::mcp::notes::parse_note_name(text)
                    .ok()
                    .map(f64::from)
                    .or_else(|| text.trim().parse().ok())
            }),
    );
}

fn channel(ui: &mut egui::Ui, layer: usize, channel: &mut u8) {
    let name = |channel: u8| match channel {
        0 => "All".to_owned(),
        channel => channel.to_string(),
    };
    egui::ComboBox::from_id_salt(("layer_channel", layer))
        .width(56.0)
        .selected_text(name(*channel))
        .show_ui(ui, |ui| {
            for choice in 0..=16 {
                ui.selectable_value(channel, choice, name(choice));
            }
        });
}
