//! How many cycles the audio task may spend on queued controls in one block.
//!
//! Every block does some work it cannot skip (a patch change, the first queued
//! control, rendering). Extra controls may only use what is left of the block
//! after the *rendering* that follows them, so the budget tracks a peak of the
//! render cost. The peak rises at once and decays slowly toward lower readings,
//! so a single slow block (an interrupt burst, a voice-steal spike) no longer
//! limits control throughput for the rest of the session, while a sustained
//! heavy load keeps the budget small. One-off work at the top of the block is
//! charged to that block only.

/// The peak moves 1/2^12 of the way down per block: about 2.7 s at 1.5 kHz.
const DECAY_SHIFT: u32 = 12;

pub struct AdaptiveControlBudget {
    render_peak: Option<u32>,
}

impl Default for AdaptiveControlBudget {
    fn default() -> Self {
        Self::new()
    }
}

impl AdaptiveControlBudget {
    pub const fn new() -> Self {
        Self { render_peak: None }
    }

    /// Forgets the render cost, e.g. after a patch changes what rendering costs.
    /// Extra controls wait until a block has been measured.
    pub fn reset(&mut self) {
        self.render_peak = None;
    }

    /// Cycles available for extra controls in a block whose unskippable work
    /// before them took `spent_before_extras` cycles.
    pub fn effective_budget(&self, spent_before_extras: u32, block_budget: u32) -> u32 {
        let Some(render_peak) = self.render_peak else {
            return 0;
        };
        (block_budget.saturating_sub(render_peak) / 10 * 9).saturating_sub(spent_before_extras)
    }

    /// Records the cycles from the end of the control work to the end of the
    /// block: rendering, output copy and USB hand-off.
    pub fn observe_render(&mut self, render_cycles: u32) {
        self.render_peak = Some(match self.render_peak {
            Some(peak) if render_cycles < peak => {
                peak - ((peak - render_cycles) >> DECAY_SHIFT).max(1)
            }
            _ => render_cycles,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::AdaptiveControlBudget;

    const BLOCK: u32 = 320_000;

    #[test]
    fn no_extras_until_a_block_was_measured() {
        let budget = AdaptiveControlBudget::new();
        assert_eq!(budget.effective_budget(0, BLOCK), 0);
    }

    #[test]
    fn budget_leaves_render_peak_and_margin() {
        let mut budget = AdaptiveControlBudget::new();
        budget.observe_render(200_000);
        assert_eq!(budget.effective_budget(0, BLOCK), 108_000);
        assert_eq!(budget.effective_budget(8_000, BLOCK), 100_000);
    }

    #[test]
    fn patch_work_is_charged_to_its_own_block_only() {
        let mut budget = AdaptiveControlBudget::new();
        budget.observe_render(150_000);
        // A patch change took 120 k cycles before the extras in this block.
        assert_eq!(budget.effective_budget(120_000, BLOCK), 33_000);
        budget.observe_render(150_000);
        assert_eq!(budget.effective_budget(0, BLOCK), 153_000);
    }

    #[test]
    fn one_slow_block_stops_limiting_after_it_decays() {
        let mut budget = AdaptiveControlBudget::new();
        budget.observe_render(150_000);
        budget.observe_render(300_000);
        assert_eq!(budget.effective_budget(0, BLOCK), 18_000);
        for _ in 0..30_000 {
            budget.observe_render(150_000);
        }
        assert!(budget.effective_budget(0, BLOCK) > 150_000);
    }

    #[test]
    fn sustained_heavy_load_keeps_the_budget_small() {
        let mut budget = AdaptiveControlBudget::new();
        for block in 0..10_000 {
            budget.observe_render(if block % 2 == 0 { 290_000 } else { 140_000 });
        }
        assert!(budget.effective_budget(0, BLOCK) < 30_000);
    }
}
