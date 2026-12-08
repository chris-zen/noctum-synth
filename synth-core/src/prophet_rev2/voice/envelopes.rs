use crate::{
    dsp::envelope::DadsrEnvelope,
    prophet_rev2::{
        EnvId, EnvParam, ParamId,
        patch::{AmplifierParams, FilterParams},
    },
    voice::block_layout::{BLOCK_REGISTERS, VoicesVecF32},
};

/// Filter and amplifier envelope generators; modulation sources shared by the shaper controls.
pub(crate) struct VoiceEnvelopes {
    pub(crate) filter: DadsrEnvelope<BLOCK_REGISTERS>,
    pub(crate) amp: DadsrEnvelope<BLOCK_REGISTERS>,
}

impl VoiceEnvelopes {
    pub(crate) fn new(sample_rate: f32) -> Self {
        Self {
            filter: DadsrEnvelope::analog(sample_rate),
            amp: DadsrEnvelope::analog(sample_rate),
        }
    }

    pub(crate) fn set_control_rate(&mut self, control_rate: f32) {
        self.filter.set_sample_rate(control_rate);
        self.amp.set_sample_rate(control_rate);
    }

    pub(crate) fn apply_params(&mut self, filter: &FilterParams, amp: &AmplifierParams) {
        self.filter.set_delay_seconds(filter.eg_delay);
        self.filter.set_attack_seconds(filter.eg_attack);
        self.filter.set_decay_seconds(filter.eg_decay);
        self.filter.set_sustain_level(filter.eg_sustain);
        self.filter.set_release_seconds(filter.eg_release);
        self.amp.set_delay_seconds(amp.eg_delay);
        self.amp.set_attack_seconds(amp.eg_attack);
        self.amp.set_decay_seconds(amp.eg_decay);
        self.amp.set_sustain_level(amp.eg_sustain);
        self.amp.set_release_seconds(amp.eg_release);
    }

    pub(crate) fn set_param(&mut self, id: ParamId, value: f32) -> bool {
        match id {
            ParamId::Env(EnvId::Filter, EnvParam::Delay) => self.filter.set_delay_seconds(value),
            ParamId::Env(EnvId::Filter, EnvParam::Attack) => self.filter.set_attack_seconds(value),
            ParamId::Env(EnvId::Filter, EnvParam::Decay) => self.filter.set_decay_seconds(value),
            ParamId::Env(EnvId::Filter, EnvParam::Sustain) => self.filter.set_sustain_level(value),
            ParamId::Env(EnvId::Filter, EnvParam::Release) => {
                self.filter.set_release_seconds(value)
            }
            ParamId::Env(EnvId::Amp, EnvParam::Delay) => self.amp.set_delay_seconds(value),
            ParamId::Env(EnvId::Amp, EnvParam::Attack) => self.amp.set_attack_seconds(value),
            ParamId::Env(EnvId::Amp, EnvParam::Decay) => self.amp.set_decay_seconds(value),
            ParamId::Env(EnvId::Amp, EnvParam::Sustain) => self.amp.set_sustain_level(value),
            ParamId::Env(EnvId::Amp, EnvParam::Release) => self.amp.set_release_seconds(value),
            _ => return false,
        }
        true
    }

    pub(crate) fn next(&mut self) -> (VoicesVecF32, VoicesVecF32) {
        (self.filter.render_audio(), self.amp.render_audio())
    }

    pub(crate) fn trigger_lane(&mut self, lane: usize) {
        self.amp.trigger_lane(lane);
        self.filter.trigger_lane(lane);
    }

    pub(crate) fn release_lane(&mut self, lane: usize) {
        self.amp.release_lane(lane);
        self.filter.release_lane(lane);
    }

    pub(crate) fn release_all(&mut self) {
        self.amp.release_all();
        self.filter.release_all();
    }

    pub(crate) fn reset_lane(&mut self, lane: usize) {
        self.amp.reset_lane(lane);
        self.filter.reset_lane(lane);
    }
}
