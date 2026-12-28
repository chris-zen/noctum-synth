//! One voice: an exciter that drives a resonator.
//!
//! A voice has two slots for exciter engines and two for resonator engines, with
//! delay memory for both resonators. One of each plays; the other sounds only while
//! an engine that was replaced fades out. Its modulator moves the macros, the
//! pitch and the level once per control period.

mod block;
mod exciter;
mod modulation;
mod resonator;
mod slots;

pub(crate) use block::VoiceBlock;

use noctum_core::{
    dsp::{
        dc_blocker::DcBlocker, exciter::Excitation, linear_ramp::LinearRamp,
        parameter_smoother::ParameterSmoother, soft_limit,
    },
    math::vector::Vectorised,
    voice::NoteStart,
};
use noctum_placement::{audio_rate, control_rate};

use crate::{
    CONTROL_PERIOD,
    macros::{MacroSmoother, filter_knock, glide_seconds},
    patch::{ExciterPatch, ModDestination, Patch},
    voice::{exciter::ExciterSection, modulation::Modulator, resonator::ResonatorSection},
};

/// Most samples that the parts of a voice render at a time, each for all of them
/// before the next. The settings stay the same for so long.
const MAX_RUN: usize = CONTROL_PERIOD;
const LEVEL_SMOOTHING_SECONDS: f32 = 0.005;
/// Rounds off the steps of a MIDI wheel.
const BEND_SMOOTHING_SECONDS: f32 = 0.01;
/// A released voice below this level, 100 dB down, ...
const SILENCE: f32 = 1e-5;
/// ... for this long is silent. Longer than the period of the lowest note, in
/// which a short wave passes the end of the string only once.
const SILENCE_SECONDS: f32 = 0.15;
/// Modulation takes the pitch no further than the pitch wheel takes the lowest
/// and the highest MIDI note: there is delay memory for no more.
const MODULATED_NOTES: (f32, f32) = (-2.0, 129.0);

// The sections go last: their engines are large, and what every sample reads
// stays close to the start, within reach of a short instruction.
#[repr(C)]
pub(crate) struct Voice {
    sample_rate: f32,
    /// Samples between control updates.
    control_period: u32,
    until_control: u32,
    patch: Patch,
    macros: MacroSmoother,
    note: u8,
    velocity: f32,
    /// The note as a pitch, which glides at the control rate.
    pitch: LinearRamp,
    bend: ParameterSmoother,
    bend_target: f32,
    tuning_cents: f32,
    gate: bool,
    /// Not rendered: nothing sounds until the next note.
    silent: bool,
    quiet_samples: u32,
    /// Ramp of an [`Self::apply`] that waits for the next sample. However many
    /// notes start or end before it, the coefficients are computed once: each
    /// time takes a sixth of a block with a modal resonator.
    pending_ramp: Option<u32>,
    #[cfg(test)]
    applies: u32,
    exciter_level: ParameterSmoother,
    resonator_level: ParameterSmoother,
    /// What the modulation leaves of the resonator level.
    level_gain: f32,
    dc_blocker: DcBlocker<1>,
    exciter: ExciterSection,
    resonator: ResonatorSection,
    /// Last: only the control rate reads it.
    modulator: Modulator,
}

impl Voice {
    /// `index` seeds the noise.
    pub(crate) fn new(sample_rate: f32, index: usize) -> Self {
        let patch = Patch::default();
        let level = |value| ParameterSmoother::new(value, sample_rate, LEVEL_SMOOTHING_SECONDS);
        Self {
            sample_rate,
            control_period: 1,
            until_control: 0,
            macros: MacroSmoother::new(sample_rate, &patch),
            note: 60,
            velocity: 1.0,
            pitch: LinearRamp::new(60.0),
            bend: ParameterSmoother::new(0.0, sample_rate, BEND_SMOOTHING_SECONDS),
            bend_target: 0.0,
            tuning_cents: 0.0,
            gate: false,
            silent: true,
            quiet_samples: 0,
            pending_ramp: None,
            #[cfg(test)]
            applies: 0,
            exciter: ExciterSection::new(sample_rate, index, patch.exciter.engine),
            resonator: ResonatorSection::new(sample_rate, patch.resonator.engine),
            exciter_level: level(patch.exciter.level),
            resonator_level: level(patch.resonator.level),
            level_gain: 1.0,
            dc_blocker: DcBlocker::new(sample_rate),
            modulator: Modulator::new(sample_rate, index, &patch),
            patch,
        }
    }

