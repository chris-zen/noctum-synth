//! The source engine with the Prophet Rev2 architecture: oscillator 1 and 2,
//! the sub oscillator, noise, their mix, hard sync and slop.
//!
//! [`HesperEngine`] is generic over the oscillator it mixes (`Osc`), so the
//! same architecture runs with either oscillator in `noctum_core::dsp::oscillator`.
//!
//! The voice drives it through [`SourceEngine`]. Parameters arrive through
//! [`SourceEngine::set_param`] and [`SourceEngine::apply_params`]. They are
//! stored as requested values and reach the audio on the next
//! [`SourceEngine::update_control`]; [`SourceEngine::render_audio`] then
//! produces one sample per call.

#[cfg(feature = "engine-measured")]
use noctum_core::dsp::MeasuredOscillator;
use noctum_core::{
    REV2_SHAPE_MOD_CENTER,
    dsp::{
        BandlimitingMethod, Waveform,
        noise::WhiteNoise,
        oscillator::{
            analog_oscillator::{AnalogOscillator, LaneMask, OscillatorStep},
            analog_sub_oscillator::AnalogSubOscillator,
        },
    },
    math::F32,
    profiling::{RenderContext, RenderStage},
    voice::block_layout::{BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32},
};
use noctum_placement::{audio_rate, control_rate};

use crate::instrument::{
    ParamId, VoiceParam,
    patch::{LayerPatch, OscillatorPatch},
    voice::{
        keyboard_pitch::{DEFAULT_NOTE_SEMITONES, KeyboardSemitones},
        source::{OscParam, OscSlot, SourceEngine, SourceParam},
    },
};

/// The parameters of the Rev2 architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HesperParam {
    /// A parameter of oscillator 1 or 2.
    Osc(OscSlot, OscParam),
    /// Balance between oscillator 1 and 2.
    Mix,
    SubLevel,
    NoiseLevel,
    /// Oscillator 2 restarts oscillator 1.
    HardSync,
    /// Random detune between the oscillators.
    Slop,
}

// Rev2 Osc Freq home (panel C2). Key-on zero transpose: pitch = note + (raw - 24).
const FREQ_HOME_SEMITONES: f32 = 24.0;
// Key-off reference (MIDI note 36). With raw at home, Key off plays ~65 Hz; raw 0 ≈ 16 Hz.
const KEY_OFF_REF_SEMITONES: f32 = 36.0;
const OSC1_SEED_ROLE: usize = 0;
const OSC2_SEED_ROLE: usize = 1;
const NOISE_SEED_ROLE: usize = 2;

trait EngineOscillator {
    fn set_waveform(&mut self, waveform: Waveform);
    fn set_shape_lanes(&mut self, shape: VoicesVecF32);
    fn set_enabled(&mut self, enabled: bool);
    fn set_frequency(&mut self, frequency: VoicesVecF32);
    fn frequency_hz(&self) -> VoicesVecF32;
    fn phase_increment(&self) -> VoicesVecF32;
    fn update_control(&mut self, context: &mut RenderContext<'_>);
    fn set_slop_lanes(&mut self, amount: VoicesVecF32);
    fn trigger_lane(&mut self, lane: usize, reset_phase: bool);
    fn hard_sync_reset(&mut self, reset: LaneMask<BLOCK_REGISTERS>, subsample_offset: VoicesVecF32);
    fn render_audio(&mut self, context: &mut RenderContext<'_>) -> OscillatorStep<BLOCK_REGISTERS>;
}

macro_rules! impl_engine_oscillator {
    ($source:ty) => {
        impl EngineOscillator for $source {
            fn set_waveform(&mut self, waveform: Waveform) {
                self.set_waveform(waveform);
            }

            fn set_shape_lanes(&mut self, shape: VoicesVecF32) {
                self.set_shape_lanes(shape);
            }

            fn set_enabled(&mut self, enabled: bool) {
                self.set_enabled(enabled);
            }

            fn set_frequency(&mut self, frequency: VoicesVecF32) {
                self.set_frequency(frequency);
            }

            fn frequency_hz(&self) -> VoicesVecF32 {
                self.frequency_hz()
            }

            fn phase_increment(&self) -> VoicesVecF32 {
                self.phase_increment()
            }

            #[control_rate]
            fn update_control(&mut self, context: &mut RenderContext<'_>) {
                self.update_control(context);
            }

            fn set_slop_lanes(&mut self, amount: VoicesVecF32) {
                self.set_slop_lanes(amount);
            }

            fn trigger_lane(&mut self, lane: usize, reset_phase: bool) {
                self.trigger_lane(lane, reset_phase);
            }

            fn hard_sync_reset(
                &mut self,
                reset: LaneMask<BLOCK_REGISTERS>,
                subsample_offset: VoicesVecF32,
            ) {
                self.hard_sync_reset(reset, subsample_offset);
            }

            #[audio_rate]
            fn render_audio(
                &mut self,
                context: &mut RenderContext<'_>,
            ) -> OscillatorStep<BLOCK_REGISTERS> {
                self.render_audio(context)
            }
        }
    };
}

impl_engine_oscillator!(AnalogOscillator<BLOCK_REGISTERS>);
#[cfg(feature = "engine-measured")]
impl_engine_oscillator!(MeasuredOscillator<BLOCK_REGISTERS>);

/// The Rev2 source engine of one voice block: two oscillators, the sub
/// oscillator and noise.
///
/// Aligned to a cache line so that where its vectors fall does not depend on
/// the fields around it; without this, changes elsewhere in the voice move
/// render time by up to about one percent on desktop.
#[repr(align(64))]
pub struct HesperEngine<Osc = AnalogOscillator<BLOCK_REGISTERS>> {
    osc1: Osc,
    osc2: Osc,
    sub_osc: AnalogSubOscillator<BLOCK_REGISTERS>,
    noise: WhiteNoise<BLOCK_REGISTERS>,
    requested: RequestedParams,
    applied: AppliedParams,
    dirty: DirtyFlags,
    last_modulation: OscillatorModulation,
    keyboard_semitones: KeyboardSemitones,
}

impl HesperEngine<AnalogOscillator<BLOCK_REGISTERS>> {
    #[cfg(test)]
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    pub fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        let first_voice = block_index * VOICES_PER_BLOCK;
        Self::with_sources(
            AnalogOscillator::new_engine_seeded(sample_rate, first_voice, OSC1_SEED_ROLE),
            AnalogOscillator::new_engine_seeded(sample_rate, first_voice, OSC2_SEED_ROLE),
            WhiteNoise::new_seeded(first_voice, NOISE_SEED_ROLE),
        )
    }

    pub fn set_bandlimiting_method(&mut self, method: BandlimitingMethod) {
        self.osc1.set_bandlimiting_method(method);
        self.osc2.set_bandlimiting_method(method);
    }
}

#[cfg(feature = "engine-measured")]
impl HesperEngine<MeasuredOscillator<BLOCK_REGISTERS>> {
    pub fn new_measured_seeded(
        sample_rate: f32,
        bank: noctum_core::dsp::MeasuredBank,
        block_index: usize,
    ) -> Self {
        let first_voice = block_index * VOICES_PER_BLOCK;
        Self::with_sources(
            MeasuredOscillator::new_seeded(bank, sample_rate, first_voice, OSC1_SEED_ROLE),
            MeasuredOscillator::new_seeded(bank, sample_rate, first_voice, OSC2_SEED_ROLE),
            WhiteNoise::new_seeded(first_voice, NOISE_SEED_ROLE),
        )
    }

