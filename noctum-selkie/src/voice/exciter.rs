//! The exciter module of a voice: the engines, and the envelope that all but
//! the mallet share.

use noctum_core::dsp::exciter::{
    AdditiveExciter, Drive, Excitation, ExciterEnvelope, FmExciter, MalletExciter, NoiseExciter,
    SawExciter, ScrapedSignal, WavetableExciter,
};
use noctum_placement::{audio_rate, control_rate};

use crate::{
    macros::Macros,
    patch::{ExciterEngine, ResonatorEngine},
    voice::{
        MAX_RUN,
        slots::{Entrance, Slots},
    },
};

/// Time constant in which a note that is struck again lets go of the one before.
const TAIL_SECONDS: f32 = 0.002;

// The engines go last, as in [`Slots`].
#[repr(C)]
pub(super) struct ExciterSection {
    sample_rate: f32,
    voice: usize,
    envelope: ExciterEnvelope,
    /// Gains of the sample before.
    drive: Drive,
    /// What is left of those of the note before.
    tail: Drive,
    tail_fall: f32,
    /// The engine that plays also played the note before.
    keeps_tail: bool,
    /// The key of the note, for an engine that takes it over.
    velocity: f32,
    gate: bool,
    engines: Slots<Exciter>,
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
            velocity: 0.0,
            gate: false,
        }
    }

    pub(super) fn plays(&self, engine: ExciterEngine) -> bool {
        self.engines.playing().engine() == engine
    }

    /// Fades to `engine`, once a change that is under way is over. Settings
    /// must follow.
    pub(super) fn request(&mut self, engine: ExciterEngine) {
        if self.engines.playing().engine() != engine && !self.engines.is_fading() {
            self.fade_to(engine);
        }
    }

    /// Out of line: an engine is built on the stack, and a large frame slows
    /// the code of every sample around it.
    #[inline(never)]
    fn fade_to(&mut self, engine: ExciterEngine) {
        let mut exciter = Exciter::new(engine, self.sample_rate, self.voice);
        // A mallet that rolls goes on with a held key.
        if let Exciter::Mallet(mallet) = &mut exciter
            && self.gate
        {
            mallet.hold(self.velocity);
        }
        self.engines.change_to(exciter, Entrance::CrossFade);
    }

    /// Forgets the note before, for a voice that was silent.
    pub(super) fn reset(&mut self) {
        self.engines.finish();
        self.engines.for_both(|exciter| match exciter {
            Exciter::Mallet(mallet) => mallet.reset(),
            Exciter::Fm(fm) => fm.reset(),
            Exciter::Wavetable(wavetable) => wavetable.reset(),
            Exciter::Additive(additive) => additive.reset(),
            Exciter::Saw(_) | Exciter::Noise(_) => {}
        });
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

    /// `resonator` is the engine that this drives.
    pub(super) fn set(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        resonator: ResonatorEngine,
        ramp_samples: u32,
    ) {
        self.envelope
            .set(&macros.exciter_envelope(frequency_hz), ramp_samples);
        self.engines
            .for_each(|exciter| exciter.set(macros, frequency_hz, resonator, ramp_samples));
    }

    /// Starts the envelope from silence, or strikes the mallet. What the note
    /// before was at falls away quickly, since a cut would click.
    pub(super) fn trigger(&mut self, velocity: f32) {
        self.velocity = velocity;
        self.gate = true;
        self.tail = self.drive;
        self.envelope.trigger(velocity);
        match self.engines.playing_mut() {
            Exciter::Mallet(mallet) => mallet.strike(velocity),
            Exciter::Noise(noise) => noise.strike(),
            _ => {}
        }
    }

    pub(super) fn release(&mut self) {
        self.gate = false;
        self.envelope.release();
        self.engines.for_both(|exciter| {
            if let Exciter::Mallet(mallet) = exciter {
                mallet.release();
            }
        });
    }

    /// Renders at most [`MAX_RUN`] samples into `output`.
    #[audio_rate]
    pub(super) fn render(&mut self, output: &mut [Excitation]) {
        let samples = output.len();
        let mut drives = [Drive::default(); MAX_RUN];
        let mut tails = [Drive::default(); MAX_RUN];
        for (drive, tail) in drives.iter_mut().zip(&mut tails).take(samples) {
            self.tail = self.tail.scaled(self.tail_fall);
            *tail = self.tail;
            let note = self.envelope.next();
            self.drive = note + *tail;
            *drive = if self.keeps_tail { self.drive } else { note };
        }
        let is_fading = self.engines.is_fading();
        let levels = self.engines.advance(samples);
        let [(_, playing), (_, leaving)] = self.engines.both_mut();
        playing.render(&levels.playing, &drives, output);
        if is_fading {
            let mut other = [Excitation::default(); MAX_RUN];
            let other = &mut other[..levels.fading];
            let drives = if levels.shares_note { &drives } else { &tails };
            leaving.render(&levels.leaving, drives, other);
            for (sum, other) in output.iter_mut().zip(other) {
                *sum = *sum + *other;
            }
        }
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "it lives in a voice, never moved"
)]
enum Exciter {
    Saw(SawExciter),
    Noise(NoiseExciter),
    Mallet(MalletExciter),
    Fm(FmExciter),
    Wavetable(WavetableExciter),
    Additive(AdditiveExciter),
}