    /// Delay memory that [`Self::render`] needs, in samples.
    pub(crate) const fn memory_len(sample_rate: f32) -> usize {
        ResonatorSection::memory_len(sample_rate)
    }

    pub(crate) fn set_control_period(&mut self, samples: u32) {
        self.control_period = samples.max(1);
        self.until_control = 0;
        let control_rate = self.control_rate();
        self.macros.set_control_rate(control_rate);
        self.bend.set_sample_rate(control_rate);
        self.modulator.set_control_rate(control_rate);
    }

    /// Changes the sound. A sounding voice glides to it from the next control
    /// update; a silent one starts its next note with it.
    pub(crate) fn set_patch(&mut self, patch: &Patch) {
        self.modulator.set_patch(&self.patch, patch);
        self.patch = *patch;
    }

    /// Sets the tempo in beats per minute, which a clock-synced LFO runs at.
    pub(crate) fn set_tempo(&mut self, bpm: f32) {
        self.modulator.set_tempo(&self.patch, bpm);
    }

    pub(crate) const fn active_note(&self) -> Option<u8> {
        if self.gate { Some(self.note) } else { None }
    }

    pub(crate) const fn is_silent(&self) -> bool {
        self.silent
    }

    /// Strikes a note from the next sample, with the patch as it is now. A
    /// resonator that still rings is taken along to the new pitch, as a string
    /// that is stopped at another fret, or rings out if the patch has another one
    /// by now.
    pub(crate) fn strike(&mut self, note: NoteStart) {
        let was_silent = self.silent;
        let ramp_samples = if was_silent {
            self.wake();
            if let Some(start) = note.glide.start_note {
                self.pitch.set_target(f32::from(start), 0);
            }
            0
        } else {
            self.control_period
        };
        self.move_to(note.note, note.glide.enabled);
        self.velocity = note.velocity;
        self.tuning_cents = note.tuning_cents;
        self.gate = true;
        self.modulator.strike(&self.patch, note.velocity);
        self.level_gain = self.modulator.level_gain();
        if was_silent {
            self.resonator_level
                .snap(self.patch.resonator.level * self.level_gain);
        }
        // Engines that another change is about to replace still need settings.
        if !(self.exciter.plays(self.patch.exciter.engine)
            && self.resonator.plays(self.patch.resonator.engine))
        {
            self.apply_pending();
        }
        self.macros.snap(&self.patch);
        self.exciter.prepare_strike(self.patch.exciter.engine);
        self.resonator.prepare_strike(self.patch.resonator.engine);
        self.schedule_apply(ramp_samples);
        self.exciter.trigger(note.velocity);
        let ExciterPatch {
            engine,
            contour,
            level,
            ..
        } = self.patch.exciter;
        let contour_offset = self.modulator.offsets()[ModDestination::ExciterContour as usize];
        let contour = (contour + contour_offset).clamp(0.0, 1.0);
        self.resonator
            .strike(note.velocity * level * filter_knock(engine, contour));
    }

    /// Moves to another pitch without a new strike.
    pub(crate) fn retune(&mut self, note: u8, tuning_cents: f32, glide: bool) {
        self.move_to(note, glide);
        self.tuning_cents = tuning_cents;
        self.schedule_apply(self.control_period);
    }

    pub(crate) fn set_tuning_cents(&mut self, tuning_cents: f32) {
        if self.tuning_cents != tuning_cents {
            self.tuning_cents = tuning_cents;
            self.schedule_apply(self.control_period);
        }
    }

    /// Bends the pitch from the next control update.
    pub(crate) fn set_pitch_bend(&mut self, semitones: f32) {
        self.bend_target = semitones;
    }

    /// Moves the modulation wheel, from 0 to 1, from the next control update.
    pub(crate) fn set_mod_wheel(&mut self, amount: f32) {
        self.modulator.set_mod_wheel(amount);
    }

    /// Sets the key pressure, from 0 to 1, from the next control update.
    pub(crate) fn set_pressure(&mut self, amount: f32) {
        self.modulator.set_pressure(amount);
    }

    pub(crate) fn release(&mut self) {
        if self.gate {
            self.gate = false;
            self.exciter.release();
            self.modulator.release();
            self.schedule_apply(self.control_period);
        }
    }

