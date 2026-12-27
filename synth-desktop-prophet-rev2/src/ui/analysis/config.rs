use serde::{Deserialize, Serialize};

use synth_desktop_core::analysis::real_time::RealTimeViewConfig;

use crate::ui::analysis::{
    AnalysisTab, DesignState, filter_design::FilterDesignViewConfig,
    osc_design::OscDesignViewConfig,
};

/// How the analysis window was left. The tab and the real-time view are the
/// app's ([`synth_desktop_core::host::WindowSettings`]).
#[derive(Default, Serialize, Deserialize)]
pub struct AnalysisConfig {
    pub active_tab: AnalysisTab,
    pub real_time: RealTimeViewConfig,
    pub osc_design: OscDesignViewConfig,
    pub filter_design: FilterDesignViewConfig,
}

impl AnalysisConfig {
    pub fn apply_to(&self, state: &mut DesignState) {
        self.osc_design.apply_to(&mut state.osc_design);
        self.filter_design.apply_to(&mut state.filter_design);
    }

    pub fn set_design(&mut self, state: &DesignState) {
        self.osc_design = OscDesignViewConfig::from_state(&state.osc_design);
        self.filter_design = FilterDesignViewConfig::from_state(&state.filter_design);
    }
}