    pub fn set_measured_bank(&mut self, bank: noctum_core::dsp::MeasuredBank) {
        self.osc1.set_bank(bank);
        self.osc2.set_bank(bank);
    }

    pub(crate) fn measured_support_status(&self) -> noctum_core::dsp::MeasuredSupportStatus {
        self.osc1.support_status()
    }
}

#[allow(private_bounds)]
impl<Osc: EngineOscillator> SourceEngine for HesperEngine<Osc> {
    type ParamId = HesperParam;

    fn param(id: ParamId) -> Option<HesperParam> {
        match id {
            ParamId::Source(SourceParam::Hesper(param)) => Some(param),
            // The voice-level drift control drives the same slop.
            ParamId::Voice(VoiceParam::AnalogDrift) => Some(HesperParam::Slop),
            _ => None,
        }
    }

    fn apply_params(&mut self, patch: &LayerPatch) {
        self.apply_oscillator_patch(0, &patch.osc1);
        self.apply_oscillator_patch(1, &patch.osc2);
        self.set_osc1_level(patch.osc1.level);
        self.set_osc2_level(patch.osc2.level);
        self.set_mix(patch.osc_mix);
        self.set_sub_octave(patch.sub_osc_level);
        self.set_noise(patch.noise_level);
        self.set_sync(patch.hard_sync);
        self.set_slop(patch.osc_slop);
    }

    fn set_param(&mut self, param: HesperParam, value: f32) -> bool {
        let flag = value >= 0.5;
        match param {
            HesperParam::Osc(OscSlot::Osc1, param) => match param {
                OscParam::Waveform => self.set_osc1_waveform(Waveform::from_index(value as usize)),
                OscParam::Enabled => self.set_osc1_enabled(flag),
                OscParam::Pitch => self.set_osc1_frequency_semitones(value),
                OscParam::FineTune => self.set_osc1_fine_tune_cents(value),
                OscParam::Shape => self.set_osc1_shape_mod(value),
                OscParam::Level => self.set_osc1_level(value),
                OscParam::NoteReset => self.set_osc1_note_reset(flag),
                OscParam::KeyTrack => self.set_osc1_keyboard_on(flag),
                // Glide belongs to the keyboard pitch, not to the engine.
                OscParam::Glide => return false,
            },
            HesperParam::Osc(OscSlot::Osc2, param) => match param {
                OscParam::Waveform => self.set_osc2_waveform(Waveform::from_index(value as usize)),
                OscParam::Enabled => self.set_osc2_enabled(flag),
                OscParam::Pitch => self.set_osc2_frequency_semitones(value),
                OscParam::FineTune => self.set_osc2_fine_tune_cents(value),
                OscParam::Shape => self.set_osc2_shape_mod(value),
                OscParam::Level => self.set_osc2_level(value),
                OscParam::NoteReset => self.set_osc2_note_reset(flag),
                OscParam::KeyTrack => self.set_osc2_keyboard_on(flag),
                OscParam::Glide => return false,
            },
            HesperParam::Mix => self.set_mix(value),
            HesperParam::SubLevel => self.set_sub_octave(value),
            HesperParam::NoiseLevel => self.set_noise(value),
            HesperParam::HardSync => self.set_sync(flag),
            HesperParam::Slop => self.set_slop(value),
        }
        true
    }

    fn set_note_frequency(&mut self, note_frequency_hz: VoicesVecF32) {
        let semitones: VoicesArrayOf<f32> =
            note_frequency_hz.into_array().map(frequency_to_semitones);
        self.set_keyboard_pitch([semitones; 2]);
    }

    fn note_on(&mut self, lane: usize, note_frequency_hz: VoicesVecF32) {
        let target: VoicesArrayOf<f32> = note_frequency_hz.into_array().map(frequency_to_semitones);
        for pitch in &mut self.keyboard_semitones {
            pitch[lane] = target[lane];
        }
        self.dirty.pitch = true;
        self.trigger_lane(lane);
    }

    fn trigger_note(&mut self, lane: usize, keyboard: KeyboardSemitones) {
        self.set_keyboard_pitch(keyboard);
        self.trigger_lane(lane);
    }

    fn set_keyboard_pitch(&mut self, keyboard: KeyboardSemitones) {
        self.keyboard_semitones = keyboard;
        self.dirty.pitch = true;
    }

