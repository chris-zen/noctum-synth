use eframe::egui;

use synth_prophet::rev2::{LayerPatch, ParamId};

use crate::{engine::SynthEngineControl, ui::widgets::KNOB_SIZE};

pub(crate) const CONTROL_CELL_W: f32 = 46.0;
pub(crate) const CONTROL_CELL_H: f32 = 64.0;
pub(crate) const CONTROL_GAP: f32 = 12.0;

#[derive(Clone, Copy)]
pub(crate) enum ModulePanelPart {
    HeaderRight,
    Contents,
}

pub(crate) fn module_panel(
    ui: &mut egui::Ui,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let mut add_contents = Some(add_contents);
    module_panel_with_header(ui, title, 0.0, |part, ui| {
        if matches!(part, ModulePanelPart::Contents)
            && let Some(add) = add_contents.take()
        {
            add(ui);
        }
    });
}

pub(crate) fn module_panel_with_header(
    ui: &mut egui::Ui,
    title: &str,
    min_height: f32,
    mut add: impl FnMut(ModulePanelPart, &mut egui::Ui),
) -> f32 {
    let horizontal_margin = 10;
    let top_margin = 8.0;
    let bottom_margin = 8.0;
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke.width * 2.0;
    let mut pad_added = 0.0_f32;

    let response = egui::Frame::group(ui.style())
        .inner_margin(egui::Margin {
            left: horizontal_margin,
            right: horizontal_margin,
            top: top_margin as i8,
            bottom: bottom_margin as i8,
        })
        .show(ui, |ui| {
            let y0 = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(egui::RichText::new(title).strong()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    add(ModulePanelPart::HeaderRight, ui);
                });
            });
            ui.add_space(4.0);
            ui.add(
                egui::Separator::default()
                    .horizontal()
                    .grow(horizontal_margin as f32),
            );
            ui.add_space(12.0);
            add(ModulePanelPart::Contents, ui);

            if min_height > 0.0 {
                let bottom = y0 + min_height - top_margin - bottom_margin - stroke;
                pad_added = (bottom - ui.min_rect().bottom()).max(0.0);
                ui.expand_to_include_y(bottom);
            }
        })
        .response;

    (response.rect.height() - pad_added).max(0.0)
}

pub(crate) fn equal_height_columns(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    n: usize,
    add_contents: impl FnOnce(&mut [egui::Ui], f32) -> f32,
) {
    equal_height(ui, id, |ui, min_height| {
        ui.columns(n, |columns| add_contents(columns, min_height))
    });
}

/// Like [`equal_height_columns`], for panels that set their own widths.
pub(crate) fn equal_height_row(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    add_contents: impl FnOnce(&mut egui::Ui, f32) -> f32,
) {
    equal_height(ui, id, |ui, min_height| {
        ui.horizontal_top(|ui| add_contents(ui, min_height)).inner
    });
}

/// Gives the panels the height the tallest one needed in the previous frame.
fn equal_height(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    add_contents: impl FnOnce(&mut egui::Ui, f32) -> f32,
) {
    let row_id = ui.id().with(("equal_height_row", id));
    let target_height = ui
        .ctx()
        .memory(|mem| mem.data.get_temp::<f32>(row_id))
        .unwrap_or(0.0);

    let measured_height = add_contents(ui, target_height);

    ui.ctx()
        .memory_mut(|mem| mem.data.insert_temp(row_id, measured_height.ceil()));
}

pub(crate) fn module_panel_with_width(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    min_height: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) -> f32 {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            let mut add_contents = Some(add_contents);
            module_panel_with_header(ui, title, min_height, |part, ui| {
                if matches!(part, ModulePanelPart::Contents)
                    && let Some(add) = add_contents.take()
                {
                    add(ui);
                }
            })
        },
    )
    .inner
}

pub(crate) fn fixed_panel_scroll(
    ui: &mut egui::Ui,
    id: &'static str,
    min_width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::ScrollArea::horizontal()
        .id_salt(id)
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .scroll_source(egui::containers::scroll_area::ScrollSource {
            scroll_bar: false,
            drag: true,
            mouse_wheel: false,
        })
        .show(ui, |ui| {
            ui.set_min_width(min_width);
            add_contents(ui);
        });
}

/// Two rows of controls, or the same two side by side when `single_row`.
pub(crate) fn control_rows(
    ui: &mut egui::Ui,
    single_row: bool,
    mut add_row: impl FnMut(&mut egui::Ui, usize),
) {
    let layout = if single_row {
        egui::Layout::left_to_right(egui::Align::Min)
    } else {
        egui::Layout::top_down(egui::Align::Min)
    };
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing.x = CONTROL_GAP;
        ui.horizontal(|ui| add_row(ui, 0));
        if !single_row {
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| add_row(ui, 1));
    });
}

pub(crate) fn control_cell(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(CONTROL_CELL_W, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        add_contents,
    );
}

pub(crate) fn strong_label(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(36.0, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), KNOB_SIZE),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(egui::RichText::new(text).strong());
                },
            );
        },
    );
}

pub(crate) fn apply_param(
    layer: &mut LayerPatch,
    engine: &SynthEngineControl,
    param: ParamId,
    value: f32,
) {
    layer.set_param(param, value);
    engine.set_param(param, value);
}
