//! The analysis window: what plays now, for every instrument, and the views that
//! the instrument adds.

use eframe::egui;

use synth_desktop_core::{
    analysis::real_time::{self, RealTimeState},
    host::InstrumentInfo,
};

use crate::instrument::AnalysisViews;

#[derive(Default)]
pub struct AnalysisState {
    /// As [`synth_desktop_core::host::WindowSettings::analysis_tab`].
    pub tab: usize,
    pub real_time: RealTimeState,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut AnalysisState,
    info: &InstrumentInfo,
    views: &AnalysisViews,
) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.tab, 0, "Real Time");
        for (tab, name) in (1..).zip(info.analysis_tabs) {
            ui.selectable_value(&mut state.tab, tab, *name);
        }
    });
    ui.separator();

    match state.tab.checked_sub(1) {
        Some(tab) if tab < info.analysis_tabs.len() => views.show(ui, tab),
        _ => real_time::show(ui, &mut state.real_time),
    }
}