    /// Resolves requested settings and external modulation on a control tick.
    #[control_rate]
    fn update_control(
        &mut self,
        keyboard: Option<KeyboardSemitones>,
        modulation: &OscillatorModulation,
        ctx: &mut RenderContext<'_>,
    ) {
        noctum_core::profiler_begin!(ctx, RenderStage::OscillatorControl);
        if let Some(keyboard) = keyboard
            && self.keyboard_semitones != keyboard
        {
            self.keyboard_semitones = keyboard;
            self.dirty.pitch = true;
        }
        let old = &self.last_modulation;
        self.dirty.pitch |= modulation.osc1_frequency_semitones != old.osc1_frequency_semitones
            || modulation.osc2_frequency_semitones != old.osc2_frequency_semitones;
        self.dirty.shape |=
            modulation.osc1_shape != old.osc1_shape || modulation.osc2_shape != old.osc2_shape;
        self.dirty.slop |= modulation.slop != old.slop;
        self.dirty.mix |= modulation.mix != old.mix
            || modulation.osc1_level != old.osc1_level
            || modulation.osc2_level != old.osc2_level
            || modulation.sub_level != old.sub_level
            || modulation.noise_level != old.noise_level;
        if self.dirty.source {
            self.osc1.set_enabled(self.requested.osc1.enabled);
            self.osc2.set_enabled(self.requested.osc2.enabled);
            self.osc1.set_waveform(self.requested.osc1.waveform);
            self.osc2.set_waveform(self.requested.osc2.waveform);
            self.applied.note_reset = [
                self.requested.osc1.note_reset,
                self.requested.osc2.note_reset,
            ];
            self.dirty.mix = true;
        }
        if self.dirty.pitch {
            self.update_frequencies_modulated(
                modulation.osc1_frequency_semitones,
                modulation.osc2_frequency_semitones,
            );
        }
        if self.dirty.shape {
            self.osc1.set_shape_lanes(modulated_shape(
                self.requested.osc1.shape_mod,
                modulation.osc1_shape,
            ));
            self.osc2.set_shape_lanes(modulated_shape(
                self.requested.osc2.shape_mod,
                modulation.osc2_shape,
            ));
        }
        if self.dirty.slop {
            let slop = (VoicesVecF32::splat(self.requested.osc_slop) + modulation.slop)
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            self.osc1.set_slop_lanes(slop);
            self.osc2.set_slop_lanes(slop);
        }
        if self.dirty.mix {
            let sub_level = (VoicesVecF32::splat(self.requested.sub_octave) + modulation.sub_level)
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            let noise_level = (VoicesVecF32::splat(self.requested.noise) + modulation.noise_level)
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            let mix = (VoicesVecF32::splat(self.requested.osc_mix) + modulation.mix)
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            let osc1_gain = ((VoicesVecF32::splat(1.0) - mix)
                * VoicesVecF32::splat(self.requested.osc1_level)
                + modulation.osc1_level)
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            let osc2_gain = (mix * VoicesVecF32::splat(self.requested.osc2_level)
                + modulation.osc2_level)
                .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0));
            self.applied = AppliedParams {
                osc1_gain,
                osc2_gain,
                sub_level,
                noise_level,
                sync_enabled: self.requested.sync && self.requested.osc2.enabled,
                audio_source_active: (self.requested.osc1.enabled
                    && osc1_gain != VoicesVecF32::ZERO)
                    || (self.requested.osc2.enabled && osc2_gain != VoicesVecF32::ZERO)
                    || sub_level != VoicesVecF32::ZERO
                    || noise_level != VoicesVecF32::ZERO,
                note_reset: self.applied.note_reset,
            };
        }
        self.last_modulation = *modulation;
        self.dirty = DirtyFlags::default();
        noctum_core::profiler_end!(ctx, RenderStage::OscillatorControl);
        self.osc1.update_control(ctx);
        self.osc2.update_control(ctx);
    }

    /// Renders using only applied controls and audio-rate source state.
    #[audio_rate]
    fn render_audio(&mut self, ctx: &mut RenderContext<'_>) -> SourceOutput {
        let osc2_step = self.osc2.render_audio(ctx);
        if self.applied.sync_enabled {
            self.osc1
                .hard_sync_reset(osc2_step.wrapped, osc2_step.subsample_offset);
        }
        let osc1 = self.osc1.render_audio(ctx).output;
        noctum_core::profiler_begin!(ctx, RenderStage::OscillatorMix);
        let osc2 = osc2_step.output;
        let sub = if self.applied.sub_level == VoicesVecF32::ZERO {
            VoicesVecF32::ZERO
        } else {
            self.sub_osc.render_audio(self.osc1.phase_increment()) * self.applied.sub_level
        };
        let noise = if self.applied.noise_level == VoicesVecF32::ZERO {
            VoicesVecF32::ZERO
        } else {
            self.noise.render_audio() * self.applied.noise_level
        };
        let audio = osc1 * self.applied.osc1_gain + osc2 * self.applied.osc2_gain + sub + noise;

        noctum_core::profiler_end!(ctx, RenderStage::OscillatorMix);
        SourceOutput {
            osc1,
            osc2,
            sub,
            noise,
            audio,
            audio_source_active: self.applied.audio_source_active,
        }
    }
}

#[allow(private_bounds)]
impl<Osc: EngineOscillator> HesperEngine<Osc> {
    fn with_sources(osc1: Osc, osc2: Osc, noise: WhiteNoise<BLOCK_REGISTERS>) -> Self {
        let mut engine = Self {
            osc1,
            osc2,
            sub_osc: AnalogSubOscillator::default(),
            noise,
            requested: RequestedParams::default(),
            applied: AppliedParams::default(),
            dirty: DirtyFlags::all(),
            last_modulation: OscillatorModulation::default(),
            keyboard_semitones: [[DEFAULT_NOTE_SEMITONES; VOICES_PER_BLOCK]; 2],
        };
        let mut context = noctum_core::create_render_context!();
        engine.update_control(None, &OscillatorModulation::default(), &mut context);
        engine
    }

    #[cfg(test)]
    pub(crate) fn params(&self) -> &RequestedParams {
        &self.requested
    }

    /// The settings and note pitch a replacing engine takes over.
    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
    pub(crate) fn handover(&self) -> (&RequestedParams, KeyboardSemitones) {
        (&self.requested, self.keyboard_semitones)
    }

    /// Takes over the settings and note pitch of the fast engine this one
    /// replaces in the slot. Phase and history start fresh.
    #[cfg(all(feature = "engine-analog", feature = "engine-analog-fast"))]
    pub(crate) fn continue_from_fast(&mut self, previous: &super::hesper_fast::HesperFastEngine) {
        let (requested, keyboard) = previous.handover();
        self.requested = requested.clone();
        self.keyboard_semitones = keyboard;
        self.dirty = DirtyFlags::all();
    }

    /// Frequency oscillator 1 is running at, after tuning, glide and slop.
    pub fn osc1_frequency_hz(&self) -> VoicesVecF32 {
        self.osc1.frequency_hz()
    }

    /// Takes over the settings and note pitch of the engine this one replaces
    /// in the slot. Phase and history start fresh.
    #[cfg(all(feature = "engine-analog", feature = "engine-measured"))]
    pub(crate) fn continue_from<PreviousOsc: EngineOscillator>(
        &mut self,
        previous: &HesperEngine<PreviousOsc>,
    ) {
        self.requested = previous.requested.clone();
        self.keyboard_semitones = previous.keyboard_semitones;
        self.dirty = DirtyFlags::all();
    }

    fn apply_oscillator_patch(&mut self, index: usize, patch: &OscillatorPatch) {
        let waveform = Waveform::from_index(patch.waveform as usize);
        match index {
            0 => {
                self.set_osc1_waveform(waveform);
                self.set_osc1_enabled(patch.enabled);
                self.set_osc1_frequency_semitones(patch.frequency);
                self.set_osc1_fine_tune_cents(patch.fine_tune);
                self.set_osc1_shape_mod(patch.shape_mod);
                self.set_osc1_note_reset(patch.note_reset);
                self.set_osc1_keyboard_on(patch.keyboard_on);
            }
            _ => {
                self.set_osc2_waveform(waveform);
                self.set_osc2_enabled(patch.enabled);
                self.set_osc2_frequency_semitones(patch.frequency);
                self.set_osc2_fine_tune_cents(patch.fine_tune);
                self.set_osc2_shape_mod(patch.shape_mod);
                self.set_osc2_note_reset(patch.note_reset);
                self.set_osc2_keyboard_on(patch.keyboard_on);
            }
        }
    }

