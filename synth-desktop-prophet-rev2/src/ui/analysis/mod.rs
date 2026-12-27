//! The Rev2's own views in the analysis window: how its oscillators and filters
//! are designed.

pub mod config;
pub mod filter_design;
pub mod osc_design;

use std::sync::Arc;

use eframe::egui;
use parking_lot::Mutex;

use synth_core::dsp::FilterType;

use crate::{
    engine::SynthEngineControl,
    ui::analysis::{filter_design::FilterDesignState, osc_design::OscillatorViewState},
};

/// The names of the views, in the order of [`AnalysisViews::show`].
pub(crate) const TABS: &[&str] = &["Osc Design", "Filter Design"];

/// Which view was open, as `config.json` keeps it. The first is the app's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum AnalysisTab {
    #[default]
    RealTime,
    OscDesign,
    FilterDesign,
}

impl AnalysisTab {
    const ALL: [Self; 3] = [Self::RealTime, Self::OscDesign, Self::FilterDesign];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The first for an index that has none.
    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }
}

#[derive(Default)]
pub struct DesignState {
    pub osc_design: OscillatorViewState,
    pub filter_design: FilterDesignState,
}

/// Draws the views in the analysis window, which has a life of its own: egui
/// calls it back outside the frame of the main window, so this shares what it
/// needs with [`crate::Rev2`]. Clones show the same.
#[derive(Clone)]
pub struct AnalysisViews {
    pub(crate) state: Arc<Mutex<DesignState>>,
    pub(crate) filter_type: Arc<Mutex<FilterType>>,
    pub(crate) control: SynthEngineControl,
}

impl AnalysisViews {
    /// `tab` counts the names of [`crate::Rev2::INFO`] from 0.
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
