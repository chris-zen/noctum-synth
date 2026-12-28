use std::time::Instant;

use noctum_core::{RenderProfiler, RenderStage};

pub const REPORT_INTERVAL_BLOCKS: u32 = 1_500;

pub struct Snapshot {
    pub blocks: u32,
    pub overruns: u32,
    pub block_average: u32,
    pub block_max: u32,
    pub stage_average: [u32; RenderStage::COUNT],
    pub stage_worst_block: [u32; RenderStage::COUNT],
}

pub struct AudioProfiler {
    block_budget_ns: u32,
    block_started: Option<Instant>,
    blocks: u32,
    overruns: u32,
    block_ns: u64,
    block_max: u32,
    stage_started: [Option<Instant>; RenderStage::COUNT],
    current_stage_ns: [u32; RenderStage::COUNT],
    stage_ns: [u64; RenderStage::COUNT],
    stage_worst_block: [u32; RenderStage::COUNT],
}

impl AudioProfiler {
    pub const fn new(block_budget_ns: u32) -> Self {
        Self {
            block_budget_ns,
            block_started: None,
            blocks: 0,
            overruns: 0,
            block_ns: 0,
            block_max: 0,
            stage_started: [None; RenderStage::COUNT],
            current_stage_ns: [0; RenderStage::COUNT],
            stage_ns: [0; RenderStage::COUNT],
            stage_worst_block: [0; RenderStage::COUNT],
        }
    }

    pub fn report_due(&self) -> bool {
        self.blocks >= REPORT_INTERVAL_BLOCKS
    }

    pub fn take_snapshot(&mut self) -> Snapshot {
        let divisor = u64::from(self.blocks.max(1));
        let snapshot = Snapshot {
            blocks: self.blocks,
            overruns: self.overruns,
            block_average: (self.block_ns / divisor) as u32,
            block_max: self.block_max,
            stage_average: self.stage_ns.map(|ns| (ns / divisor) as u32),
            stage_worst_block: self.stage_worst_block,
        };
        self.blocks = 0;
        self.overruns = 0;
        self.block_ns = 0;
        self.block_max = 0;
        self.stage_ns = [0; RenderStage::COUNT];
        self.stage_worst_block = [0; RenderStage::COUNT];
        snapshot
    }

    #[inline]
    pub fn begin_block(&mut self) {
        self.current_stage_ns = [0; RenderStage::COUNT];
        self.block_started = Some(Instant::now());
    }

    #[inline]
    pub fn end_block(&mut self) {
        let Some(started) = self.block_started.take() else {
            return;
        };
        let ns = elapsed_ns(started);
        self.blocks += 1;
        self.block_ns = self.block_ns.saturating_add(u64::from(ns));
        if ns > self.block_max {
            self.block_max = ns;
            self.stage_worst_block = self.current_stage_ns;
        }
        if ns > self.block_budget_ns {
            self.overruns += 1;
        }
    }
}

impl RenderProfiler for AudioProfiler {
    #[inline]
    fn begin(&mut self, stage: RenderStage) {
        self.stage_started[stage.index()] = Some(Instant::now());
    }

    #[inline]
    fn end(&mut self, stage: RenderStage) {
        let index = stage.index();
        let Some(started) = self.stage_started[index].take() else {
            return;
        };
        let ns = elapsed_ns(started);
        self.current_stage_ns[index] = self.current_stage_ns[index].saturating_add(ns);
        self.stage_ns[index] = self.stage_ns[index].saturating_add(u64::from(ns));
    }
}

#[inline]
fn elapsed_ns(started: Instant) -> u32 {
    started.elapsed().as_nanos().min(u128::from(u32::MAX)) as u32
}