    fn set_osc1_enabled(&mut self, enabled: bool) {
        let value = enabled;
        if self.requested.osc1.enabled != value {
            self.requested.osc1.enabled = value;
            self.dirty.source = true;
        }
    }

    fn set_osc2_enabled(&mut self, enabled: bool) {
        let value = enabled;
        if self.requested.osc2.enabled != value {
            self.requested.osc2.enabled = value;
            self.dirty.source = true;
        }
    }

    fn set_osc1_waveform(&mut self, waveform: Waveform) {
        let value = waveform;
        if self.requested.osc1.waveform != value {
            self.requested.osc1.waveform = value;
            self.dirty.source = true;
        }
    }

    fn set_osc2_waveform(&mut self, waveform: Waveform) {
        let value = waveform;
        if self.requested.osc2.waveform != value {
            self.requested.osc2.waveform = value;
            self.dirty.source = true;
        }
    }

    fn set_osc1_frequency_semitones(&mut self, semitones: f32) {
        let value = semitones.clamp(0.0, 120.0);
        if self.requested.osc1.frequency_semitones != value {
            self.requested.osc1.frequency_semitones = value;
            self.dirty.pitch = true;
        }
    }

    fn set_osc2_frequency_semitones(&mut self, semitones: f32) {
        let value = semitones.clamp(0.0, 120.0);
        if self.requested.osc2.frequency_semitones != value {
            self.requested.osc2.frequency_semitones = value;
            self.dirty.pitch = true;
        }
    }

    fn set_osc1_fine_tune_cents(&mut self, cents: f32) {
        let value = cents.clamp(-50.0, 50.0);
        if self.requested.osc1.fine_tune_cents != value {
            self.requested.osc1.fine_tune_cents = value;
            self.dirty.pitch = true;
        }
    }

    fn set_osc2_fine_tune_cents(&mut self, cents: f32) {
        let value = cents.clamp(-50.0, 50.0);
        if self.requested.osc2.fine_tune_cents != value {
            self.requested.osc2.fine_tune_cents = value;
            self.dirty.pitch = true;
        }
    }

    fn set_osc1_shape_mod(&mut self, shape_mod: f32) {
        let value = shape_mod.clamp(0.0, 1.0);
        if self.requested.osc1.shape_mod != value {
            self.requested.osc1.shape_mod = value;
            self.dirty.shape = true;
        }
    }

    fn set_osc2_shape_mod(&mut self, shape_mod: f32) {
        let value = shape_mod.clamp(0.0, 1.0);
        if self.requested.osc2.shape_mod != value {
            self.requested.osc2.shape_mod = value;
            self.dirty.shape = true;
        }
    }

    fn set_osc1_note_reset(&mut self, note_reset: bool) {
        let value = note_reset;
        if self.requested.osc1.note_reset != value {
            self.requested.osc1.note_reset = value;
            self.dirty.source = true;
        }
    }

    fn set_osc2_note_reset(&mut self, note_reset: bool) {
        let value = note_reset;
        if self.requested.osc2.note_reset != value {
            self.requested.osc2.note_reset = value;
            self.dirty.source = true;
        }
    }

    fn set_osc1_keyboard_on(&mut self, keyboard_on: bool) {
        let value = keyboard_on;
        if self.requested.osc1.keyboard_on != value {
            self.requested.osc1.keyboard_on = value;
            self.dirty.pitch = true;
        }
    }

    fn set_osc2_keyboard_on(&mut self, keyboard_on: bool) {
        let value = keyboard_on;
        if self.requested.osc2.keyboard_on != value {
            self.requested.osc2.keyboard_on = value;
            self.dirty.pitch = true;
        }
    }

    fn set_sync(&mut self, sync: bool) {
        let value = sync;
        if self.requested.sync != value {
            self.requested.sync = value;
            self.dirty.mix = true;
        }
    }

    /// Oscillator 1 level into the mixer; the mix balance scales it further.
    fn set_osc1_level(&mut self, level: f32) {
        let value = level.clamp(0.0, 1.0);
        if self.requested.osc1_level != value {
            self.requested.osc1_level = value;
            self.dirty.mix = true;
        }
    }

    /// Oscillator 2 level into the mixer; the mix balance scales it further.
    fn set_osc2_level(&mut self, level: f32) {
        let value = level.clamp(0.0, 1.0);
        if self.requested.osc2_level != value {
            self.requested.osc2_level = value;
            self.dirty.mix = true;
        }
    }

    fn set_mix(&mut self, mix: f32) {
        let value = mix.clamp(0.0, 1.0);
        if self.requested.osc_mix != value {
            self.requested.osc_mix = value;
            self.dirty.mix = true;
        }
    }

    fn set_sub_octave(&mut self, level: f32) {
        let value = level.clamp(0.0, 1.0);
        if self.requested.sub_octave != value {
            self.requested.sub_octave = value;
            self.dirty.mix = true;
        }
    }

    fn set_noise(&mut self, level: f32) {
        let value = level.clamp(0.0, 1.0);
        if self.requested.noise != value {
            self.requested.noise = value;
            self.dirty.mix = true;
        }
    }

    fn set_slop(&mut self, slop: f32) {
        let value = slop.clamp(0.0, 1.0);
        if self.requested.osc_slop != value {
            self.requested.osc_slop = value;
            self.dirty.slop = true;
        }
    }

    fn trigger_lane(&mut self, lane: usize) {
        self.osc1.trigger_lane(lane, self.applied.note_reset[0]);
        self.osc2.trigger_lane(lane, self.applied.note_reset[1]);
        if self.applied.note_reset[0] {
            self.sub_osc.reset_lane(lane);
        }
    }

    fn update_frequencies_modulated(
        &mut self,
        osc1_frequency_mod_semitones: VoicesVecF32,
        osc2_frequency_mod_semitones: VoicesVecF32,
    ) {
        let osc1 = oscillator_frequency(
            VoicesVecF32::from_array(self.keyboard_semitones[0]),
            &self.requested.osc1,
            osc1_frequency_mod_semitones,
        );
        let osc2 = oscillator_frequency(
            VoicesVecF32::from_array(self.keyboard_semitones[1]),
            &self.requested.osc2,
            osc2_frequency_mod_semitones,
        );
        self.osc1.set_frequency(osc1);
        self.osc2.set_frequency(osc2);
    }
}

#[cfg(test)]
fn osc_mix_to_gains(mix: f32) -> (f32, f32) {
    let osc2 = mix.clamp(0.0, 1.0);
    (1.0 - osc2, osc2)
}

