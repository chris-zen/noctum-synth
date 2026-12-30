//! The Settings page: the panels of the app's settings, and the parts that the
//! panels of an instrument are made of.
//!
//! The app draws the page: [`midi_panel`], [`audio_panel`], [`mcp_panel`] and
//! [`general_panel`], then what the instrument draws of its own with [`panel`] and
//! [`list`]. The panels change [`DesktopSettings`] and return what has to be done
//! at once; the hardware they list and the state they show are passed in.

mod audio;
mod mcp;
mod midi;

use crate::widgets::segmented::{segment, segmented};
use noctum_core::midi::nrpn::ParamSend;

use eframe::egui;

use crate::config::DesktopSettings;

pub use audio::{AudioDevices, apply_button, audio_panel};
pub use mcp::{McpState, mcp_panel};
pub use midi::{MidiPorts, MidiState, midi_panel};

/// Height of a [`column()`] above its list: the title and the separator.
pub const COLUMN_HEADER_HEIGHT: f32 = 27.0;
const SEPARATOR_WIDTH: f32 = 8.0;

pub fn general_panel(ui: &mut egui::Ui, width: f32, desktop: &mut DesktopSettings) {
    panel(ui, width, "General", |ui, _width| {
        ui.checkbox(&mut desktop.dark_theme, "Dark theme");
        ui.checkbox(&mut desktop.edit_factory_patches, "Edit factory patches");
        ui.add_space(8.0);
    });
}

/// A framed group of the page, `width` wide with its frame. `add_contents` gets the
/// width inside the frame, so that nothing in it goes over the right edge.
pub fn panel(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) {
    panel_with_header(ui, width, title, |_| {}, add_contents);
}

/// A [`panel`] with widgets at the right of its title, added right to left.
pub fn panel_with_header(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    add_header: impl FnOnce(&mut egui::Ui),
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) {
    let frame = egui::Frame::group(ui.style());
    let content_width = (width - frame.total_margin().sum().x).max(0.0);
    frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(content_width);
            ui.horizontal(|ui| {
                ui.strong(title);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add_header);
            });
            ui.separator();
            add_contents(ui, content_width);
        });
    });
}

/// A list of choices that scrolls, always `height` high.
pub fn list(
    ui: &mut egui::Ui,
    id: &str,
    width: f32,
    height: f32,
    add_items: impl FnOnce(&mut egui::Ui),
) {
    egui::ScrollArea::vertical()
        .id_salt(id)
        .min_scrolled_height(height)
        .max_height(height)
        .auto_shrink([true, false])
        .show(ui, |ui| {
            ui.set_width(width);
            add_items(ui);
        });
}

/// A [`list`] with a title, [`COLUMN_HEADER_HEIGHT`] higher.
pub fn column(
    ui: &mut egui::Ui,
    width: f32,
    title: &str,
    list_id: &str,
    list_height: f32,
    add_items: impl FnOnce(&mut egui::Ui),
) {
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.set_max_width(width);
        ui.strong(title);
        ui.separator();
        list(ui, list_id, width, list_height, add_items);
    });
}

/// A row that chooses how a change in the app is sent over MIDI.
pub fn param_send(ui: &mut egui::Ui, send: &mut ParamSend) {
    ui.horizontal(|ui| {
        ui.label("Send changes as");
        segmented(ui, |ui| {
            let choices = [
                (ParamSend::Off, "Off"),
                (ParamSend::Cc, "CC"),
                (ParamSend::Nrpn, "NRPN"),
            ];
            for (index, (choice, name)) in choices.into_iter().enumerate() {
                let button = egui::Button::selectable(*send == choice, name);
                if ui.add(segment(ui, button, index, choices.len())).clicked() {
                    *send = choice;
                }
            }
        });
        ui.weak("CC uses NRPN where a parameter has no controller.");
    });
}
