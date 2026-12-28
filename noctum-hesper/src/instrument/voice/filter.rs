use noctum_core::{
    dsp::{
        DEFAULT_PARAMETER_SMOOTHING_SECONDS, FilterBankModulation, FilterBankTerms, FilterSettings,
        parameter_smoother::{ParameterSmoother, WideParameterSmoother},
    },
    voice::block_layout::{BLOCK_REGISTERS, VoicesVecF32},
};

use crate::instrument::{EnvId, EnvParam, FilterParam, ParamId, patch::FilterParams};

/// Control side of the voice filter: base settings and modulation depth smoothing.
pub struct FilterControl {
    settings: FilterSettings,
    env_amount: WideParameterSmoother<BLOCK_REGISTERS>,
    env_velocity_amount: ParameterSmoother,
    terms: FilterBankTerms<BLOCK_REGISTERS>,
    revision: u32,
}

impl FilterControl {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            settings: FilterSettings::new(),
            env_amount: WideParameterSmoother::new(
                0.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            env_velocity_amount: ParameterSmoother::new(
                0.0,
                sample_rate,
                DEFAULT_PARAMETER_SMOOTHING_SECONDS,
            ),
            terms: FilterBankTerms::new(),
            revision: 0,
        }
    }

    pub fn set_control_rate(&mut self, control_rate: f32) {
        self.env_amount.set_sample_rate(control_rate);
        self.env_velocity_amount.set_sample_rate(control_rate);
    }

    pub fn apply_params(&mut self, params: &FilterParams) {
        self.set_cutoff(params.cutoff);
        self.set_resonance(params.resonance);
        self.set_key_track(params.key_track);
        self.snap_env_amount(params.env_amount);
        self.snap_env_velocity_amount(params.velocity);
        self.set_audio_mod(params.audio_mod);
    }

    pub fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::Filter(FilterParam::Cutoff) => self.set_cutoff(value),
            ParamId::Filter(FilterParam::Resonance) => self.set_resonance(value),
            ParamId::Filter(FilterParam::KeyTrack) => self.set_key_track(value),
            ParamId::Env(EnvId::Filter, EnvParam::Amount) => self.set_env_amount(value),
            ParamId::Env(EnvId::Filter, EnvParam::Velocity) => self.set_env_velocity_amount(value),
            ParamId::Filter(FilterParam::AudioMod) => self.set_audio_mod(value),
            _ => return false,
        }
        true
    }

    pub fn set_cutoff(&mut self, cutoff: f32) {
        self.settings.set_cutoff(cutoff);
    }

    #[cfg(test)]
    pub(crate) fn cutoff(&self) -> f32 {
        self.settings.cutoff()
    }

    pub fn set_resonance(&mut self, resonance: f32) {
        self.settings.set_resonance(resonance);
    }

    #[cfg(test)]
    pub(crate) fn resonance(&self) -> f32 {
        self.settings.resonance()
    }

    pub fn set_key_track(&mut self, key_track: f32) {
        self.settings.set_key_track(key_track);
    }

    pub fn set_env_amount(&mut self, env_amount: f32) {
        self.env_amount.set_target_all(env_amount.clamp(-1.0, 1.0));
    }

    pub fn set_env_amount_lanes(&mut self, env_amount: VoicesVecF32) {
        self.env_amount.set_target_lanes(
            env_amount.clamp(VoicesVecF32::splat(-1.0), VoicesVecF32::splat(1.0)),
        );
    }

    fn snap_env_amount(&mut self, env_amount: f32) {
        self.env_amount.snap_all(env_amount.clamp(-1.0, 1.0));
    }

    #[cfg(test)]
    pub(crate) fn env_amount(&self) -> VoicesVecF32 {
        self.env_amount.target()
    }

    pub fn set_env_velocity_amount(&mut self, velocity: f32) {
        self.env_velocity_amount
            .set_target(velocity.clamp(0.0, 1.0));
    }

    fn snap_env_velocity_amount(&mut self, velocity: f32) {
        self.env_velocity_amount.snap(velocity.clamp(0.0, 1.0));
    }

    pub fn set_audio_mod(&mut self, audio_mod: f32) {
        self.settings.set_audio_mod(audio_mod);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve(
        &mut self,
        note: VoicesVecF32,
        filter_env: VoicesVecF32,
        velocity: VoicesVecF32,
        cutoff_mod_semitones: VoicesVecF32,
        cutoff_mod_uniform_semitones: Option<f32>,
        resonance_mod: VoicesVecF32,
        audio_mod: VoicesVecF32,
    ) -> FilterBankTerms<BLOCK_REGISTERS> {
        let env_amount = self.env_amount.render_audio();
        let env_velocity_amount = self.env_velocity_amount.render_audio();
        let mut terms = self.settings.resolve_bank(&FilterBankModulation {
            note,
            filter_env,
            velocity,
            env_amount,
            env_velocity_amount,
            cutoff_mod_semitones,
            cutoff_mod_uniform_semitones,
            resonance_mod,
            audio_mod,
        });
        if terms != self.terms {
            self.revision = self.revision.wrapping_add(1);
        }
        self.terms = terms;
        terms.set_revision(self.revision);
        terms
    }
}
