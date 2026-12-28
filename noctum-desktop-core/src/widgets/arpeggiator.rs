//! Where the controls of an arpeggiator sit, so that they are at the same place in
//! every instrument. What is in each cell is the instrument's.

use eframe::egui;

use crate::layout::{
    CONTROL_CELL_H, CONTROL_CELL_W, CONTROL_GAP, control_cell, control_rows, fixed_panel_scroll,
};

/// The toggles under On and Hold.
pub const TOGGLE_SIZE: egui::Vec2 = egui::vec2(46.0, 22.0);
/// A toggle as wide as the column of lists.
pub const WIDE_TOGGLE_SIZE: egui::Vec2 = egui::vec2(CHOICES_W, 22.0);

const CHOICES_W: f32 = 120.0;

/// Two rows of three: On, Range, Choices over Hold, Repeats, Switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArpCell {
    On,
    Range,
    /// Lists, such as the order of the notes.
    Choices,
    Hold,
    Repeats,
    /// Wide toggles, such as Relatch.
    Switches,
}

/// Draws the cells, in one row when `single_row`. `add` fills each.
pub fn arpeggiator_rows(
    ui: &mut egui::Ui,
    single_row: bool,
    mut add: impl FnMut(ArpCell, &mut egui::Ui),
) {
    let width = 2.0 * CONTROL_CELL_W + CHOICES_W + 2.0 * CONTROL_GAP;
    let width = if single_row {
        2.0 * width + CONTROL_GAP
    } else {
        width
    };

    fixed_panel_scroll(ui, "arp_scroll", width, |ui| {
        control_rows(ui, single_row, |ui, row| {
            let [first, second, column] = if row == 0 {
                [ArpCell::On, ArpCell::Range, ArpCell::Choices]
            } else {
                [ArpCell::Hold, ArpCell::Repeats, ArpCell::Switches]
            };
            control_cell(ui, |ui| add(first, ui));
            control_cell(ui, |ui| add(second, ui));
            ui.allocate_ui_with_layout(
                egui::vec2(CHOICES_W, CONTROL_CELL_H),
                egui::Layout::top_down(egui::Align::Min),
                |ui| add(column, ui),
            );
        });
    });
}
