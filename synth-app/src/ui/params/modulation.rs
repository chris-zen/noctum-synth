use eframe::egui;

use synth_core::prophet_rev2::{
    DedicatedModSource, LayerPatch, ModDestination, ModRoute, ModSource,
};

use crate::{
    engine::SynthEngineControl,
    ui::{
        params::{
            layout::{ModulePanelPart, fixed_panel_scroll, module_panel_with_header},
            state::ParamsState,
        },
        widgets::framed_selectable,
    },
};

const MOD_MATRIX_PANEL_WIDTH: f32 = 760.0;
const MOD_MATRIX_EXPANDED_ID: &str = "mod_matrix_expanded";
const MOD_DEDICATED_LABEL_WIDTH: f32 = 110.0;
const MOD_SLOT_BUTTON_SIZE: egui::Vec2 = egui::vec2(28.0, 26.0);

pub(crate) fn modulation_matrix_panel(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    module_panel_with_header(ui, "Modulation Matrix", 0.0, |part, ui| match part {
        ModulePanelPart::HeaderRight => {
            let expanded_id = egui::Id::new(MOD_MATRIX_EXPANDED_ID);
            let expanded = ui.data(|data| data.get_temp::<bool>(expanded_id).unwrap_or(false));
            let chevron = if expanded { "▼" } else { "▶" };
            if ui
                .small_button(chevron)
                .on_hover_text(if expanded { "Collapse" } else { "Expand" })
                .clicked()
            {
                ui.data_mut(|data| {
                    let current = data.get_temp::<bool>(expanded_id).unwrap_or(false);
                    data.insert_temp(expanded_id, !current);
                });
            }
        }
        ModulePanelPart::Contents => {
            let expanded = ui.data(|data| {
                data.get_temp::<bool>(egui::Id::new(MOD_MATRIX_EXPANDED_ID))
                    .unwrap_or(false)
            });
            if expanded {
                modulation_matrix_module_expanded(ui, layer, engine);
            } else {
                modulation_matrix_module_collapsed(ui, state, layer, engine);
            }
        }
    });
}

fn modulation_matrix_module_collapsed(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "mod_matrix_scroll", MOD_MATRIX_PANEL_WIDTH, |ui| {
        ui.horizontal(|ui| {
            for index in 0..8 {
                mod_route_button(ui, state, layer, index, &(index + 1).to_string());
            }
            ui.separator();
            for (index, source) in DedicatedModSource::ALL.iter().enumerate() {
                mod_route_button(ui, state, layer, 8 + index, source.name());
            }
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let selected = state.selected_mod_route.min(12);
            state.selected_mod_route = selected;

            if selected < 8 {
                free_mod_route_row(ui, layer, engine, selected, false);
            } else {
                dedicated_mod_route_row(ui, layer, engine, selected - 8, false);
            }
        });
        ui.add_space(6.0);
    });
}

fn modulation_matrix_module_expanded(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
) {
    fixed_panel_scroll(ui, "mod_matrix_scroll", MOD_MATRIX_PANEL_WIDTH, |ui| {
        for index in 0..8 {
            ui.horizontal(|ui| {
                free_mod_route_row(ui, layer, engine, index, true);
            });
            ui.add_space(4.0);
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);
        for index in 0..DedicatedModSource::ALL.len() {
            ui.horizontal(|ui| {
                dedicated_mod_route_row(ui, layer, engine, index, true);
            });
            ui.add_space(4.0);
        }
        ui.add_space(6.0);
    });
}

fn mod_route_button(
    ui: &mut egui::Ui,
    state: &mut ParamsState,
    layer: &LayerPatch,
    route_index: usize,
    label: &str,
) {
    let selected = state.selected_mod_route == route_index;
    let enabled = if route_index < 8 {
        layer.mod_matrix.free_slots[route_index].enabled
    } else {
        layer.mod_matrix.dedicated[route_index - 8].enabled
    };

    let mut button = egui::Button::selectable(selected, label).frame_when_inactive(true);
    if enabled && !selected {
        button = button.fill(egui::Color32::from_rgb(0, 55, 90));
    }

    let response = if route_index < 8 {
        ui.add_sized(MOD_SLOT_BUTTON_SIZE, button)
    } else {
        ui.add(button.min_size(egui::vec2(0.0, MOD_SLOT_BUTTON_SIZE.y)))
    };
    if response.clicked() {
        state.selected_mod_route = route_index;
    }
}

fn free_mod_route_row(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    index: usize,
    expanded: bool,
) {
    let mut changed = false;
    if expanded {
        changed |= mod_slot_label_button(ui, layer, index);
        ui.add_space(8.0);
    } else if framed_selectable(ui, layer.mod_matrix.free_slots[index].enabled, "Enabled").clicked()
    {
        layer.mod_matrix.free_slots[index].enabled = !layer.mod_matrix.free_slots[index].enabled;
        changed = true;
    }

    if !expanded {
        ui.add_space(8.0);
    }
    if mod_source_combo(
        ui,
        ("mod_source", index),
        &mut layer.mod_matrix.free_slots[index].source,
        true,
    ) {
        changed = true;
    }
    ui.add_space(8.0);
    if mod_destination_combo(
        ui,
        ("mod_destination", index),
        &mut layer.mod_matrix.free_slots[index].destination,
    ) {
        changed = true;
    }
    ui.add_space(8.0);
    changed |= mod_amount_control(ui, &mut layer.mod_matrix.free_slots[index].amount);

    if changed {
        send_free_mod_route(layer, engine, index);
    }
}

