//! Hesper's own views in the analysis window: how its oscillators and filters
//! are designed.

pub mod config;
pub mod filter_design;
pub mod osc_design;

use std::sync::Arc;

use eframe::egui;
use parking_lot::Mutex;

use noctum_core::dsp::FilterType;

use crate::{
    engine::SynthEngineControl,
    ui::analysis::{filter_design::FilterDesignState, osc_design::OscillatorViewState},
};

/// The names of the views, in the order of [`AnalysisViews::show`].
pub(crate) const TABS: &[&str] = &["Osc Design", "Filter Design"];

#[derive(Default)]
pub struct DesignState {
    pub osc_design: OscillatorViewState,
    pub filter_design: FilterDesignState,
}

/// Draws the views in the analysis window, which has a life of its own: egui
/// calls it back outside the frame of the main window, so this shares what it
/// needs with [`crate::Hesper`]. Clones show the same.
#[derive(Clone)]
pub struct AnalysisViews {
    pub(crate) state: Arc<Mutex<DesignState>>,
    pub(crate) filter_type: Arc<Mutex<FilterType>>,
    pub(crate) control: SynthEngineControl,
}

impl AnalysisViews {
    /// `tab` counts the names of [`crate::Hesper::INFO`] from 0.
    pub fn show(&self, ui: &mut egui::Ui, tab: usize) {
        let mut state = self.state.lock();
        match tab {
            0 => osc_design::show(ui, &mut state.osc_design),
            _ => {
                let mut filter_type = self.filter_type.lock();
                filter_design::show(
                    ui,
                    &mut state.filter_design,
                    &self.control,
                    &mut filter_type,
                );
            }
        }
    }
}
