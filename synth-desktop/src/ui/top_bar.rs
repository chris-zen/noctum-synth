//! The bar at the top, and the row under it with what plays.

use eframe::egui;

use synth_desktop_core::{
    computer_keyboard::ComputerKeyboard,
    host::{HostState, Tab},
    widgets::master::{INLINE_KNOB_HEIGHT, master_volume},
};

use crate::ui::{keyboard::keyboard_selector, source::source_selector};

const MASTER_CLUSTER_WIDTH: f32 = 265.0;

/// What the user did that the instrument must hear of.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub stop_all: bool,
    pub master_volume: bool,
    pub source: bool,
}

pub fn tab_bar(ui: &mut egui::Ui, active_tab: &mut Tab) {
    egui::Panel::top("tab_bar").show_inside(ui, |ui| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.selectable_value(active_tab, Tab::Sound, "Parameters");
            ui.selectable_value(active_tab, Tab::Sequencer, "Sequencer");
            ui.selectable_value(active_tab, Tab::Settings, "Settings");
        });
        ui.add_space(4.0);
    });
}

pub fn command_row(
    ui: &mut egui::Ui,
    host: &mut HostState,
    analysis_open: &mut bool,
    keyboard: &mut ComputerKeyboard,
) -> Used {
    let mut used = Used::default();
    let row_height = ui.spacing().interact_size.y.max(INLINE_KNOB_HEIGHT);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row_height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if ui.button("Analysis").clicked() {
                *analysis_open = !*analysis_open;
            }

            ui.separator();

            used.stop_all = ui.button("Stop All").clicked();

            ui.separator();

            keyboard_selector(ui, keyboard);

            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space((ui.available_width() - MASTER_CLUSTER_WIDTH).max(0.0));
            ui.allocate_ui_with_layout(
                egui::vec2(MASTER_CLUSTER_WIDTH, row_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let edit_id = egui::Id::new("knob_txt_master_volume");
                    used.master_volume =
                        master_volume(ui, "Master", &mut host.master_volume, edit_id);
                    used.source = source_selector(ui, &mut host.monitor);
                },
            );
        },
    );
    used
}