fn dedicated_mod_route_row(
    ui: &mut egui::Ui,
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    index: usize,
    expanded: bool,
) {
    let mut changed = false;
    if expanded {
        changed |= dedicated_slot_label_button(ui, layer, index);
        ui.add_space(8.0);
    } else if framed_selectable(ui, layer.mod_matrix.dedicated[index].enabled, "Enabled").clicked()
    {
        layer.mod_matrix.dedicated[index].enabled = !layer.mod_matrix.dedicated[index].enabled;
        changed = true;
    }

    if !expanded {
        ui.add_space(8.0);
    }
    fixed_mod_source_field(ui, DedicatedModSource::ALL[index].name());
    ui.add_space(8.0);
    if mod_destination_combo(
        ui,
        ("dedicated_mod_destination", index),
        &mut layer.mod_matrix.dedicated[index].destination,
    ) {
        changed = true;
    }
    ui.add_space(8.0);
    changed |= mod_amount_control(ui, &mut layer.mod_matrix.dedicated[index].amount);

    if changed {
        send_dedicated_mod_route(layer, engine, index);
    }
}

fn mod_slot_label_button(ui: &mut egui::Ui, layer: &mut LayerPatch, index: usize) -> bool {
    let enabled = layer.mod_matrix.free_slots[index].enabled;
    let mut button = egui::Button::new((index + 1).to_string()).frame_when_inactive(true);
    if enabled {
        button = button.fill(egui::Color32::from_rgb(0, 55, 90));
    }
    if ui
        .add_sized(MOD_SLOT_BUTTON_SIZE, button)
        .on_hover_text("Toggle enabled")
        .clicked()
    {
        layer.mod_matrix.free_slots[index].enabled = !enabled;
        return true;
    }
    false
}
fn dedicated_slot_label_button(ui: &mut egui::Ui, layer: &mut LayerPatch, index: usize) -> bool {
    let enabled = layer.mod_matrix.dedicated[index].enabled;
    let label = DedicatedModSource::ALL[index].name();
    let mut button = egui::Button::new(label).frame_when_inactive(true);
    if enabled {
        button = button.fill(egui::Color32::from_rgb(0, 55, 90));
    }
    if ui
        .add_sized(
            egui::vec2(MOD_DEDICATED_LABEL_WIDTH, MOD_SLOT_BUTTON_SIZE.y),
            button,
        )
        .on_hover_text("Toggle enabled")
        .clicked()
    {
        layer.mod_matrix.dedicated[index].enabled = !enabled;
        return true;
    }
    false
}
fn mod_source_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    source: &mut ModSource,
    enabled: bool,
) -> bool {
    let mut changed = false;
    ui.add_enabled_ui(enabled, |ui| {
        egui::ComboBox::from_id_salt(id)
            .width(150.0)
            .selected_text(source.name())
            .show_ui(ui, |ui| {
                for option in ModSource::ALL {
                    if ui
                        .selectable_label(*source == option, option.name())
                        .clicked()
                    {
                        *source = option;
                        changed = true;
                        ui.close();
                    }
                }
            });
    });
    changed
}

fn fixed_mod_source_field(ui: &mut egui::Ui, label: &str) {
    ui.add_enabled_ui(false, |ui| {
        egui::ComboBox::from_id_salt(("dedicated_mod_source", label))
            .width(150.0)
            .selected_text(label)
            .show_ui(ui, |_| {});
    });
}

fn mod_destination_combo(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    destination: &mut ModDestination,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id)
        .width(180.0)
        .selected_text(destination.name())
        .show_ui(ui, |ui| {
            for option in ModDestination::ALL {
                if ui
                    .selectable_label(*destination == option, option.name())
                    .clicked()
                {
                    *destination = option;
                    changed = true;
                    ui.close();
                }
            }
        });
    changed
}

fn mod_amount_control(ui: &mut egui::Ui, amount: &mut f32) -> bool {
    ui.horizontal(|ui| {
        ui.label("Amount");
        ui.add(
            egui::DragValue::new(amount)
                .range(-1.0..=1.0)
                .speed(0.01)
                .fixed_decimals(2),
        )
        .changed()
    })
    .inner
}

fn send_free_mod_route(layer: &mut LayerPatch, engine: &SynthEngineControl, index: usize) {
    let slot = layer.mod_matrix.free_slots[index];
    let route = ModRoute::Free(index);
    layer.set_modulation(
        route,
        slot.enabled,
        slot.source,
        slot.destination,
        slot.amount,
    );
    engine.set_modulation(
        route,
        slot.enabled,
        slot.source,
        slot.destination,
        slot.amount,
    );
}

fn send_dedicated_mod_route(layer: &mut LayerPatch, engine: &SynthEngineControl, index: usize) {
    let dedicated = DedicatedModSource::ALL[index];
    let route = ModRoute::Dedicated(dedicated);
    let slot = layer.mod_matrix.dedicated[index];
    let source = dedicated.source();
    layer.set_modulation(route, slot.enabled, source, slot.destination, slot.amount);
    engine.set_modulation(route, slot.enabled, source, slot.destination, slot.amount);
}
