//! What the audio task measures, for a task that has time to look at it.

use core::cell::Cell;

use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};

/// What happened since the last look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub blocks: u32,
    /// Cycles of the audio task's work, all blocks together.
    pub cycles: u64,
    pub worst_cycles: u32,
    /// Blocks that took longer than they last.
    pub over_budget: u32,
    /// Blocks that did not reach the codec in time.
    pub xruns: u32,
    pub events: u32,
    /// Highest sample.
    pub peak: f32,
    /// Whether every sample was a finite number.
    pub is_finite: bool,
    /// Whether a note, an echo or the reverb still sounds, as of the last block.
    pub is_sounding: bool,
    /// Of the last block.
    pub tempo_bpm: f32,
}

impl Window {
    pub const EMPTY: Self = Self {
        blocks: 0,
        cycles: 0,
        worst_cycles: 0,
        over_budget: 0,
        xruns: 0,
        events: 0,
        peak: 0.0,
        is_finite: true,
        is_sounding: false,
        tempo_bpm: 0.0,
    };

    /// Adds what `later` saw.
    pub fn add(&mut self, later: &Self) {
        self.blocks += later.blocks;
        self.cycles += later.cycles;
        self.worst_cycles = self.worst_cycles.max(later.worst_cycles);
        self.over_budget += later.over_budget;
        self.xruns += later.xruns;
        self.events += later.events;
        self.peak = self.peak.max(later.peak);
        self.is_finite &= later.is_finite;
        self.is_sounding = later.is_sounding;
        self.tempo_bpm = later.tempo_bpm;
    }

    pub fn average_cycles(&self) -> u32 {
        (self.cycles / u64::from(self.blocks.max(1))) as u32
    }
}

/// One block, as the audio task saw it.
pub struct BlockReport<'a> {
    pub cycles: u32,
    pub budget: u32,
    pub events: u32,
    pub samples: &'a [f32],
    pub is_sounding: bool,
    pub tempo_bpm: f32,
}

pub struct Meter {
    window: Mutex<CriticalSectionRawMutex, Cell<Window>>,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl Meter {
    pub const fn new() -> Self {
        Self {
            window: Mutex::new(Cell::new(Window::EMPTY)),
        }
    }

    pub fn block(&self, report: &BlockReport<'_>) {
        let magnitudes = report.samples.iter().map(|sample| sample.abs());
        self.add(&Window {
            blocks: 1,
            cycles: report.cycles.into(),
            worst_cycles: report.cycles,
            over_budget: u32::from(report.cycles > report.budget),
            xruns: 0,
            events: report.events,
            // `max` passes over a NaN, so this alone would hide one.
            peak: magnitudes.fold(0.0, f32::max),
            is_finite: report.samples.iter().all(|sample| sample.is_finite()),
            is_sounding: report.is_sounding,
            tempo_bpm: report.tempo_bpm,
        });
    }

    pub fn xrun(&self) {
        self.window.lock(|window| {
            let mut now = window.get();
            now.xruns += 1;
            window.set(now);
        });
    }

    /// What was measured since the last call.
    pub fn take(&self) -> Window {
        self.window.lock(|window| window.replace(Window::EMPTY))
    }

    fn add(&self, block: &Window) {
        self.window.lock(|window| {
            let mut now = window.get();
            now.add(block);
            window.set(now);
        });
    }
}

/// Logs what a window measured, in cycles per block and in its share of the
/// time there is.
#[cfg(target_arch = "arm")]
pub fn log(name: &str, window: &Window) {
    let percent = |cycles: u32| 100.0 * cycles as f32 / crate::audio::BLOCK_CYCLE_BUDGET as f32;
    defmt::info!(
        "{=str}: load {=f32} % on average, {=f32} % at worst ({} cycles), {} over, {} xruns, peak {=f32}, {} events in {} blocks, {=f32} BPM",
        name,
        percent(window.average_cycles()),
        percent(window.worst_cycles),
        window.worst_cycles,
        window.over_budget,
        window.xruns,
        window.peak,
        window.events,
        window.blocks,
        window.tempo_bpm,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_covers_the_blocks_since_the_last_look() {
        let meter = Meter::new();
        meter.block(&report(100, &[0.1, -0.5]));
        meter.block(&report(300, &[0.2, 0.0]));
        meter.xrun();
        let window = meter.take();
        assert_eq!((window.blocks, window.average_cycles()), (2, 200));
        assert_eq!((window.worst_cycles, window.over_budget), (300, 1));
        assert_eq!((window.xruns, window.events), (1, 4));
        assert_eq!(window.peak, 0.5);
        assert!(window.is_finite && window.is_sounding);
        assert_eq!(meter.take(), Window::EMPTY);
    }

    #[test]
    fn a_nan_shows() {
        let meter = Meter::new();
        meter.block(&report(1, &[0.1, f32::NAN]));
        assert!(!meter.take().is_finite);
    }

    fn report(cycles: u32, samples: &[f32]) -> BlockReport<'_> {
        BlockReport {
            cycles,
            budget: 200,
            events: 2,
            samples,
            is_sounding: true,
            tempo_bpm: 120.0,
        }
    }
}
