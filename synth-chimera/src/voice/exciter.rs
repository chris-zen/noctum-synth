//! The exciter module of a voice: the engines and the envelope they share.

use synth_core::{
    create_render_context,
    dsp::exciter::{Drive, Excitation, ExciterEnvelope, NoiseExciter, SawExciter, SawSignal},
    profiling::RenderContext,
};
use synth_placement::audio_rate;

use crate::{
    macros::Macros,
    patch::{BodyEngine, ExciterEngine},
    voice::slots::{Entrance, SlotInput, Slots},
};

/// Time constant in which a note that is struck again lets go of the one before.
const TAIL_SECONDS: f32 = 0.002;

pub(super) struct ExciterSection {
    sample_rate: f32,
    voice: usize,
    engines: Slots<Exciter>,
    envelope: ExciterEnvelope,
    /// Gains of the sample before.
    drive: Drive,
    /// What is left of those of the note before.
    tail: Drive,
    tail_fall: f32,
    /// The engine that plays also played the note before.
    keeps_tail: bool,
}

impl ExciterSection {
    pub(super) fn new(sample_rate: f32, voice: usize, engine: ExciterEngine) -> Self {
        let exciter = || Exciter::new(engine, sample_rate, voice);
        Self {
            sample_rate,
            voice,
            engines: Slots::new(sample_rate, exciter(), exciter()),
            envelope: ExciterEnvelope::new(sample_rate),
            drive: Drive::default(),
            tail: Drive::default(),
            tail_fall: libm::expf(-1.0 / (TAIL_SECONDS * sample_rate)),
            keeps_tail: true,
        }
    }

    pub(super) fn plays(&self, engine: ExciterEngine) -> bool {
        self.engines.playing().engine() == engine
    }

    /// Fades to `engine`, once a change that is under way is over. Settings
    /// must follow.
    pub(super) fn request(&mut self, engine: ExciterEngine) {
        if self.engines.playing().engine() != engine && !self.engines.is_fading() {
            let exciter = Exciter::new(engine, self.sample_rate, self.voice);
            self.engines.change_to(exciter, Entrance::CrossFade);
        }
    }

    /// Forgets the note before, for a voice that was silent.
    pub(super) fn reset(&mut self) {
        self.engines.finish();
        self.drive = Drive::default();
        self.tail = Drive::default();
    }

    /// Changes to `engine` for a note that starts now. Settings must follow,
    /// then [`Self::trigger`].
    pub(super) fn prepare_strike(&mut self, engine: ExciterEngine) {
        self.keeps_tail = self.engines.playing().engine() == engine;
        if self.keeps_tail {
            self.engines.strike();
        } else {
            let exciter = Exciter::new(engine, self.sample_rate, self.voice);
            self.engines.change_to(exciter, Entrance::Struck);
        }
    }

    /// `body` is the engine that this drives.
    pub(super) fn set(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        body: BodyEngine,
        ramp_samples: u32,
    ) {
        self.envelope
            .set(&macros.exciter_envelope(frequency_hz), ramp_samples);
        self.engines
            .for_each(|exciter| exciter.set(macros, frequency_hz, body, ramp_samples));
    }

    /// Starts the envelope from silence. What the note before was at falls away
    /// quickly, since a cut would click.
    pub(super) fn trigger(&mut self, velocity: f32) {
        self.tail = self.drive;
        self.envelope.trigger(velocity);
    }

    pub(super) fn release(&mut self) {
        self.envelope.release();
    }

    #[audio_rate]
    pub(super) fn next(&mut self, ctx: &mut RenderContext<'_>) -> Excitation {
        self.tail = self.tail.scaled(self.tail_fall);
        let tail = self.tail;
        let note = self.envelope.next();
        self.drive = note + tail;
        let playing = if self.keeps_tail { self.drive } else { note };
        self.engines.render(|exciter, input| {
            let SlotInput {
                gain, plays_note, ..
            } = input;
            let drive = if plays_note { playing } else { tail };
            match exciter {
                Exciter::Saw(saw) => {
                    let SawSignal { wave, scrape } = saw.next(ctx);
                    Excitation::tonal(gain * wave, drive) + Excitation::noise(gain * scrape, drive)
                }
                Exciter::Noise(noise) => Excitation::noise(gain * noise.next(), drive),
            }
        })
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "it lives in a voice, never moved"
)]
enum Exciter {
    Saw(SawExciter),
    Noise(NoiseExciter),
}

impl Exciter {
    fn new(engine: ExciterEngine, sample_rate: f32, voice: usize) -> Self {
        match engine {
            ExciterEngine::Saw => Self::Saw(SawExciter::new_seeded(sample_rate, voice)),
            ExciterEngine::Noise => Self::Noise(NoiseExciter::new_seeded(sample_rate, voice)),
        }
    }

    const fn engine(&self) -> ExciterEngine {
        match self {
            Self::Saw(_) => ExciterEngine::Saw,
            Self::Noise(_) => ExciterEngine::Noise,
        }
    }

    fn set(&mut self, macros: &Macros, frequency_hz: f32, body: BodyEngine, ramp_samples: u32) {
        match self {
            Self::Saw(saw) => saw.set(
                &macros.saw(frequency_hz, body),
                ramp_samples,
                &mut create_render_context!(),
            ),
            Self::Noise(noise) => noise.set(&macros.noise(frequency_hz), ramp_samples),
        }
    }
}
