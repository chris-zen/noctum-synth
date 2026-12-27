//! The body module of a voice: the engines, each with a slot of delay memory.

use synth_core::dsp::{
    exciter::Excitation,
    resonator::{CombResonator, FilterResonator, ModalResonator, TubeResonator, WaveguideString},
};
use synth_placement::{audio_rate, control_rate};

use crate::{
    macros::Macros,
    patch::{BodyEngine, ExciterEngine},
    voice::slots::{Entrance, Slots},
};

/// Level of the exciter without a body.
const DRY_GAIN: f32 = 0.5;
/// Just below MIDI note 0 with the pitch wheel all the way down. Every
/// delay-based body has memory for this period.
const LOWEST_HZ: f32 = 7.2;

pub(super) struct BodySection {
    sample_rate: f32,
    engines: Slots<Body>,
}

impl BodySection {
    pub(super) fn new(sample_rate: f32, engine: BodyEngine) -> Self {
        let body = || Body::new(engine, sample_rate);
        Self {
            sample_rate,
            engines: Slots::new(sample_rate, body(), body()),
        }
    }

    /// Two slots, so that any two bodies can ring at once.
    pub(super) const fn memory_len(sample_rate: f32) -> usize {
        2 * WaveguideString::memory_len(sample_rate, LOWEST_HZ)
    }

    pub(super) fn plays(&self, engine: BodyEngine) -> bool {
        self.engines.playing().engine() == engine
    }

    /// Fades to `engine`, once a change that is under way is over. Settings
    /// must follow.
    pub(super) fn request(&mut self, engine: BodyEngine) {
        if self.engines.playing().engine() != engine && !self.engines.is_fading() {
            self.change_to(engine, Entrance::CrossFade);
        }
    }

    /// Out of line, as the exciter's.
    #[inline(never)]
    fn change_to(&mut self, engine: BodyEngine, entrance: Entrance) {
        self.engines
            .change_to(Body::new(engine, self.sample_rate), entrance);
    }

    /// Changes to `engine` for a note that starts now; the body before it rings
    /// out. Settings must follow.
    pub(super) fn prepare_strike(&mut self, engine: BodyEngine) {
        if self.engines.playing().engine() != engine {
            self.change_to(engine, Entrance::Struck);
        } else {
            self.engines.strike();
        }
    }

    /// Strikes the engine that plays, besides what the exciter does. `knock` is
    /// for a filter.
    pub(super) fn strike(&mut self, knock: f32) {
        if let Body::Filter(filter) = self.engines.playing_mut() {
            filter.knock(knock);
        }
    }

    /// Changes to a silent `engine`.
    #[inline(never)]
    pub(super) fn reset_to(&mut self, engine: BodyEngine) {
        self.engines.replace(Body::new(engine, self.sample_rate));
    }

    /// `exciter` is the engine that drives the body.
    pub(super) fn set(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
        ramp_samples: u32,
    ) {
        self.engines.for_each(|body| match body {
            Body::Dry => {}
            Body::String(string) => {
                let settings = macros.string(frequency_hz, released, exciter);
                string.set(&settings, ramp_samples);
            }
            Body::Modal(modal) => {
                let settings = macros.modal(frequency_hz, released, exciter);
                modal.set(&settings, ramp_samples);
            }
            other => other.set_of_the_others(macros, frequency_hz, released, exciter, ramp_samples),
        });
    }

    #[audio_rate]
    pub(super) fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        if self.engines.is_fading() {
            return self.next_of_both(excitation, memory);
        }
        let slot = self.engines.playing_slot();
        match self.engines.playing_mut() {
            Body::Dry => DRY_GAIN * excitation.sum(),
            Body::String(string) => string.next(excitation, slot_memory(memory, slot)),
            Body::Modal(modal) => modal.next(excitation),
            other => other.next_of_the_others(excitation, slot_memory(memory, slot)),
        }
    }

    /// During a change. Out of line, so that it costs nothing the rest of the
    /// time.
    #[inline(never)]
    #[audio_rate]
    fn next_of_both(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        self.engines.render(|body, input| {
            // The input fades too: an abrupt start would ring in the body.
            let excitation = if input.plays_note {
                excitation.scaled(input.gain)
            } else {
                Excitation::default()
            };
            input.gain * body.next(excitation, slot_memory(memory, input.slot))
        })
    }
}

/// Each slot has half of the memory.
#[inline(always)]
fn slot_memory(memory: &mut [f32], slot: usize) -> &mut [f32] {
    let slot_len = memory.len() / 2;
    &mut memory[slot * slot_len..][..slot_len]
}

#[allow(
    clippy::large_enum_variant,
    reason = "it lives in a voice, never moved"
)]
enum Body {
    Dry,
    String(WaveguideString),
    Modal(ModalResonator),
    Filter(FilterResonator),
    Comb(CombResonator),
    Tube(TubeResonator),
}

