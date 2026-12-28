//! A copy of the Rev2 source engine ([`super::rev2`]) on
//! [`FastAnalogOscillator`], for cost work on the Micro (Cortex-M7). It is
//! selected with the `engine-analog-fast` feature and must sound like the
//! analog Rev2 engine; `noctum-tools osc_engine_null` compares the two.

use noctum_core::{
    dsp::{
        BandlimitingMethod, Waveform,
        noise::WhiteNoise,
        oscillator::fast_analog_oscillator::{FastAnalogOscillator, FastSubOscillator},
    },
    profiling::{RenderContext, RenderStage},
    voice::block_layout::{BLOCK_REGISTERS, VOICES_PER_BLOCK, VoicesArrayOf, VoicesVecF32},
};
use noctum_placement::{audio_rate, control_rate};

use super::hesper::{
    HesperParam, OscillatorModulation, OscillatorParams, RequestedParams, SourceOutput,
    frequency_to_semitones,
};
use crate::instrument::{
    ParamId, VoiceParam,
    patch::{LayerPatch, OscillatorPatch},
    voice::{
        keyboard_pitch::{DEFAULT_NOTE_SEMITONES, KeyboardSemitones},
        source::{OscParam, OscSlot, SourceEngine, SourceParam},
    },
};

// Rev2 Osc Freq home (panel C2). Key-on zero transpose: pitch = note + (raw - 24).
const FREQ_HOME_SEMITONES: f32 = 24.0;
// Key-off reference (MIDI note 36). With raw at home, Key off plays ~65 Hz; raw 0 ≈ 16 Hz.
const KEY_OFF_REF_SEMITONES: f32 = 36.0;
const OSC1_SEED_ROLE: usize = 0;
const OSC2_SEED_ROLE: usize = 1;
const NOISE_SEED_ROLE: usize = 2;
/// The fast Rev2 source engine of one voice block: two oscillators, the sub
/// oscillator and noise.
///
/// Aligned to a cache line so that where its vectors fall does not depend on
/// the fields around it; without this, changes elsewhere in the voice move
/// render time by up to about one percent on desktop.
#[repr(align(64))]
pub struct HesperFastEngine {
    osc1: FastAnalogOscillator<BLOCK_REGISTERS>,
    osc2: FastAnalogOscillator<BLOCK_REGISTERS>,
    sub_osc: FastSubOscillator<BLOCK_REGISTERS>,
    noise: WhiteNoise<BLOCK_REGISTERS>,
    requested: RequestedParams,
    applied: AppliedParams,
    dirty: DirtyFlags,
    last_modulation: OscillatorModulation,
    keyboard_semitones: KeyboardSemitones,
}

impl HesperFastEngine {
    #[cfg(test)]
    pub fn new(sample_rate: f32) -> Self {
        Self::new_seeded(sample_rate, 0)
    }

    pub fn new_seeded(sample_rate: f32, block_index: usize) -> Self {
        let first_voice = block_index * VOICES_PER_BLOCK;
        Self::with_sources(
            FastAnalogOscillator::new_engine_seeded(sample_rate, first_voice, OSC1_SEED_ROLE),
            FastAnalogOscillator::new_engine_seeded(sample_rate, first_voice, OSC2_SEED_ROLE),
            WhiteNoise::new_seeded(first_voice, NOISE_SEED_ROLE),
        )
    }

    pub fn set_bandlimiting_method(&mut self, method: BandlimitingMethod) {
        self.osc1.set_bandlimiting_method(method);
        self.osc2.set_bandlimiting_method(method);
    }
}