/// Per-lane modulation offsets applied before the engine renders.
#[derive(Clone, Copy, PartialEq)]
pub struct OscillatorModulation {
    /// Additive normalized slop modulation, resolved against the requested base amount.
    pub slop: VoicesVecF32,
    pub osc1_frequency_semitones: VoicesVecF32,
    pub osc2_frequency_semitones: VoicesVecF32,
    pub osc1_shape: VoicesVecF32,
    pub osc2_shape: VoicesVecF32,
    pub sub_level: VoicesVecF32,
    pub noise_level: VoicesVecF32,
    pub mix: VoicesVecF32,
    pub osc1_level: VoicesVecF32,
    pub osc2_level: VoicesVecF32,
}

impl Default for OscillatorModulation {
    fn default() -> Self {
        Self {
            slop: VoicesVecF32::ZERO,
            osc1_frequency_semitones: VoicesVecF32::ZERO,
            osc2_frequency_semitones: VoicesVecF32::ZERO,
            osc1_shape: VoicesVecF32::ZERO,
            osc2_shape: VoicesVecF32::ZERO,
            sub_level: VoicesVecF32::ZERO,
            noise_level: VoicesVecF32::ZERO,
            mix: VoicesVecF32::ZERO,
            osc1_level: VoicesVecF32::ZERO,
            osc2_level: VoicesVecF32::ZERO,
        }
    }
}

/// Raw per-oscillator outputs and the mixed audio bus for one sample step.
pub struct SourceOutput {
    pub osc1: VoicesVecF32,
    pub osc2: VoicesVecF32,
    pub sub: VoicesVecF32,
    pub noise: VoicesVecF32,
    pub audio: VoicesVecF32,
    /// True when a configured source is audibly feeding the filter input.
    pub audio_source_active: bool,
}

/// LayerPatch-level settings for the full Rev2 engine.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RequestedParams {
    pub osc1: OscillatorParams,
    pub osc2: OscillatorParams,
    pub sync: bool,
    pub osc_mix: f32,
    /// Level of each oscillator before the mix balance, `0.0..=1.0`.
    pub osc1_level: f32,
    pub osc2_level: f32,
    pub sub_octave: f32,
    pub noise: f32,
    pub osc_slop: f32,
}

impl Default for RequestedParams {
    fn default() -> Self {
        let osc2 = OscillatorParams {
            enabled: false,
            ..Default::default()
        };
        Self {
            osc1: OscillatorParams::default(),
            osc2,
            sync: false,
            osc_mix: 0.0,
            osc1_level: 1.0,
            osc2_level: 1.0,
            sub_octave: 0.0,
            noise: 0.0,
            osc_slop: 0.0,
        }
    }
}

/// Settings for a single analog oscillator (waveform, tuning, keyboard tracking, etc.).
#[derive(Debug, Clone, PartialEq)]
pub struct OscillatorParams {
    pub enabled: bool,
    pub waveform: Waveform,
    pub frequency_semitones: f32,
    pub fine_tune_cents: f32,
    pub shape_mod: f32,
    pub keyboard_on: bool,
    pub note_reset: bool,
}

impl Default for OscillatorParams {
    fn default() -> Self {
        Self {
            enabled: true,
            waveform: Waveform::Saw,
            frequency_semitones: FREQ_HOME_SEMITONES,
            fine_tune_cents: 0.0,
            shape_mod: REV2_SHAPE_MOD_CENTER,
            keyboard_on: true,
            note_reset: true,
        }
    }
}

fn modulated_shape(shape_mod: f32, modulation: VoicesVecF32) -> VoicesVecF32 {
    (VoicesVecF32::splat(shape_mod) + modulation)
        .clamp(VoicesVecF32::ZERO, VoicesVecF32::splat(1.0))
}

fn oscillator_frequency(
    note_semitones: VoicesVecF32,
    params: &OscillatorParams,
    mod_semitones: VoicesVecF32,
) -> VoicesVecF32 {
    let keyboard_semitones = if params.keyboard_on {
        note_semitones
    } else {
        VoicesVecF32::splat(KEY_OFF_REF_SEMITONES)
    };
    let semitone_offset = params.frequency_semitones - FREQ_HOME_SEMITONES;
    let scalar_semitones = semitone_offset + params.fine_tune_cents / 100.0;
    let total_semitones =
        keyboard_semitones + VoicesVecF32::splat(scalar_semitones) + mod_semitones;
    VoicesVecF32::splat(440.0)
        * ((total_semitones - VoicesVecF32::splat(69.0)) * VoicesVecF32::splat(1.0 / 12.0)).exp2()
}

pub(super) fn frequency_to_semitones(frequency_hz: f32) -> f32 {
    69.0 + 12.0
        * F32(frequency_hz.max(f32::MIN_POSITIVE) / 440.0)
            .accurate_log2()
            .as_f32()
}

#[derive(Clone, Copy, Default)]
struct AppliedParams {
    osc1_gain: VoicesVecF32,
    osc2_gain: VoicesVecF32,
    sub_level: VoicesVecF32,
    noise_level: VoicesVecF32,
    sync_enabled: bool,
    audio_source_active: bool,
    note_reset: [bool; 2],
}

