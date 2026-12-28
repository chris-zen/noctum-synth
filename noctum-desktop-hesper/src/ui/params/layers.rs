use eframe::egui;

use noctum_hesper::instrument::{LayerId, LayerMode, LayerPlaybackStatus, MAX_SPLIT_POINT, Patch};

use noctum_desktop_core::note_name::NoteNaming;

use crate::engine::SynthEngineControl;

pub(crate) fn layer_control_bar(
    ui: &mut egui::Ui,
    patch: &mut Patch,
    edit_layer: &mut LayerId,
    playback_status: LayerPlaybackStatus,
    engine: &SynthEngineControl,
) -> bool {
    let previous_layer = *edit_layer;
    let available_width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_min_width((available_width - 20.0).max(0.0));
            ui.horizontal_wrapped(|ui| {
                ui.strong("Layers");
                ui.separator();
                ui.label("Mode");
                let multi_mode = engine.multi_mode();
                for (mode, label) in [
                    (LayerMode::Normal, "Normal"),
                    (LayerMode::Stack, "Stack"),
                    (LayerMode::Split, "Split"),
                ] {
                    let button = egui::Button::selectable(patch.mode == mode, label);
                    if ui
                        .add_enabled(multi_mode.is_none(), button)
                        .on_disabled_hover_text("Multi Mode is on in the MIDI settings")
                        .clicked()
                    {
                        patch.mode = mode;
                        engine.set_layer_mode(mode);
                    }
                }
                if let Some(multi_mode) = multi_mode {
                    let [a, b] =
                        [LayerId::A, LayerId::B].map(|layer| multi_mode.channel(layer).number());
                    ui.label(format!("Multi: A on channel {a}, B on {b}"));
                }

                ui.separator();
                ui.label("Edit");
                for (layer, label) in [(LayerId::A, "Layer A"), (LayerId::B, "Layer B")] {
                    if ui
                        .add(egui::Button::selectable(*edit_layer == layer, label))
                        .clicked()
                        && *edit_layer != layer
                    {
                        select_ui_edit_layer(edit_layer, layer);
                        engine.set_edit_layer(layer);
                    }
                }

                ui.separator();
                ui.label("Split");
                let mut split_point = i32::from(patch.split_point);
                let splits = patch.mode == LayerMode::Split && multi_mode.is_none();
                let split = ui.add_enabled_ui(splits, |ui| {
                    ui.add_sized(
                        [140.0, 18.0],
                        egui::Slider::new(&mut split_point, 0..=i32::from(MAX_SPLIT_POINT))
                            .show_value(false)
                            .custom_formatter(|value, _| format_midi_note(value as u8)),
                    )
                });
                let split = split.inner;
                if split.changed() {
                    patch.set_split_point(split_point as u8);
                    engine.set_split_point(patch.split_point);
                }
                split.on_hover_text("Notes below the split point play Layer A; the split note and above play Layer B");
                ui.monospace(format_midi_note(patch.split_point));

                ui.separator();
                let rendering = match playback_status.rendered_mask {
                    0b01 => "A",
                    0b10 => "B",
                    0b11 => "A + B",
                    _ => "--",
                };
                ui.label(format!("Playing {rendering}"));
                if playback_status.degraded {
                    ui.colored_label(ui.visuals().warn_fg_color, "Constrained playback");
                }
            });
        });
    *edit_layer != previous_layer
}

pub(crate) fn layer_index(layer: LayerId) -> usize {
    match layer {
        LayerId::A => 0,
        LayerId::B => 1,
    }
}
fn select_ui_edit_layer(edit_layer: &mut LayerId, next: LayerId) {
    if *edit_layer == next {
        return;
    }
    *edit_layer = next;
}

fn format_midi_note(note: u8) -> String {
    format!("{} ({note})", NoteNaming::Keyboard.name(i32::from(note)))
}

#[cfg(test)]
mod tests {
    use noctum_desktop_core::mcp::notes::parse_note_name;

    use crate::ui::params::layers::format_midi_note;

    #[test]
    fn split_point_label_matches_what_the_tools_read() {
        assert_eq!(format_midi_note(60), "C3 (60)");
        for note in 0..=127 {
            let label = format_midi_note(note);
            let name = label.split(' ').next().unwrap();
            assert_eq!(parse_note_name(name).unwrap(), note);
        }
    }
}
