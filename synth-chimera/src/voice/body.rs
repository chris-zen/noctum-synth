//! The body module of a voice: the engines, each with a slot of delay memory.

use synth_core::dsp::{
    exciter::Excitation,
    resonator::{ModalResonator, WaveguideString},
};
use synth_placement::audio_rate;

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
    pub(super) fn memory_len(sample_rate: f32) -> usize {
        2 * WaveguideString::memory_len(sample_rate, LOWEST_HZ)
    }

    pub(super) fn plays(&self, engine: BodyEngine) -> bool {
        self.engines.playing().engine() == engine
    }

    /// Fades to `engine`, once a change that is under way is over. Settings
    /// must follow.
    pub(super) fn request(&mut self, engine: BodyEngine) {
        if self.engines.playing().engine() != engine && !self.engines.is_fading() {
            self.fade_to(engine);
        }
    }

    /// Out of line, as the exciter's.
    #[inline(never)]
    fn fade_to(&mut self, engine: BodyEngine) {
        self.engines
            .change_to(Body::new(engine, self.sample_rate), Entrance::CrossFade);
    }

    /// Changes to `engine` for a note that starts now; the body before it rings
    /// out. Settings must follow.
    pub(super) fn prepare_strike(&mut self, engine: BodyEngine) {
        if self.engines.playing().engine() != engine {
            self.engines
                .change_to(Body::new(engine, self.sample_rate), Entrance::Struck);
        } else {
            self.engines.strike();
        }
    }

    /// Changes to a silent `engine`.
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
        });
    }

    #[audio_rate]
    pub(super) fn next(&mut self, excitation: Excitation, memory: &mut [f32]) -> f32 {
        let slot_len = memory.len() / 2;
        self.engines.render(|body, input| {
            // The input fades too: an abrupt start would ring in the body.
            let excitation = if input.plays_note {
                excitation.scaled(input.gain)
            } else {
                Excitation::default()
            };
            input.gain
                * match body {
                    Body::Dry => DRY_GAIN * excitation.sum(),
                    Body::String(string) => {
                        let start = input.slot * slot_len;
                        string.next(excitation, &mut memory[start..start + slot_len])
                    }
                    Body::Modal(modal) => modal.next(excitation),
                }
        })
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "it lives in a voice, never moved"
)]
enum Body {
    Dry,
    String(WaveguideString),
    Modal(ModalResonator),
}

impl Body {
    fn new(engine: BodyEngine, sample_rate: f32) -> Self {
        match engine {
            BodyEngine::Dry => Self::Dry,
            BodyEngine::String => Self::String(WaveguideString::new(sample_rate)),
            BodyEngine::Modal => Self::Modal(ModalResonator::new(sample_rate)),
        }
    }

    const fn engine(&self) -> BodyEngine {
        match self {
            Self::Dry => BodyEngine::Dry,
            Self::String(_) => BodyEngine::String,
            Self::Modal(_) => BodyEngine::Modal,
        }
    }
}