    /// Silences the voice at once; the next note starts from nothing.
    pub(crate) fn cut(&mut self) {
        self.release();
        self.silent = true;
    }

    /// Lets `samples` pass in which the voice is silent.
    #[audio_rate]
    fn rest(&mut self, mut samples: usize) {
        while samples > 0 {
            if self.until_control == 0 {
                self.until_control = self.control_period;
                self.modulator.rest(&self.patch);
            }
            let run = samples.min(self.until_control as usize);
            self.until_control -= run as u32;
            samples -= run;
        }
    }

    /// Adds the voice to `output`. `memory` must be the same
    /// [`Self::memory_len`] samples on every call.
    #[audio_rate]
    pub(crate) fn render(&mut self, mut output: &mut [f32], memory: &mut [f32]) {
        while !output.is_empty() {
            if self.silent {
                self.rest(output.len());
                return;
            }
            if self.until_control == 0 {
                self.until_control = self.control_period;
                self.update_control();
            }
            self.apply_pending();
            let samples = output
                .len()
                .min(self.until_control as usize)
                .min(self.until_silent())
                .min(MAX_RUN);
            let (run, rest) = output.split_at_mut(samples);
            self.until_control -= samples as u32;
            self.render_run(run, memory);
            output = rest;
        }
    }

    fn update_control(&mut self) {
        self.macros.advance(&self.patch);
        self.pitch.next();
        self.bend.next_toward(self.bend_target);
        self.modulator.advance(&self.patch, self.velocity);
        self.level_gain = self.modulator.level_gain();
        self.exciter.request(self.patch.exciter.engine);
        self.resonator.request(self.patch.resonator.engine);
        self.schedule_apply(self.control_period);
    }

    /// Adds at most [`MAX_RUN`] samples, for which no setting changes and the
    /// voice does not fall silent before the last one.
    #[inline(never)]
    #[audio_rate]
    fn render_run(&mut self, output: &mut [f32], memory: &mut [f32]) {
        let mut excitation = [Excitation::default(); MAX_RUN];
        let excitation = &mut excitation[..output.len()];
        self.exciter.render(excitation);
        for excitation in &mut *excitation {
            let level = self.exciter_level.next_toward(self.patch.exciter.level);
            *excitation = excitation.scaled(level);
        }
        let mut resonance = [0.0; MAX_RUN];
        let resonance = &mut resonance[..output.len()];
        self.resonator.render(excitation, memory, resonance);
        let level = self.patch.resonator.level * self.level_gain;
        for (output, resonance) in output.iter_mut().zip(resonance) {
            let sample = self
                .dc_blocker
                .process(Vectorised::splat(*resonance))
                .lane(0);
            self.detect_silence(sample);
            *output += soft_limit(sample) * self.resonator_level.next_toward(level);
        }
    }

    /// Changes the note; the pitch follows at once or glides from where it is. A
    /// glide that is on its way there goes on as it is.
    fn move_to(&mut self, note: u8, glide: bool) {
        if glide && note == self.note && self.pitch.is_moving() {
            return;
        }
        self.note = note;
        let seconds = if glide {
            glide_seconds(self.patch.play.glide)
        } else {
            0.0
        };
        let updates = (seconds * self.control_rate()) as u32;
        self.pitch.set_target(f32::from(note), updates);
    }

    fn control_rate(&self) -> f32 {
        self.sample_rate / self.control_period as f32
    }

    /// Clears what is left of the last note and jumps to the levels of the
    /// patch.
    fn wake(&mut self) {
        self.silent = false;
        self.quiet_samples = 0;
        // An LFO that runs on would lose what has passed of the period, and drift
        // off the beat from note to note.
        if !modulation::runs_on(&self.patch.lfo) && !modulation::runs_on(&self.patch.lfo2) {
            self.until_control = self.control_period;
        }
        self.exciter.reset();
        self.resonator.reset_to(self.patch.resonator.engine);
        self.exciter_level.snap(self.patch.exciter.level);
        self.bend.snap(self.bend_target);
        self.modulator.wake(&self.patch);
        self.dc_blocker.reset_lane(0);
    }

    /// Asks for an [`Self::apply`] before the next sample. Of several ramps the
    /// shortest counts, so that a voice that woke up still jumps.
    fn schedule_apply(&mut self, ramp_samples: u32) {
        let pending = self.pending_ramp.unwrap_or(ramp_samples);
        self.pending_ramp = Some(pending.min(ramp_samples));
    }

