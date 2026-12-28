//! The bar at the top of the window. It is the same on every tab and for every
//! instrument.

use eframe::egui;

use noctum_desktop_core::{
    computer_keyboard::ComputerKeyboard,
    host::{HostState, InstrumentInfo, Tab},
    widgets::master::{INLINE_KNOB_HEIGHT, master_volume},
};

use crate::{
    instrument::InstrumentKind,
    ui::{keyboard::keyboard_selector, source::source_selector},
};

/// Width of the master volume with the source selector.
const OUTPUT_WIDTH: f32 = 265.0;
/// Between the instrument and the tabs, besides the usual space.
const NAME_GAP: f32 = 4.0;

/// What the user did that the app and the instrument must hear of.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Used {
    /// Chosen in the selector. It may be the one that is selected already.
    pub instrument: Option<InstrumentKind>,
    pub stop_all: bool,
    pub master_volume: bool,
    pub source: bool,
}

/// The bar at the top of every tab: the selector of the instrument, the tabs, then
/// what plays. On one row if it fits, else with the volume and the source on a second
/// one. `info` is that of the selected instrument.
pub fn top_bar(
    ui: &mut egui::Ui,
    info: &InstrumentInfo,
    host: &mut HostState,
    analysis_open: &mut bool,
    keyboard: &mut ComputerKeyboard,
) -> Used {
    host.fit_tab(info);
    let mut used = Used::default();
    egui::Panel::top("top_bar").show_inside(ui, |ui| {
        ui.add_space(4.0);
        let fits = row(ui, |ui| {
            used.instrument = instrument_selector(ui, info, host.audio.applying);
            ui.add_space(NAME_GAP);
            tabs(ui, info, &mut host.tab);
            ui.separator();

            if ui.button("Analysis").clicked() {
                *analysis_open = !*analysis_open;
            }
            used.stop_all = ui.button("Stop All").clicked();
            keyboard_selector(ui, keyboard);

            let fits = ui.available_width() >= OUTPUT_WIDTH;
            if fits {
                output(ui, host, &mut used);
            }
            fits
        });
        if !fits {
            row(ui, |ui| output(ui, host, &mut used));
        }
        ui.add_space(4.0);
    });
    used
}

fn row<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let height = ui.spacing().interact_size.y.max(INLINE_KNOB_HEIGHT);
    let size = egui::vec2(ui.available_width(), height);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, contents).inner
}

/// The name of the instrument, which opens the list of all. While the audio starts it
/// cannot be opened: one switch ends before the next begins.
fn instrument_selector(
    ui: &mut egui::Ui,
    selected: &InstrumentInfo,
    starting: bool,
) -> Option<InstrumentKind> {
    let mut chosen = None;
    ui.add_enabled_ui(!starting, |ui| {
        egui::ComboBox::from_id_salt("instrument")
            .selected_text(egui::RichText::new(selected.name).strong())
            .show_ui(ui, |ui| {
                for kind in InstrumentKind::ALL {
                    let info = kind.info();
                    let is_selected = info.folder == selected.folder;
                    if ui.selectable_label(is_selected, info.name).clicked() {
                        chosen = Some(kind);
                    }
                }
            });
    });
    chosen
}

fn tabs(ui: &mut egui::Ui, info: &InstrumentInfo, tab: &mut Tab) {
    ui.selectable_value(tab, Tab::Sound, "Sound");
    if info.sequencer {
        ui.selectable_value(tab, Tab::Sequencer, "Sequencer");
    }
    ui.selectable_value(tab, Tab::Settings, "Settings");
}

/// The master volume and the source, at the right end of the row.
fn output(ui: &mut egui::Ui, host: &mut HostState, used: &mut Used) {
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space((ui.available_width() - OUTPUT_WIDTH).max(0.0));
    let edit_id = egui::Id::new("knob_txt_master_volume");
    used.master_volume = master_volume(ui, "Master", &mut host.master_volume, edit_id);
    used.source = source_selector(ui, &mut host.monitor);
}
