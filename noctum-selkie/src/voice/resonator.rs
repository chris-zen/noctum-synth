//! The resonator module of a voice: the engines, each with a slot of delay memory.

use noctum_core::dsp::{
    exciter::Excitation,
    resonator::{CombResonator, FilterResonator, ModalResonator, TubeResonator, WaveguideString},
};
use noctum_placement::{audio_rate, control_rate};

use crate::{
    LOWEST_HZ,
    macros::Macros,
    patch::{ExciterEngine, ResonatorEngine},
    voice::{
        MAX_RUN,
        slots::{Entrance, Slots},
    },
};

/// Level of the exciter without a resonator.
const DRY_GAIN: f32 = 0.5;

pub(super) struct ResonatorSection {
    sample_rate: f32,
    engines: Slots<Resonator>,
}

impl ResonatorSection {
    pub(super) fn new(sample_rate: f32, engine: ResonatorEngine) -> Self {
        let resonator = || Resonator::new(engine, sample_rate);
        Self {
            sample_rate,
            engines: Slots::new(sample_rate, resonator(), resonator()),
        }
    }

    /// Two slots, so that any two resonators can ring at once.
    pub(super) const fn memory_len(sample_rate: f32) -> usize {
        2 * WaveguideString::memory_len(sample_rate, LOWEST_HZ)
    }

    pub(super) fn plays(&self, engine: ResonatorEngine) -> bool {
        self.engines.playing().engine() == engine
    }

    /// Fades to `engine`, once a change that is under way is over. Settings
    /// must follow.
    pub(super) fn request(&mut self, engine: ResonatorEngine) {
        if self.engines.playing().engine() != engine && !self.engines.is_fading() {
            self.change_to(engine, Entrance::CrossFade);
        }
    }

    /// Out of line, as the exciter's.
    #[inline(never)]
    fn change_to(&mut self, engine: ResonatorEngine, entrance: Entrance) {
        self.engines
            .change_to(Resonator::new(engine, self.sample_rate), entrance);
    }

    /// Changes to `engine` for a note that starts now; the resonator before it rings
    /// out. Settings must follow.
    pub(super) fn prepare_strike(&mut self, engine: ResonatorEngine) {
        if self.engines.playing().engine() != engine {
            self.change_to(engine, Entrance::Struck);
        } else {
            self.engines.strike();
        }
    }

    /// Strikes the engine that plays, besides what the exciter does. `knock` is
    /// for a filter.
    pub(super) fn strike(&mut self, knock: f32) {
        if let Resonator::Filter(filter) = self.engines.playing_mut() {
            filter.knock(knock);
        }
    }

    /// Changes to a silent `engine`.
    #[inline(never)]
    pub(super) fn reset_to(&mut self, engine: ResonatorEngine) {
        self.engines
            .replace(Resonator::new(engine, self.sample_rate));
    }

    /// `exciter` is the engine that drives the resonator.
    pub(super) fn set(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        released: bool,
        exciter: ExciterEngine,
        ramp_samples: u32,
    ) {
        self.engines.for_each(|resonator| match resonator {
            Resonator::Dry => {}
            Resonator::String(string) => {
                let settings = macros.string(frequency_hz, released, exciter);
                string.set(&settings, ramp_samples);
            }
            Resonator::Modal(modal) => {
                let settings = macros.modal(frequency_hz, released, exciter);
                modal.set(&settings, ramp_samples);
            }
            other => other.set_of_the_others(macros, frequency_hz, released, exciter, ramp_samples),
        });
    }

    /// Renders a sample for each of `excitation`, at most [`MAX_RUN`], into
    /// `output`.
    #[audio_rate]
    pub(super) fn render(
        &mut self,
        excitation: &[Excitation],
        memory: &mut [f32],
        output: &mut [f32],
    ) {
        if self.engines.is_fading() {
            self.render_both(excitation, memory, output);
            return;
        }
        let [(slot, playing), _] = self.engines.both_mut();
        playing.render(excitation, slot_memory(memory, slot), output);
    }

