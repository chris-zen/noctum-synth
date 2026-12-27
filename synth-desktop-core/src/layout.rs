//! Module frames, rows of panels of equal height, and the cells that controls
//! sit in.

use eframe::egui;

use crate::widgets::KNOB_SIZE;

pub const CONTROL_CELL_W: f32 = 46.0;
pub const CONTROL_CELL_H: f32 = 64.0;
pub const CONTROL_GAP: f32 = 12.0;
/// From this width of a page on, two modules fit side by side.
pub const WIDE_LAYOUT_MIN_WIDTH: f32 = 860.0;
pub const ARP_PANEL_WIDTH: f32 = 260.0;

#[derive(Clone, Copy)]
pub enum ModulePanelPart {
    HeaderRight,
    Contents,
}

pub fn module_panel(ui: &mut egui::Ui, title: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    let mut add_contents = Some(add_contents);
    module_panel_with_header(ui, title, 0.0, |part, ui| {
        if matches!(part, ModulePanelPart::Contents)
            && let Some(add) = add_contents.take()
        {
            add(ui);
        }
    });
}

pub fn module_panel_with_header(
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

/// Two modules side by side with equal heights, or one over the other in a narrow
/// window. `add` draws the module 0 or 1.
pub fn module_pair(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    titles: [&str; 2],
    mut add: impl FnMut(usize, ModulePanelPart, &mut egui::Ui),
) {
    if ui.available_width() >= WIDE_LAYOUT_MIN_WIDTH {
        equal_height_columns(ui, id, 2, |columns, min_height| {
            let mut height = 0.0_f32;
            for (index, column) in columns.iter_mut().enumerate() {
                let module =
                    module_panel_with_header(column, titles[index], min_height, |part, ui| {
                        add(index, part, ui);
                    });
                height = height.max(module);
            }
            height
        });
    } else {
        for (index, title) in titles.into_iter().enumerate() {
            if index > 0 {
                ui.add_space(8.0);
            }
            module_panel_with_header(ui, title, 0.0, |part, ui| add(index, part, ui));
        }
    }
}

/// The modules that close a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosingModule {
    Arpeggiator,
    Effects,
    /// What is left of the instrument, under a title of its own.
    Last,
}

/// The arpeggiator, the effects and a last module of `last_width`, on one row of
/// equal heights, or one over the other in a narrow window. `add` draws each, and is
/// told whether the module has the whole width.
pub fn closing_row(
    ui: &mut egui::Ui,
    last_title: &str,
    last_width: f32,
    mut add: impl FnMut(ClosingModule, &mut egui::Ui, bool),
) {
    // Room for the effects as wide as the arpeggiator.
    if ui.available_width() >= 2.0 * ARP_PANEL_WIDTH + last_width + 16.0 {
        equal_height_row(ui, "closing_row", |ui, min_height| {
            let spacing = ui.spacing().item_spacing.x;
            let effects_width = ui.available_width() - ARP_PANEL_WIDTH - last_width - 2.0 * spacing;
            let mut height = 0.0_f32;
            for (module, width, title) in [
                (ClosingModule::Arpeggiator, ARP_PANEL_WIDTH, "Arpeggiator"),
                (ClosingModule::Effects, effects_width, "Effects"),
                (ClosingModule::Last, last_width, last_title),
            ] {
                let drawn = module_panel_with_width(ui, width, title, min_height, |ui| {
                    add(module, ui, false);
                });
                height = height.max(drawn);
            }
            height
        });
    } else {
        module_panel(ui, "Arpeggiator", |ui| {
            add(ClosingModule::Arpeggiator, ui, true);
        });
        ui.add_space(8.0);
        module_panel(ui, "Effects", |ui| add(ClosingModule::Effects, ui, true));
        ui.add_space(8.0);
        module_panel(ui, last_title, |ui| add(ClosingModule::Last, ui, true));
    }
}

pub fn equal_height_columns(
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
pub fn equal_height_row(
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

pub fn module_panel_with_width(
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

pub fn fixed_panel_scroll(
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
pub fn control_rows(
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

pub fn control_cell(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    control_cell_sized(ui, CONTROL_CELL_W, add_contents);
}

/// [`control_cell`] for a knob whose name needs `width`.
pub fn control_cell_sized(ui: &mut egui::Ui, width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        add_contents,
    );
}

/// A bold name beside a row of controls, level with their knobs.
pub fn strong_label(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(36.0, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Center),
        |ui| level_with_knobs(ui, text),
    );
}

/// [`strong_label`] in a column of `width`, so that the controls of rows with
/// names of different lengths line up.
pub fn strong_label_column(ui: &mut egui::Ui, width: f32, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, CONTROL_CELL_H),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_min_width(width);
            level_with_knobs(ui, text);
        },
    );
}

fn level_with_knobs(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), KNOB_SIZE),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(egui::RichText::new(text).strong());
        },
    );
}