#[derive(Default)]
struct DirtyFlags {
    pitch: bool,
    shape: bool,
    source: bool,
    mix: bool,
    slop: bool,
}
impl DirtyFlags {
    fn all() -> Self {
        Self {
            pitch: true,
            shape: true,
            source: true,
            mix: true,
            slop: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HesperEngine, OscillatorModulation, SourceEngine, Waveform, osc_mix_to_gains};
    use noctum_core::{
        tuning::midi_to_hz,
        voice::block_layout::{VOICES_PER_BLOCK, VoicesVecF32},
    };

    use crate::instrument::{GlideMode, voice::keyboard_pitch::KeyboardPitch};

    const SAMPLE_RATE: f32 = 44_100.0;

    fn next(engine: &mut HesperEngine, modulation: OscillatorModulation) -> super::SourceOutput {
        let mut ctx = noctum_core::create_render_context!();
        {
            engine.update_control(None, &modulation, &mut ctx);
            engine.render_audio(&mut ctx)
        }
    }

    fn settle(engine: &mut HesperEngine, frames: usize) {
        for _ in 0..frames {
            next(engine, OscillatorModulation::default());
        }
    }

    #[test]
    fn between_tick_parameter_edits_wait_for_the_next_control_update() {
        let mut engine = HesperEngine::new(48_000.0);
        engine.set_osc1_enabled(false);
        let mut ctx = noctum_core::create_render_context!();
        for sample in 0..12 {
            if sample == 6 {
                engine.set_noise(1.0);
            }
            if sample % 4 == 0 {
                engine.update_control(None, &OscillatorModulation::default(), &mut ctx);
            }
            let output = engine.render_audio(&mut ctx);
            if sample < 8 {
                assert_eq!(output.noise, VoicesVecF32::ZERO);
                assert!(!output.audio_source_active);
            } else {
                assert_ne!(output.noise, VoicesVecF32::ZERO);
                assert!(output.audio_source_active);
            }
        }
    }

    #[test]
    fn base_shape_edit_preserves_held_external_modulation() {
        let mut engine = HesperEngine::new(48_000.0);
        let modulation = OscillatorModulation {
            osc1_shape: VoicesVecF32::splat(0.2),
            ..Default::default()
        };
        let mut ctx = noctum_core::create_render_context!();
        engine.set_osc1_shape_mod(0.3);
        engine.update_control(None, &modulation, &mut ctx);
        engine.set_osc1_shape_mod(0.6);
        engine.update_control(None, &modulation, &mut ctx);
        let mut expected = HesperEngine::new(48_000.0);
        expected.set_osc1_shape_mod(0.8);
        expected.update_control(None, &OscillatorModulation::default(), &mut ctx);
        for _ in 0..256 {
            assert_eq!(
                engine.render_audio(&mut ctx).audio,
                expected.render_audio(&mut ctx).audio
            );
        }
    }

    #[test]
    fn note_reset_off_advances_phase_before_first_note() {
        let frequency = VoicesVecF32::splat(midi_to_hz(60));
        let mut immediate = HesperEngine::new(SAMPLE_RATE);
        let mut delayed = HesperEngine::new(SAMPLE_RATE);
        immediate.set_osc1_note_reset(false);
        delayed.set_osc1_note_reset(false);

        settle(&mut delayed, 137);
        immediate.note_on(0, frequency);
        delayed.note_on(0, frequency);

        let immediate_sample = next(&mut immediate, OscillatorModulation::default())
            .osc1
            .lane(0);
        let delayed_sample = next(&mut delayed, OscillatorModulation::default())
            .osc1
            .lane(0);
        assert!(
            (immediate_sample - delayed_sample).abs() > 0.1,
            "a delayed first note should inherit an advanced free-running phase"
        );
    }

    #[test]
    fn disabled_osc2_keeps_advancing_when_note_reset_is_off() {
        let frequency = VoicesVecF32::splat(220.0);
        let mut audible = HesperEngine::new(SAMPLE_RATE);
        let mut muted = HesperEngine::new(SAMPLE_RATE);
        for engine in [&mut audible, &mut muted] {
            engine.set_osc2_enabled(true);
            engine.set_osc2_note_reset(false);
            engine.note_on(0, frequency);
        }

        muted.set_osc2_enabled(false);
        settle(&mut audible, 137);
        settle(&mut muted, 137);
        muted.set_osc2_enabled(true);

        let audible_sample = next(&mut audible, OscillatorModulation::default())
            .osc2
            .lane(0);
        let muted_sample = next(&mut muted, OscillatorModulation::default())
            .osc2
            .lane(0);
        assert!(
            (audible_sample - muted_sample).abs() < 1e-6,
            "muting oscillator 2 must not freeze its free-running phase"
        );
    }

    #[test]
    fn output_reports_whether_an_audio_source_drives_the_filter() {
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        assert!(next(&mut engine, OscillatorModulation::default()).audio_source_active);

        engine.set_mix(1.0);
        assert!(
            !next(&mut engine, OscillatorModulation::default()).audio_source_active,
            "an enabled oscillator at zero mixer gain is not an audible source"
        );
        engine.set_osc2_enabled(true);
        assert!(next(&mut engine, OscillatorModulation::default()).audio_source_active);

        engine.set_osc1_enabled(false);
        engine.set_osc2_enabled(false);
        assert!(!next(&mut engine, OscillatorModulation::default()).audio_source_active);

        engine.set_noise(0.1);
        assert!(next(&mut engine, OscillatorModulation::default()).audio_source_active);
    }

    #[test]
    fn pulse_shape_mod_controls_pwm_from_square() {
        fn positive_ratio(shape_mod: f32) -> f32 {
            let frequency = VoicesVecF32::splat(110.0);
            let period = (SAMPLE_RATE / 110.0).round() as usize;
            let mut engine = HesperEngine::new(SAMPLE_RATE);
            engine.set_osc1_waveform(Waveform::Pulse);
            engine.set_osc1_shape_mod(shape_mod);
            engine.set_note_frequency(frequency);

            let mut positive = 0usize;
            for _ in 0..period {
                let output = next(&mut engine, OscillatorModulation::default());
                if output.osc1.lane(0) > 0.0 {
                    positive += 1;
                }
            }

            positive as f32 / period as f32
        }

        let square = positive_ratio(0.5);
        let modulated = positive_ratio(0.99);

        assert!(
            (square - 0.5).abs() < 0.05,
            "Pulse shape 0.5 should be a 50% square, got duty {square:.3}"
        );
        assert!(
            modulated > 0.9,
            "Pulse shape 0.99 should widen pulse width for PWM, got duty {modulated:.3}"
        );
    }

    #[test]
    fn osc_mix_to_gains_maps_balance_and_clamps() {
        assert_eq!(osc_mix_to_gains(0.0), (1.0, 0.0));
        assert_eq!(osc_mix_to_gains(0.25), (0.75, 0.25));
        assert_eq!(osc_mix_to_gains(1.0), (0.0, 1.0));
        assert_eq!(osc_mix_to_gains(2.0), (0.0, 1.0));
        assert_eq!(osc_mix_to_gains(-1.0), (1.0, 0.0));
    }

    #[test]
    fn default_has_osc2_disabled_and_osc1_only_mix() {
        let engine = HesperEngine::new(SAMPLE_RATE);
        let params = engine.params();

        assert!(params.osc1.enabled);
        assert!(!params.osc2.enabled);
        assert_eq!(params.osc_mix, 0.0);
    }

    #[test]
    fn mix_crossfade_routes_audio_between_oscillators() {
        let frequency = VoicesVecF32::splat(440.0);
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_note_frequency(frequency);
        engine.set_sub_octave(0.0);
        engine.set_noise(0.0);
        settle(&mut engine, 64);

        engine.set_mix(0.0);
        let osc1_only = next(&mut engine, OscillatorModulation::default());
        let osc1_audio = osc1_only.audio.lane(0);
        let osc1_expected = osc1_only.osc1.lane(0);
        assert!(
            (osc1_audio - osc1_expected).abs() < 1e-4,
            "mix 0 should pass only osc1, got {osc1_audio} vs {osc1_expected}"
        );
        assert!(
            osc1_only.osc2.lane(0).abs() < 1e-4,
            "default osc2 should be disabled and silent"
        );

        engine.set_osc2_enabled(true);
        settle(&mut engine, 16);

        engine.set_mix(1.0);
        let osc2_only = next(&mut engine, OscillatorModulation::default());
        let osc2_audio = osc2_only.audio.lane(0);
        let osc2_expected = osc2_only.osc2.lane(0);
        assert!(
            (osc2_audio - osc2_expected).abs() < 1e-4,
            "mix 1 should pass only osc2, got {osc2_audio} vs {osc2_expected}"
        );

        engine.set_mix(0.35);
        let blended = next(&mut engine, OscillatorModulation::default());
        let expected = blended.osc1.lane(0) * 0.65 + blended.osc2.lane(0) * 0.35;
        assert!(
            (blended.audio.lane(0) - expected).abs() < 1e-4,
            "mix 0.35 should crossfade oscillators"
        );
    }

    #[test]
    fn keyboard_off_uses_key_off_ref_at_freq_home() {
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_note_frequency(VoicesVecF32::splat(midi_to_hz(72)));
        engine.set_osc1_keyboard_on(false);
        {
            let mut ctx = noctum_core::create_render_context!();
            engine.update_control(None, &OscillatorModulation::default(), &mut ctx);
        }

        let freq = engine.osc1_frequency_hz().lane(0);
        let expected = midi_to_hz(36);
        assert!(
            (freq - expected).abs() < 0.1,
            "keyboard off at freq home should play MIDI 36, got {freq} expected {expected}"
        );
    }

    #[test]
    fn freq_home_with_key_on_tracks_played_note_at_concert_pitch() {
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_osc1_frequency_semitones(24.0);
        engine.set_note_frequency(VoicesVecF32::splat(midi_to_hz(60)));
        {
            let mut ctx = noctum_core::create_render_context!();
            engine.update_control(None, &OscillatorModulation::default(), &mut ctx);
        }

        let freq = engine.osc1_frequency_hz().lane(0);
        let expected = midi_to_hz(60);
        assert!(
            (freq - expected).abs() < 0.1,
            "raw 24 + note 60 should be concert pitch, got {freq} expected {expected}"
        );
    }

    #[test]
    fn key_off_raw_zero_matches_rev2_sixteen_hz_floor() {
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_osc1_frequency_semitones(0.0);
        engine.set_osc1_keyboard_on(false);
        {
            let mut ctx = noctum_core::create_render_context!();
            engine.update_control(None, &OscillatorModulation::default(), &mut ctx);
        }

        let freq = engine.osc1_frequency_hz().lane(0);
        let expected = midi_to_hz(12);
        assert!(
            (freq - expected).abs() < 0.5,
            "keyboard off at raw 0 should be ~16 Hz (MIDI 12), got {freq} expected {expected}"
        );
    }

    #[test]
    fn hard_sync_increases_osc1_wrap_rate_with_faster_osc2() {
        let frequency = VoicesVecF32::splat(midi_to_hz(60));
        let samples = 1_200;

        let mut without_sync = HesperEngine::new(SAMPLE_RATE);
        without_sync.set_osc2_enabled(true);
        without_sync.set_note_frequency(frequency);
        without_sync.set_osc1_frequency_semitones(48.0);
        without_sync.set_osc2_frequency_semitones(84.0);
        without_sync.set_sync(false);
        let unsynced_gap = max_wrap_gap(&mut without_sync, samples);

        let mut with_sync = HesperEngine::new(SAMPLE_RATE);
        with_sync.set_osc2_enabled(true);
        with_sync.set_note_frequency(frequency);
        with_sync.set_osc1_frequency_semitones(48.0);
        with_sync.set_osc2_frequency_semitones(84.0);
        with_sync.set_sync(true);
        let synced_gap = max_wrap_gap(&mut with_sync, samples);

        assert!(
            synced_gap < unsynced_gap / 2,
            "hard sync should cap osc1 wrap spacing to osc2 period, unsynced gap {unsynced_gap}, synced gap {synced_gap}"
        );
    }

    #[test]
    fn hard_sync_does_not_reset_osc1_when_osc2_disabled() {
        let frequency = VoicesVecF32::splat(midi_to_hz(60));
        let samples = 400;

        let mut reference = HesperEngine::new(SAMPLE_RATE);
        reference.set_osc2_enabled(false);
        reference.set_note_frequency(frequency);
        reference.set_sync(false);
        let reference_gap = max_wrap_gap(&mut reference, samples);

        let mut with_sync = HesperEngine::new(SAMPLE_RATE);
        with_sync.set_osc2_enabled(false);
        with_sync.set_note_frequency(frequency);
        with_sync.set_sync(true);
        let synced_gap = max_wrap_gap(&mut with_sync, samples);

        assert_eq!(
            synced_gap, reference_gap,
            "sync with osc2 off should not change osc1 wrap spacing"
        );
    }

    #[test]
    fn modulation_levels_affect_sub_noise_and_mix() {
        let frequency = VoicesVecF32::splat(220.0);
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_note_frequency(frequency);
        engine.set_sub_octave(0.25);
        engine.set_noise(0.25);
        engine.set_mix(0.0);
        settle(&mut engine, 32);

        let base = next(&mut engine, OscillatorModulation::default());
        assert!(
            base.sub.lane(0).abs() > 0.0,
            "sub octave level should contribute to sub output"
        );
        assert!(
            base.noise.lane(0).abs() > 0.0,
            "noise level should contribute to noise output"
        );

        let boosted = OscillatorModulation {
            sub_level: VoicesVecF32::splat(0.75),
            noise_level: VoicesVecF32::splat(0.75),
            ..Default::default()
        };
        let modulated = next(&mut engine, boosted);

        assert!(
            modulated.sub.lane(0).abs() > base.sub.lane(0).abs(),
            "sub_level modulation should increase sub contribution"
        );
        assert!(
            modulated.noise.lane(0).abs() > base.noise.lane(0).abs(),
            "noise_level modulation should increase noise contribution"
        );

        engine.set_sub_octave(0.0);
        engine.set_noise(0.0);
        engine.set_osc2_enabled(true);
        settle(&mut engine, 16);

        let mix_modulation = OscillatorModulation {
            mix: VoicesVecF32::splat(1.0),
            ..Default::default()
        };
        let osc2_only = next(&mut engine, mix_modulation);
        assert!(
            (osc2_only.audio.lane(0) - osc2_only.osc2.lane(0)).abs() < 1e-4,
            "mix modulation should push output to osc2 only when sub and noise are off"
        );
    }

    #[test]
    fn note_on_resets_sub_only_when_osc1_note_reset() {
        let frequency = VoicesVecF32::splat(220.0);

        let mut reference = HesperEngine::new(SAMPLE_RATE);
        reference.set_sub_octave(1.0);
        reference.set_note_frequency(frequency);
        reference.note_on(0, frequency);
        let phase_start = next(&mut reference, OscillatorModulation::default())
            .sub
            .lane(0);

        let mut with_reset = HesperEngine::new(SAMPLE_RATE);
        with_reset.set_sub_octave(1.0);
        with_reset.set_note_frequency(frequency);
        with_reset.set_osc1_note_reset(true);
        with_reset.note_on(0, frequency);
        settle(&mut with_reset, 300);
        with_reset.note_on(0, frequency);
        let after_reset = next(&mut with_reset, OscillatorModulation::default())
            .sub
            .lane(0);

        let mut without_reset = HesperEngine::new(SAMPLE_RATE);
        without_reset.set_sub_octave(1.0);
        without_reset.set_note_frequency(frequency);
        without_reset.set_osc1_note_reset(false);
        without_reset.note_on(0, frequency);
        settle(&mut without_reset, 300);
        without_reset.note_on(0, frequency);
        let after_continue = next(&mut without_reset, OscillatorModulation::default())
            .sub
            .lane(0);

        assert!(
            (after_reset - phase_start).abs() < 0.05,
            "note reset should restart sub phase, got {after_reset} vs {phase_start}"
        );
        assert!(
            (after_continue - phase_start).abs() > 0.1,
            "without note reset sub phase should continue, got {after_continue} vs {phase_start}"
        );
    }

    #[test]
    fn runtime_shape_modulation_matches_shape_param() {
        let frequency = VoicesVecF32::splat(110.0);
        let period = (SAMPLE_RATE / 110.0).round() as usize;

        let positive_ratio = |shape_mod: f32, shape_modulation: f32| {
            let mut engine = HesperEngine::new(SAMPLE_RATE);
            engine.set_osc1_waveform(Waveform::Pulse);
            engine.set_osc1_shape_mod(shape_mod);
            engine.set_note_frequency(frequency);

            let modulation = OscillatorModulation {
                osc1_shape: VoicesVecF32::splat(shape_modulation),
                ..Default::default()
            };

            let mut positive = 0usize;
            for _ in 0..period {
                let output = next(&mut engine, modulation);
                if output.osc1.lane(0) > 0.0 {
                    positive += 1;
                }
            }

            positive as f32 / period as f32
        };

        let param_only = positive_ratio(0.5, 0.0);
        let modulated = positive_ratio(0.0, 0.5);

        assert!(
            (param_only - modulated).abs() < 0.05,
            "shape param 0.5 and +0.5 modulation should match, got {param_only} vs {modulated}"
        );
    }

    fn max_wrap_gap(engine: &mut HesperEngine, samples: usize) -> usize {
        let mut prev = 0.0f32;
        let mut gap = 0usize;
        let mut max_gap = 0usize;
        for _ in 0..samples {
            let sample = next(engine, OscillatorModulation::default()).osc1.lane(0);
            // Detect the falling zero crossing rather than assuming that a
            // band-limited edge completes within one sample.
            if prev > 0.0 && sample <= 0.0 && sample < prev - 0.1 {
                max_gap = max_gap.max(gap);
                gap = 0;
            } else {
                gap += 1;
            }
            prev = sample;
        }
        max_gap
    }

    #[test]
    fn glide_actively_changes_oscillator_frequency_each_sample() {
        let mut engine = HesperEngine::new(44_100.0);
        let mut pitch = KeyboardPitch::new(44_100.0);
        pitch.set_amount(0, 1.0);
        pitch.set_mode(GlideMode::FixedRate);
        pitch.set_enabled(true);

        // 24-semitone glide from note 48 to note 72 (C3→C5).
        pitch.note_on(0, [72.0; VOICES_PER_BLOCK], Some(48.0), true);
        engine.set_keyboard_pitch(pitch.semitones());

        let freq_at_trigger = engine.osc1_frequency_hz().lane(0);

        // After one sample the frequency must change because the glide
        // increments the Q16.16 pitch tracker and update_control
        // recomputes the oscillator Hz.
        let step = |engine: &mut HesperEngine, pitch: &mut KeyboardPitch| {
            let keyboard = pitch.advance().then(|| pitch.semitones());
            let mut ctx = noctum_core::create_render_context!();
            engine.update_control(keyboard, &OscillatorModulation::default(), &mut ctx);
            engine.render_audio(&mut ctx);
        };
        step(&mut engine, &mut pitch);
        let freq_after_one = engine.osc1_frequency_hz().lane(0);

        assert_ne!(
            freq_after_one, freq_at_trigger,
            "frequency must change after one glide step; was {freq_at_trigger}"
        );

        // Progress many samples (about 57 % through a 4.0 s, 24-semitone
        // FixedRate glide) and verify the frequency moves in the correct
        // direction (upward glide: note 48 → note 72).
        for _ in 0..100_000 {
            step(&mut engine, &mut pitch);
        }
        let freq_after_many = engine.osc1_frequency_hz().lane(0);

        assert!(
            freq_after_many > freq_after_one,
            "frequency should rise during upward glide; after one {freq_after_one}, after many {freq_after_many}"
        );

        let max_target = noctum_core::tuning::midi_to_hz(73);
        assert!(
            freq_after_many < max_target,
            "frequency {freq_after_many} must not overshoot target (72 semitones)"
        );
    }

    #[test]
    fn shape_modulation_is_applied_per_lane() {
        if VOICES_PER_BLOCK < 2 {
            return;
        }
        let period = (SAMPLE_RATE / 110.0).round() as usize;
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_osc1_waveform(Waveform::Pulse);
        engine.set_osc1_shape_mod(0.0);
        engine.set_note_frequency(VoicesVecF32::splat(110.0));

        let modulation = OscillatorModulation {
            osc1_shape: VoicesVecF32::from_fn(|lane| if lane == 0 { 0.0 } else { 0.9 }),
            ..Default::default()
        };

        let mut positive = [0usize; VOICES_PER_BLOCK];
        for _ in 0..period {
            let output = next(&mut engine, modulation);
            for (lane, sample) in output
                .osc1
                .into_array::<VOICES_PER_BLOCK>()
                .into_iter()
                .enumerate()
            {
                positive[lane] += usize::from(sample > 0.0);
            }
        }

        let second_lane = usize::from(VOICES_PER_BLOCK > 1);
        assert!(
            positive[second_lane] > positive[0] + period / 10,
            "lane 1 should follow its own shape modulation, got {positive:?} over {period}"
        );
    }

    #[test]
    fn slop_modulation_leaves_the_requested_base_untouched() {
        let mut engine = HesperEngine::new(SAMPLE_RATE);
        engine.set_slop(0.25);
        let modulation = OscillatorModulation {
            slop: VoicesVecF32::splat(0.5),
            ..Default::default()
        };
        next(&mut engine, modulation);
        assert_eq!(engine.params().osc_slop, 0.25);
    }

    #[test]
    fn oscillator_seed_roles_decorrelate_noise_across_blocks() {
        let mut first = HesperEngine::new_seeded(SAMPLE_RATE, 0);
        let mut second = HesperEngine::new_seeded(SAMPLE_RATE, 1);
        for engine in [&mut first, &mut second] {
            engine.set_noise(1.0);
        }

        let first_noise = next(&mut first, OscillatorModulation::default()).noise;
        let second_noise = next(&mut second, OscillatorModulation::default()).noise;
        assert!(first_noise != second_noise);
    }
}