    #[inline]
    fn apply_pending(&mut self) {
        if let Some(ramp_samples) = self.pending_ramp.take() {
            self.apply(ramp_samples);
        }
    }

    /// Hands the current pitch and macros to the engines, which reach them
    /// after `ramp_samples`.
    #[control_rate]
    fn apply(&mut self, ramp_samples: u32) {
        #[cfg(test)]
        {
            self.applies += 1;
        }
        let mut macros = self.macros.value(self.velocity);
        let offsets = self.modulator.offsets();
        macros.modulate(offsets);
        let mut semitones =
            self.pitch.value() + self.bend.value() - 69.0 + self.tuning_cents / 100.0;
        let pitch_offset = offsets[ModDestination::Pitch as usize];
        if pitch_offset != 0.0 {
            let (lowest, highest) = (MODULATED_NOTES.0 - 69.0, MODULATED_NOTES.1 - 69.0);
            semitones =
                (semitones + pitch_offset).clamp(lowest.min(semitones), highest.max(semitones));
        }
        let frequency_hz = 440.0 * libm::exp2f(semitones / 12.0);
        self.exciter.set(
            &macros,
            frequency_hz,
            self.patch.resonator.engine,
            ramp_samples,
        );
        let exciter = self.patch.exciter.engine;
        self.resonator
            .set(&macros, frequency_hz, !self.gate, exciter, ramp_samples);
    }

    #[inline]
    fn detect_silence(&mut self, sample: f32) {
        if self.gate || sample.abs() > SILENCE {
            self.quiet_samples = 0;
            return;
        }
        self.quiet_samples += 1;
        self.silent = self.quiet_samples >= self.most_quiet_samples();
    }

    /// Samples after which the voice is silent, if all of them are quiet.
    fn until_silent(&self) -> usize {
        let left = self.most_quiet_samples().saturating_sub(self.quiet_samples);
        left.max(1) as usize
    }

    fn most_quiet_samples(&self) -> u32 {
        (SILENCE_SECONDS * self.sample_rate) as u32 + 1
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::voice::NoteGlide;

    use super::*;

    const SAMPLE_RATE: f32 = 48_000.0;

    /// A chord in one block must not cost a set of coefficients per note.
    #[test]
    fn notes_between_two_samples_compute_the_coefficients_once() {
        let mut voice = Voice::new(SAMPLE_RATE, 0);
        voice.set_control_period(32);
        let note = |note| NoteStart {
            note,
            velocity: 1.0,
            key_press: true,
            tuning_cents: 0.0,
            glide: NoteGlide::default(),
        };
        let mut memory = [0.0; 14_000];
        // On a control update, between two, and on a silent voice.
        for samples_before in [32, 7, 0] {
            voice.silent |= samples_before == 0;
            if samples_before > 0 {
                voice.strike(note(48));
            }
            for _ in 0..samples_before {
                sample(&mut voice, &mut memory);
            }
            let before = voice.applies;
            for key in [60, 64, 67, 71] {
                voice.strike(note(key));
            }
            voice.release();
            voice.strike(note(72));
            voice.retune(74, 0.0, false);
            voice.set_tuning_cents(3.0);
            sample(&mut voice, &mut memory);
            assert_eq!(voice.applies - before, 1, "after {samples_before}");
        }
    }

    /// A MIDI wheel moves in steps, which are audible as such otherwise.
    #[test]
    fn the_wheel_bends_the_pitch_smoothly() {
        let mut voice = Voice::new(SAMPLE_RATE, 0);
        voice.set_control_period(32);
        voice.strike(NoteStart {
            note: 60,
            velocity: 1.0,
            key_press: true,
            tuning_cents: 0.0,
            glide: NoteGlide::default(),
        });
        voice.set_pitch_bend(2.0);
        let mut memory = [0.0; 14_000];
        let mut bend_after = |samples: usize| {
            for _ in 0..samples {
                sample(&mut voice, &mut memory);
            }
            voice.bend.value()
        };
        let soon = bend_after(96);
        assert!((0.01..1.0).contains(&soon), "{soon}");
        assert!((bend_after(4_800) - 2.0).abs() < 0.01);
    }

    fn sample(voice: &mut Voice, memory: &mut [f32]) -> f32 {
        let mut output = [0.0];
        voice.render(&mut output, memory);
        output[0]
    }
}
