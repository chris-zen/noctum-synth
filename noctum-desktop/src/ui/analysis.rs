//! The analysis window: what plays now, for every instrument, and the views that
//! the instrument adds.

use eframe::egui;

use noctum_desktop_core::{
    analysis::real_time::{self, RealTimeState},
    host::InstrumentInfo,
};

use crate::instrument::AnalysisViews;

#[derive(Default)]
pub struct AnalysisState {
    /// As [`noctum_desktop_core::host::WindowSettings::analysis_view`].
    pub view: Option<String>,
    pub real_time: RealTimeState,
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut AnalysisState,
    info: &InstrumentInfo,
    views: &AnalysisViews,
) {
    let mut open = open_tab(state.view.as_deref(), info.analysis_tabs);
    ui.horizontal(|ui| {
        let mut changed = ui.selectable_value(&mut open, None, "Real Time").changed();
        for (tab, name) in info.analysis_tabs.iter().enumerate() {
            changed |= ui.selectable_value(&mut open, Some(tab), *name).changed();
        }
        if changed {
            state.view = open.map(|tab| info.analysis_tabs[tab].to_owned());
        }
    });
    ui.separator();

    match open {
        Some(tab) => views.show(ui, tab),
        None => real_time::show(ui, &mut state.real_time),
    }
}

fn open_tab(view: Option<&str>, tabs: &[&str]) -> Option<usize> {
    tabs.iter().position(|name| view == Some(*name))
}

#[cfg(test)]
mod tests {
    use crate::ui::analysis::open_tab;

    #[test]
    fn a_view_the_instrument_does_not_have_opens_the_shared_one() {
        let tabs = ["Osc Design", "Filter Design"];
        assert_eq!(open_tab(Some("Filter Design"), &tabs), Some(1));
        assert_eq!(open_tab(Some("Phase"), &tabs), None);
        assert_eq!(open_tab(None, &tabs), None);
    }
}