impl SourceEngine for HesperFastEngine {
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
                sub_active: sub_level != VoicesVecF32::ZERO,
                noise_active: noise_level != VoicesVecF32::ZERO,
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
        // The sub follows oscillator 1's drifting pitch; the analog engine
        // reads it every sample, here it changes only on a tick.
        self.sub_osc
            .set_phase_increment(self.osc1.phase_increment());
    }

    /// Renders using only applied controls and audio-rate source state.
    #[audio_rate]
    fn render_audio(&mut self, ctx: &mut RenderContext<'_>) -> SourceOutput {
        let osc2_step = self.osc2.render_audio(ctx);
        if self.applied.sync_enabled {
            let offset = self.osc2.wrap_subsample_offset(osc2_step.wrapped);
            self.osc1.hard_sync_reset(osc2_step.wrapped, offset);
        }
        let osc1 = self.osc1.render_audio(ctx).output;
        noctum_core::profiler_begin!(ctx, RenderStage::OscillatorMix);
        let osc2 = osc2_step.output;
        let sub = if self.applied.sub_active {
            self.sub_osc.render_audio() * self.applied.sub_level
        } else {
            VoicesVecF32::ZERO
        };
        let noise = if self.applied.noise_active {
            self.noise.render_audio() * self.applied.noise_level
        } else {
            VoicesVecF32::ZERO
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

impl HesperFastEngine {
    fn with_sources(
        osc1: FastAnalogOscillator<BLOCK_REGISTERS>,
        osc2: FastAnalogOscillator<BLOCK_REGISTERS>,
        noise: WhiteNoise<BLOCK_REGISTERS>,
    ) -> Self {
        let mut engine = Self {
            osc1,
            osc2,
            sub_osc: FastSubOscillator::default(),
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

    /// Frequency oscillator 1 is running at, after tuning, glide and slop.
    pub fn osc1_frequency_hz(&self) -> VoicesVecF32 {
        self.osc1.frequency_hz()
    }

    /// Takes over the settings and note pitch of the analog Rev2 engine this
    /// one replaces in the slot. Phase and history start fresh.
    #[cfg(feature = "engine-analog")]
    pub(crate) fn continue_from(&mut self, previous: &super::hesper::HesperEngine) {
        let (requested, keyboard) = previous.handover();
        self.requested = requested.clone();
        self.keyboard_semitones = keyboard;
        self.dirty = DirtyFlags::all();
    }

    /// The settings and note pitch a replacing engine takes over.
    #[cfg(feature = "engine-analog")]
    pub(crate) fn handover(&self) -> (&RequestedParams, KeyboardSemitones) {
        (&self.requested, self.keyboard_semitones)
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

#[derive(Clone, Copy, Default)]
struct AppliedParams {
    osc1_gain: VoicesVecF32,
    osc2_gain: VoicesVecF32,
    sub_level: VoicesVecF32,
    noise_level: VoicesVecF32,
    sync_enabled: bool,
    sub_active: bool,
    noise_active: bool,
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

#[cfg(all(test, feature = "engine-analog"))]
mod tests {
    use super::*;
    use crate::instrument::voice::source::hesper::HesperEngine;

    fn configure<E: SourceEngine<ParamId = HesperParam>>(
        engine: &mut E,
        waveform: [f32; 2],
        sync: f32,
        slop: f32,
    ) {
        engine.set_param(
            HesperParam::Osc(OscSlot::Osc1, OscParam::Waveform),
            waveform[0],
        );
        engine.set_param(
            HesperParam::Osc(OscSlot::Osc2, OscParam::Waveform),
            waveform[1],
        );
        engine.set_param(HesperParam::Osc(OscSlot::Osc2, OscParam::Enabled), 1.0);
        engine.set_param(HesperParam::Osc(OscSlot::Osc1, OscParam::Shape), 0.3);
        engine.set_param(HesperParam::Osc(OscSlot::Osc2, OscParam::Shape), 0.7);
        engine.set_param(HesperParam::Osc(OscSlot::Osc2, OscParam::Pitch), 31.0);
        engine.set_param(HesperParam::Mix, 0.4);
        engine.set_param(HesperParam::SubLevel, 0.3);
        engine.set_param(HesperParam::NoiseLevel, 0.1);
        engine.set_param(HesperParam::HardSync, sync);
        engine.set_param(HesperParam::Slop, slop);
    }

    /// Renders one second from both engines with a control tick every
    /// `divisor` samples and a pitch sweep, and returns the residual energy
    /// relative to the analog engine's, in dB.
    fn residual_db(waveform: [f32; 2], sync: f32, slop: f32, divisor: usize) -> f32 {
        let mut reference = HesperEngine::new_seeded(48_000.0, 0);
        let mut fast = HesperFastEngine::new_seeded(48_000.0, 0);
        configure(&mut reference, waveform, sync, slop);
        configure(&mut fast, waveform, sync, slop);
        let pitch = VoicesVecF32::from_array::<VOICES_PER_BLOCK>(core::array::from_fn(|lane| {
            55.0 * (lane + 1) as f32
        }));
        for lane in 0..VOICES_PER_BLOCK {
            reference.note_on(lane, pitch);
            fast.note_on(lane, pitch);
        }
        let (mut error, mut signal) = (0.0f64, 0.0f64);
        for sample in 0..48_000 {
            let mut ctx = noctum_core::create_render_context!();
            if sample % divisor == 0 {
                let mut modulation = OscillatorModulation::default();
                let sweep = VoicesVecF32::splat(36.0 * sample as f32 / 48_000.0);
                modulation.osc1_frequency_semitones = sweep;
                modulation.osc2_frequency_semitones = sweep;
                reference.update_control(None, &modulation, &mut ctx);
                fast.update_control(None, &modulation, &mut ctx);
            }
            let a = reference.render_audio(&mut ctx).audio;
            let b = fast.render_audio(&mut ctx).audio;
            for lane in 0..VOICES_PER_BLOCK {
                error += f64::from(a.lane(lane) - b.lane(lane)).powi(2);
                signal += f64::from(a.lane(lane)).powi(2);
            }
        }
        (10.0 * (error / signal).max(1e-30).log10()) as f32
    }

    const WAVEFORMS: [[f32; 2]; 4] = [[0.0, 3.0], [1.0, 2.0], [2.0, 0.0], [3.0, 1.0]];

    #[test]
    fn without_slop_it_renders_what_the_analog_engine_renders() {
        for waveform in WAVEFORMS {
            for sync in [0.0, 1.0] {
                for divisor in [1, 8] {
                    let db = residual_db(waveform, sync, 0.0, divisor);
                    assert!(
                        db < -90.0,
                        "waveform {waveform:?} sync {sync} divisor {divisor}: {db} dB"
                    );
                }
            }
        }
    }

    /// Slop advances on the control tick, so the pitch trails the analog
    /// engine's by up to a tick and the phases part slowly.
    #[test]
    fn with_full_slop_it_stays_close_to_the_analog_engine() {
        for waveform in WAVEFORMS {
            let db = residual_db(waveform, 0.0, 1.0, 8);
            assert!(db < -40.0, "waveform {waveform:?}: {db} dB");
        }
    }
}