#[inline(always)]
fn scraped(signal: ScrapedSignal, gain: f32, drive: Drive) -> Excitation {
    Excitation::tonal(gain * signal.wave, drive) + Excitation::noise(gain * signal.scrape, drive)
}

impl Exciter {
    /// Renders `output`, each sample with its gain and its drive.
    #[inline(never)]
    #[audio_rate]
    fn render(
        &mut self,
        gains: &[f32; MAX_RUN],
        drives: &[Drive; MAX_RUN],
        output: &mut [Excitation],
    ) {
        // It has its own shape and velocity: the envelope is not for it.
        const BLOW: Drive = Drive {
            burst: 1.0,
            held: 0.0,
        };
        let inputs = gains.iter().copied().zip(drives.iter().copied());
        let samples = output.iter_mut().zip(inputs);
        match self {
            Self::Saw(saw) => {
                for (output, (gain, drive)) in samples {
                    *output = scraped(saw.next(), gain, drive);
                }
            }
            Self::Noise(noise) => {
                for (output, (gain, drive)) in samples {
                    *output = Excitation::noise(gain * noise.next(), drive);
                }
            }
            Self::Mallet(mallet) => {
                for (output, (gain, _)) in samples {
                    *output = Excitation::noise(gain * mallet.next(), BLOW);
                }
            }
            Self::Fm(fm) => {
                for (output, (gain, drive)) in samples {
                    *output = scraped(fm.next(), gain, drive);
                }
            }
            Self::Wavetable(wavetable) => {
                for (output, (gain, drive)) in samples {
                    *output = scraped(wavetable.next(), gain, drive);
                }
            }
            Self::Additive(additive) => {
                for (output, (gain, drive)) in samples {
                    *output = scraped(additive.next(), gain, drive);
                }
            }
        }
    }

    fn new(engine: ExciterEngine, sample_rate: f32, voice: usize) -> Self {
        match engine {
            ExciterEngine::Saw => Self::Saw(SawExciter::new_seeded(sample_rate, voice)),
            ExciterEngine::Noise => Self::Noise(NoiseExciter::new_seeded(sample_rate, voice)),
            ExciterEngine::Mallet => Self::Mallet(MalletExciter::new_seeded(sample_rate, voice)),
            ExciterEngine::Fm => Self::Fm(FmExciter::new_seeded(sample_rate, voice)),
            ExciterEngine::Wavetable => {
                Self::Wavetable(WavetableExciter::new_seeded(sample_rate, voice))
            }
            ExciterEngine::Additive => {
                Self::Additive(AdditiveExciter::new_seeded(sample_rate, voice))
            }
        }
    }

    const fn engine(&self) -> ExciterEngine {
        match self {
            Self::Saw(_) => ExciterEngine::Saw,
            Self::Noise(_) => ExciterEngine::Noise,
            Self::Mallet(_) => ExciterEngine::Mallet,
            Self::Fm(_) => ExciterEngine::Fm,
            Self::Wavetable(_) => ExciterEngine::Wavetable,
            Self::Additive(_) => ExciterEngine::Additive,
        }
    }

    fn set(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        resonator: ResonatorEngine,
        ramp_samples: u32,
    ) {
        match self {
            Self::Saw(saw) => saw.set(&macros.saw(frequency_hz, resonator), ramp_samples),
            Self::Noise(noise) => noise.set(&macros.noise(frequency_hz), ramp_samples),
            other => other.set_of_the_others(macros, frequency_hz, resonator, ramp_samples),
        }
    }

    /// The engines besides saw and noise. Out of line: inlined, these crowd the
    /// resonator's code.
    #[inline(never)]
    #[control_rate]
    fn set_of_the_others(
        &mut self,
        macros: &Macros,
        frequency_hz: f32,
        resonator: ResonatorEngine,
        ramp_samples: u32,
    ) {
        match self {
            Self::Mallet(mallet) => {
                mallet.set(&macros.mallet(frequency_hz, resonator), ramp_samples);
            }
            Self::Fm(fm) => fm.set(&macros.fm(frequency_hz, resonator), ramp_samples),
            Self::Wavetable(wavetable) => {
                wavetable.set(&macros.wavetable(frequency_hz, resonator), ramp_samples);
            }
            Self::Additive(additive) => {
                additive.set(&macros.additive(frequency_hz, resonator), ramp_samples);
            }
            Self::Saw(_) | Self::Noise(_) => {}
        }
    }
}