    /// During a change. Out of line, so that it costs nothing the rest of the
    /// time.
    #[inline(never)]
    #[audio_rate]
    fn render_both(&mut self, excitation: &[Excitation], memory: &mut [f32], output: &mut [f32]) {
        let samples = excitation.len();
        let levels = self.engines.advance(samples);
        let [(slot, playing), (leaving_slot, leaving)] = self.engines.both_mut();
        // The input fades too: an abrupt start would ring in the resonator.
        let mut faded = [Excitation::default(); MAX_RUN];
        for ((faded, input), gain) in faded.iter_mut().zip(excitation).zip(&levels.playing) {
            *faded = input.scaled(*gain);
        }
        playing.render(&faded[..samples], slot_memory(memory, slot), output);
        for (output, gain) in output.iter_mut().zip(&levels.playing) {
            *output *= gain;
        }

        for ((faded, input), gain) in faded.iter_mut().zip(excitation).zip(&levels.leaving) {
            *faded = if levels.shares_note {
                input.scaled(*gain)
            } else {
                Excitation::default()
            };
        }
        let mut other = [0.0; MAX_RUN];
        let other = &mut other[..levels.fading];
        let memory = slot_memory(memory, leaving_slot);
        leaving.render(&faded[..levels.fading], memory, other);
        for ((output, other), gain) in output.iter_mut().zip(other).zip(&levels.leaving) {
            *output += gain * *other;
        }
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
enum Resonator {
    Dry,
    String(WaveguideString),
    Modal(ModalResonator),
    Filter(FilterResonator),
    Comb(CombResonator),
    Tube(TubeResonator),
}

impl Resonator {
    #[inline(never)]
    #[audio_rate]
    fn render(&mut self, excitation: &[Excitation], memory: &mut [f32], output: &mut [f32]) {
        let samples = output.iter_mut().zip(excitation);
        match self {
            Self::Dry => {
                for (output, excitation) in samples {
                    *output = DRY_GAIN * excitation.sum();
                }
            }
            Self::String(string) => {
                for (output, excitation) in samples {
                    *output = string.next(*excitation, memory);
                }
            }
            Self::Modal(modal) => modal.render(excitation, output),
            Self::Filter(filter) => {
                for (output, excitation) in samples {
                    *output = filter.next(*excitation);
                }
            }
            Self::Comb(comb) => {
                for (output, excitation) in samples {
                    *output = comb.next(*excitation, memory);
                }
            }
            Self::Tube(tube) => {
                for (output, excitation) in samples {
                    *output = tube.next(*excitation, memory);
                }
            }
        }
    }

    /// The engines besides string and modal. Out of line, as the exciter's.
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

    fn new(engine: ResonatorEngine, sample_rate: f32) -> Self {
        match engine {
            ResonatorEngine::Dry => Self::Dry,
            ResonatorEngine::String => Self::String(WaveguideString::new(sample_rate)),
            ResonatorEngine::Modal => Self::Modal(ModalResonator::new(sample_rate)),
            ResonatorEngine::Filter => Self::Filter(FilterResonator::new(sample_rate)),
            ResonatorEngine::Comb => Self::Comb(CombResonator::new(sample_rate, LOWEST_HZ)),
            ResonatorEngine::Tube => Self::Tube(TubeResonator::new(sample_rate)),
        }
    }

    const fn engine(&self) -> ResonatorEngine {
        match self {
            Self::Dry => ResonatorEngine::Dry,
            Self::String(_) => ResonatorEngine::String,
            Self::Modal(_) => ResonatorEngine::Modal,
            Self::Filter(_) => ResonatorEngine::Filter,
            Self::Comb(_) => ResonatorEngine::Comb,
            Self::Tube(_) => ResonatorEngine::Tube,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use noctum_core::dsp::exciter::Drive;

    use crate::{macros::MacroSmoother, patch::Patch};

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;
    const CONTROL_PERIOD: usize = 32;
    /// So low that its wave fills most of the memory of a slot.
    const NOTE_HZ: f32 = 16.0;

    /// A change is the sum of the old resonator on its way out and the new one on its
    /// way in. Each of those alone comes from a change to or from no resonator, which
    /// has no memory that another one could write into.
    #[test]
    fn two_resonators_in_a_change_leave_each_other_alone() {
        for from in ResonatorEngine::ALL {
            let leaving = change(from, ResonatorEngine::Dry);
            for to in ResonatorEngine::ALL.into_iter().filter(|to| *to != from) {
                let entering = change(ResonatorEngine::Dry, to);
                let both = change(from, to);
                for (index, sample) in both.iter().enumerate() {
                    // The two that have no resonator pass the wave once in all.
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
    fn change(from: ResonatorEngine, to: ResonatorEngine) -> Vec<f32> {
        let macros = MacroSmoother::new(1_500.0, &Patch::default()).value(1.0);
        let mut section = ResonatorSection::new(SAMPLE_RATE, from);
        let mut memory = vec![0.0; ResonatorSection::memory_len(SAMPLE_RATE)];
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
                let mut sample = [0.0];
                let excitation = Excitation::tonal(wave(index), held);
                section.render(&[excitation], &mut memory, &mut sample);
                sample[0]
            })
            .collect()
    }

    /// A saw.
    fn wave(index: usize) -> f32 {
        0.3 * (2.0 * (index as f32 * NOTE_HZ / SAMPLE_RATE % 1.0) - 1.0)
    }
}