impl Body {
    /// Out of line: the closure that calls it cannot be marked for fast memory.
    #[inline(never)]
    #[audio_rate]
    fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        match self {
            Self::Dry => DRY_GAIN * excitation.sum(),
            Self::String(string) => string.next(excitation, memory),
            Self::Modal(modal) => modal.next(excitation),
            other => other.next_of_the_others(excitation, memory),
        }
    }

    /// The engines besides string and modal. Out of line, as the exciter's, so
    /// that they do not cost those two anything.
    #[inline(never)]
    #[audio_rate]
    fn next_of_the_others(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        match self {
            Self::Filter(filter) => filter.next(excitation),
            Self::Comb(comb) => comb.next(excitation, memory),
            Self::Tube(tube) => tube.next(excitation, memory),
            Self::Dry | Self::String(_) | Self::Modal(_) => 0.0,
        }
    }

    #[inline(never)]
    #[control_rate]
    fn set_of_the_others(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
        ramp_samples: u32,
    ) {
        match self {
            Self::Filter(filter) => {
                let settings = macros.filter(frequency_hz, released, exciter);
                filter.set(&settings, ramp_samples);
            }
            Self::Comb(comb) => {
                let settings = macros.comb(frequency_hz, released, exciter);
                comb.set(&settings, ramp_samples);
            }
            Self::Tube(tube) => {
                let settings = macros.tube(frequency_hz, released, exciter);
                tube.set(&settings, ramp_samples);
            }
            Self::Dry | Self::String(_) | Self::Modal(_) => {}
        }
    }

    fn new(engine: BodyEngine, sample_rate: f32) -> Self {
        match engine {
            BodyEngine::Dry => Self::Dry,
            BodyEngine::String => Self::String(WaveguideString::new(sample_rate)),
            BodyEngine::Modal => Self::Modal(ModalResonator::new(sample_rate)),
            BodyEngine::Filter => Self::Filter(FilterResonator::new(sample_rate)),
            BodyEngine::Comb => Self::Comb(CombResonator::new(sample_rate, LOWEST_HZ)),
            BodyEngine::Tube => Self::Tube(TubeResonator::new(sample_rate)),
        }
    }

    const fn engine(&self) -> BodyEngine {
        match self {
            Self::Dry => BodyEngine::Dry,
            Self::String(_) => BodyEngine::String,
            Self::Modal(_) => BodyEngine::Modal,
            Self::Filter(_) => BodyEngine::Filter,
            Self::Comb(_) => BodyEngine::Comb,
            Self::Tube(_) => BodyEngine::Tube,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use synth_core::dsp::exciter::Drive;

    use crate::{macros::MacroSmoother, patch::Patch};

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const CONTROL_PERIOD: usize = 32;
    /// So low that its wave fills most of the memory of a slot.
    const NOTE_HZ: f32 = 16.0;

    /// A change is the sum of the old body on its way out and the new one on its
    /// way in. Each of those alone comes from a change to or from no body, which
    /// has no memory that another one could write into.
    #[test]
    fn two_bodies_in_a_change_leave_each_other_alone() {
        for from in BodyEngine::ALL {
            let leaving = change(from, BodyEngine::Dry);
            for to in BodyEngine::ALL.into_iter().filter(|to| *to != from) {
                let entering = change(BodyEngine::Dry, to);
                let both = change(from, to);
                for (index, sample) in both.iter().enumerate() {
                    // The two that have no body pass the wave once in all.
                    let expected = leaving[index] + entering[index] - DRY_GAIN * wave(index);
                    assert!(
                        (sample - expected).abs() < 1e-3,
                        "{from:?} to {to:?}, sample {index}: {sample}, not {expected}"
                    );
                }
            }
        }
    }

    /// Half a second of `from`, then as much of a change to `to`.
    fn change(from: BodyEngine, to: BodyEngine) -> Vec<f32> {
        let macros = MacroSmoother::new(1_500.0, &Patch::default()).value(1.0);
        let mut section = BodySection::new(SAMPLE_RATE, from);
        let mut memory = vec![0.0; BodySection::memory_len(SAMPLE_RATE)];
        let held = Drive {
            burst: 0.0,
            held: 1.0,
        };
        let change = SAMPLE_RATE as usize / 2 / CONTROL_PERIOD * CONTROL_PERIOD;
        (0..2 * change)
            .map(|index| {
                if index == change {
                    section.request(to);
                }
                if index % CONTROL_PERIOD == 0 {
                    let ramp_samples = CONTROL_PERIOD as u32;
                    section.set(&macros, NOTE_HZ, false, ExciterEngine::Saw, ramp_samples);
                }
                section.next(Excitation::tonal(wave(index), held), &mut memory)
            })
            .collect()
    }

    /// A saw.
    fn wave(index: usize) -> f32 {
        0.3 * (2.0 * (index as f32 * NOTE_HZ / SAMPLE_RATE % 1.0) - 1.0)
    }
}
