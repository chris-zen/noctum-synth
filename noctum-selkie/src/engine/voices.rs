//! The voices of one segment, a chain each, so that a runner can share them out
//! over threads.
//!
//! A voice renders into a buffer of its own and shares nothing with the others,
//! so no chain waits for another. The engine sums the buffers afterwards, in
//! voice order: the output does not depend on the runner.

use noctum_core::{
    jobs::{Chain, ChainPlan, JobRunner, Needs},
    profiling::RenderContext,
};

use crate::{CONTROL_PERIOD, VOICES, voice::Voice};

/// One voice over one segment.
pub(super) struct VoiceChain<'a> {
    voice: &'a mut Voice,
    /// The voice's delay memory.
    memory: &'a mut [f32],
    /// As long as the segment, and silent.
    output: &'a mut [f32],
    done: usize,
}

impl Chain for VoiceChain<'_> {
    fn progress(&self) -> u32 {
        self.done as u32
    }

    fn step(&mut self, _: &mut RenderContext<'_>) {
        let end = (self.done + CONTROL_PERIOD).min(self.output.len());
        self.voice
            .render(&mut self.output[self.done..end], self.memory);
        self.done = end;
    }
}

/// The chains of a segment of so many samples.
struct Independent(u32);

impl ChainPlan for Independent {
    fn end(&self) -> u32 {
        self.0
    }

    fn needs(&self, _: usize, _: u32) -> Option<Needs> {
        None
    }
}

/// The voices that sound in a segment.
pub(super) struct Segment<'a> {
    chains: heapless::Vec<VoiceChain<'a>, VOICES>,
}

impl<'a> Segment<'a> {
    pub(super) const fn new() -> Self {
        Self {
            chains: heapless::Vec::new(),
        }
    }

    /// Takes a voice for the segment, to render into `output`. A silent one
    /// has nothing to render and passes its time at once. Says whether the
    /// voice is to be heard.
    pub(super) fn add(
        &mut self,
        voice: &'a mut Voice,
        memory: &'a mut [f32],
        output: &'a mut [f32],
    ) -> bool {
        if voice.is_silent() {
            voice.render(output, memory);
            return false;
        }
        let chain = VoiceChain {
            voice,
            memory,
            output,
            done: 0,
        };
        // There is room for every voice of the engine.
        self.chains.push(chain).is_ok()
    }

    pub(super) fn render(mut self, samples: usize, runner: &mut impl JobRunner) {
        runner.run_chains(
            &mut self.chains,
            &Independent(samples as u32),
            &mut RenderContext::unprofiled(),
        );
    }
}
