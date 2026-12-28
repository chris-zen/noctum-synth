use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::domain::{
    CaptureCase, DurationSecs, FilterTopology, MidiChannel, MidiNote, MidiVelocity, OscillatorId,
    OscillatorWaveform, PitchErrorCents, SampleRateHz, SlopScope, UnitInterval,
};

fn default_capture_oscillator() -> OscillatorId {
    OscillatorId::Two
}

pub mod amp_env_shape_v1;
mod arturia_v1;
pub mod chain_loopback_v1;
pub mod control_law_cutoff_v1;
pub mod control_law_pitch_v1;
pub mod control_law_resonance_v1;
pub mod drift_longform_v1;
pub mod drive_level_v1;
pub mod filter_env_shape_v1;
pub mod filter_frf_v1;
pub mod filter_resonance_level_v1;
pub mod filter_resonance_level_v2;
pub mod filter_self_oscillation_v1;
pub mod filter_stage_drive_v1;
pub mod level_nonlinearity_v1;
pub mod lfo_rate_law_v1;
pub mod lfo_rate_law_v2;
pub mod oscillator_pwm_static_v1;
pub mod oscillator_static_v1;
pub mod oscillator_two_spotcheck_v1;
pub mod voice_variation_v1;

pub use amp_env_shape_v1::{AMP_ENV_SHAPE_V1_ID, AMP_ENV_SHAPE_V1_REVISION, AmpEnvShapeV1};
pub use chain_loopback_v1::{CHAIN_LOOPBACK_V1_ID, CHAIN_LOOPBACK_V1_REVISION, ChainLoopbackV1};
pub use control_law_cutoff_v1::{
    CONTROL_LAW_CUTOFF_V1_ID, CONTROL_LAW_CUTOFF_V1_REVISION, ControlLawCutoffV1,
};
pub use control_law_pitch_v1::{
    CONTROL_LAW_PITCH_V1_ID, CONTROL_LAW_PITCH_V1_REVISION, ControlLawPitchV1,
};
pub use control_law_resonance_v1::{
    CONTROL_LAW_RESONANCE_V1_ID, CONTROL_LAW_RESONANCE_V1_REVISION, ControlLawResonanceV1,
};
pub use filter_env_shape_v1::{
    FILTER_ENV_SHAPE_V1_ID, FILTER_ENV_SHAPE_V1_REVISION, FilterEnvShapeV1,
};
pub use lfo_rate_law_v1::{LFO_RATE_LAW_V1_ID, LFO_RATE_LAW_V1_REVISION, LfoRateLawV1};
pub use oscillator_pwm_static_v1::{
    OSCILLATOR_PWM_STATIC_V1_ID, OSCILLATOR_PWM_STATIC_V1_REVISION, OscillatorPwmStaticV1,
};
pub use oscillator_static_v1::{
    OSCILLATOR_STATIC_V1_ID, OSCILLATOR_STATIC_V1_REVISION, OscillatorStaticV1,
    scientific_role_for_note,
};

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("target is missing required capability: {0}")]
    MissingCapability(&'static str),
    #[error("domain error: {0}")]
    Domain(#[from] crate::domain::DomainError),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolDescriptor {
    pub id: String,
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProtocolConfig {
    pub capture_order_seed: String,
    pub target_revision: String,
    pub sample_rate: SampleRateHz,
    pub midi_channel: MidiChannel,
    pub velocity: MidiVelocity,
    pub settle: DurationSecs,
    pub attack_discard: DurationSecs,
    pub stimulated_capture: DurationSecs,
    pub post_note: DurationSecs,
    pub silence_duration: DurationSecs,
    pub permitted_pitch_error_cents: PitchErrorCents,
    pub pulse_width: UnitInterval,
    #[serde(default = "default_capture_oscillator", alias = "oscillator")]
    pub capture_oscillator: OscillatorId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetCapabilities {
    pub oscillators: Vec<OscillatorId>,
    pub waveforms: Vec<OscillatorWaveform>,
    pub min_midi_note: MidiNote,
    pub max_midi_note: MidiNote,
    pub supports_silence: bool,
    pub pitch_control: bool,
    pub pulse_width_sweep: Option<(UnitInterval, UnitInterval)>,
    pub filter_control: bool,
    pub amplifier_envelope_control: bool,
    pub filter_envelope_control: bool,
    pub lfo_control: bool,
    pub lfo_count: u8,
    pub supports_slop: bool,
    pub supports_drive: bool,
    pub has_resonant_filter: bool,
    pub filter_topologies: Vec<FilterTopology>,
    pub has_filter2: bool,
    pub slop_scope: Option<SlopScope>,
    pub supports_level_nonlinearity: bool,
    pub supports_oscillator_mix: bool,
    pub supported_voice_counts: Vec<u8>,
    pub preferred_capture_oscillator: Option<OscillatorId>,
    pub recommended_settle: DurationSecs,
}

pub trait CaptureProtocol {
    fn descriptor(&self) -> ProtocolDescriptor;
    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError>;
    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError>;
    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError>;

    fn build_cases_for_target(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<Vec<CaptureCase>, ProtocolError> {
        let _ = capabilities;
        self.build_cases(config)
    }

    fn validate_config(
        &self,
        config: &ProtocolConfig,
        capabilities: &TargetCapabilities,
    ) -> Result<(), ProtocolError> {
        let _ = (config, capabilities);
        Ok(())
    }
}

pub const TIER_A_PROTOCOL_IDS: &[&str] = &[
    OSCILLATOR_STATIC_V1_ID,
    CHAIN_LOOPBACK_V1_ID,
    CONTROL_LAW_PITCH_V1_ID,
    CONTROL_LAW_CUTOFF_V1_ID,
    CONTROL_LAW_RESONANCE_V1_ID,
    OSCILLATOR_PWM_STATIC_V1_ID,
    AMP_ENV_SHAPE_V1_ID,
    FILTER_ENV_SHAPE_V1_ID,
    LFO_RATE_LAW_V1_ID,
];

pub fn default_config_for(
    protocol_id: &str,
    target_revision: impl Into<String>,
) -> Result<ProtocolConfig, ProtocolError> {
    resolve_protocol(protocol_id)
        .ok_or(ProtocolError::MissingCapability("unknown protocol"))?
        .default_config(&target_revision.into())
}

pub const ALL_PROTOCOL_IDS: &[&str] = &[
    OSCILLATOR_STATIC_V1_ID,
    chain_loopback_v1::CHAIN_LOOPBACK_V1_ID,
    control_law_pitch_v1::CONTROL_LAW_PITCH_V1_ID,
    control_law_cutoff_v1::CONTROL_LAW_CUTOFF_V1_ID,
    control_law_resonance_v1::CONTROL_LAW_RESONANCE_V1_ID,
    oscillator_pwm_static_v1::OSCILLATOR_PWM_STATIC_V1_ID,
    filter_frf_v1::FILTER_FRF_V1_ID,
    amp_env_shape_v1::AMP_ENV_SHAPE_V1_ID,
    filter_env_shape_v1::FILTER_ENV_SHAPE_V1_ID,
    lfo_rate_law_v1::LFO_RATE_LAW_V1_ID,
    lfo_rate_law_v2::LFO_RATE_LAW_V2_ID,
    oscillator_two_spotcheck_v1::OSCILLATOR_TWO_SPOTCHECK_V1_ID,
    drive_level_v1::DRIVE_LEVEL_V1_ID,
    drift_longform_v1::DRIFT_LONGFORM_V1_ID,
    level_nonlinearity_v1::LEVEL_NONLINEARITY_V1_ID,
    voice_variation_v1::VOICE_VARIATION_V1_ID,
    filter_resonance_level_v1::FILTER_RESONANCE_LEVEL_V1_ID,
    filter_resonance_level_v2::FILTER_RESONANCE_LEVEL_V2_ID,
    filter_self_oscillation_v1::FILTER_SELF_OSCILLATION_V1_ID,
    filter_stage_drive_v1::FILTER_STAGE_DRIVE_V1_ID,
];

pub fn registered_protocol_ids() -> Vec<&'static str> {
    ALL_PROTOCOL_IDS.to_vec()
}

pub fn resolve_protocol(protocol_id: &str) -> Option<Box<dyn CaptureProtocol>> {
    match protocol_id {
        OSCILLATOR_STATIC_V1_ID => Some(Box::new(OscillatorStaticV1)),
        chain_loopback_v1::CHAIN_LOOPBACK_V1_ID => {
            Some(Box::new(chain_loopback_v1::ChainLoopbackV1))
        }
        control_law_pitch_v1::CONTROL_LAW_PITCH_V1_ID => {
            Some(Box::new(control_law_pitch_v1::ControlLawPitchV1))
        }
        control_law_cutoff_v1::CONTROL_LAW_CUTOFF_V1_ID => {
            Some(Box::new(control_law_cutoff_v1::ControlLawCutoffV1))
        }
        control_law_resonance_v1::CONTROL_LAW_RESONANCE_V1_ID => {
            Some(Box::new(control_law_resonance_v1::ControlLawResonanceV1))
        }
        oscillator_pwm_static_v1::OSCILLATOR_PWM_STATIC_V1_ID => {
            Some(Box::new(oscillator_pwm_static_v1::OscillatorPwmStaticV1))
        }
        filter_frf_v1::FILTER_FRF_V1_ID => Some(Box::new(filter_frf_v1::FilterFrfV1)),
        filter_resonance_level_v1::FILTER_RESONANCE_LEVEL_V1_ID => {
            Some(Box::new(filter_resonance_level_v1::FilterResonanceLevelV1))
        }
        filter_resonance_level_v2::FILTER_RESONANCE_LEVEL_V2_ID => {
            Some(Box::new(filter_resonance_level_v2::FilterResonanceLevelV2))
        }
        filter_self_oscillation_v1::FILTER_SELF_OSCILLATION_V1_ID => Some(Box::new(
            filter_self_oscillation_v1::FilterSelfOscillationV1,
        )),
        filter_stage_drive_v1::FILTER_STAGE_DRIVE_V1_ID => {
            Some(Box::new(filter_stage_drive_v1::FilterStageDriveV1))
        }
        amp_env_shape_v1::AMP_ENV_SHAPE_V1_ID => Some(Box::new(amp_env_shape_v1::AmpEnvShapeV1)),
        filter_env_shape_v1::FILTER_ENV_SHAPE_V1_ID => {
            Some(Box::new(filter_env_shape_v1::FilterEnvShapeV1))
        }
        lfo_rate_law_v1::LFO_RATE_LAW_V1_ID => Some(Box::new(lfo_rate_law_v1::LfoRateLawV1)),
        lfo_rate_law_v2::LFO_RATE_LAW_V2_ID => Some(Box::new(lfo_rate_law_v2::LfoRateLawV2)),
        oscillator_two_spotcheck_v1::OSCILLATOR_TWO_SPOTCHECK_V1_ID => Some(Box::new(
            oscillator_two_spotcheck_v1::OscillatorTwoSpotcheckV1,
        )),
        drive_level_v1::DRIVE_LEVEL_V1_ID => Some(Box::new(drive_level_v1::DriveLevelV1)),
        drift_longform_v1::DRIFT_LONGFORM_V1_ID => {
            Some(Box::new(drift_longform_v1::DriftLongformV1))
        }
        level_nonlinearity_v1::LEVEL_NONLINEARITY_V1_ID => {
            Some(Box::new(level_nonlinearity_v1::LevelNonlinearityV1))
        }
        voice_variation_v1::VOICE_VARIATION_V1_ID => {
            Some(Box::new(voice_variation_v1::VoiceVariationV1))
        }
        _ => None,
    }
}

pub(crate) fn order_key(seed: &str, case_id: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update((seed.len() as u64).to_le_bytes());
    hasher.update(seed.as_bytes());
    hasher.update((case_id.len() as u64).to_le_bytes());
    hasher.update(case_id.as_bytes());
    hasher.finalize().into()
}

pub(crate) fn sort_cases_by_seed(seed: &str, cases: &mut [CaptureCase]) {
    cases.sort_by(|left, right| {
        order_key(seed, &left.id)
            .cmp(&order_key(seed, &right.id))
            .then_with(|| left.id.cmp(&right.id))
    });
}

pub(crate) fn base_config(
    revision: &str,
    target_revision: &str,
) -> Result<ProtocolConfig, ProtocolError> {
    Ok(ProtocolConfig {
        capture_order_seed: format!("analog-osc-{revision}"),
        target_revision: target_revision.to_string(),
        sample_rate: SampleRateHz::try_new(96_000)?,
        midi_channel: MidiChannel::try_new(1)?,
        velocity: MidiVelocity::try_new(100)?,
        settle: DurationSecs::try_new(0.250)?,
        attack_discard: DurationSecs::try_new(0.500)?,
        stimulated_capture: DurationSecs::try_new(4.0)?,
        post_note: DurationSecs::try_new(0.100)?,
        silence_duration: DurationSecs::try_new(5.0)?,
        permitted_pitch_error_cents: PitchErrorCents::try_new(50.0)?,
        pulse_width: UnitInterval::try_new(0.5)?,
        capture_oscillator: OscillatorId::Two,
    })
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::OscillatorId,
        protocols::{
            CaptureProtocol, OSCILLATOR_STATIC_V1_ID, ProtocolConfig, registered_protocol_ids,
            resolve_protocol,
        },
    };

    #[test]
    fn legacy_protocol_config_defaults_capture_oscillator_to_two() {
        let config: ProtocolConfig = serde_json::from_value(serde_json::json!({
            "capture_order_seed": "seed",
            "target_revision": "prophet5-v1",
            "sample_rate": 96000,
            "midi_channel": 1,
            "velocity": 100,
            "settle": 0.25,
            "attack_discard": 0.5,
            "stimulated_capture": 8.0,
            "post_note": 0.1,
            "silence_duration": 10.0,
            "permitted_pitch_error_cents": 50.0,
            "pulse_width": 0.5
        }))
        .unwrap();
        assert_eq!(config.capture_oscillator, OscillatorId::Two);
    }

    #[test]
    fn registry_resolves_every_registered_id() {
        let ids = registered_protocol_ids();
        assert_eq!(ids.len(), 20);
        assert!(ids.contains(&OSCILLATOR_STATIC_V1_ID));
        for id in ids {
            let protocol = resolve_protocol(id).unwrap_or_else(|| panic!("unresolved {id}"));
            assert_eq!(protocol.descriptor().id, id);
        }
    }

    #[test]
    fn registry_rejects_unknown_ids() {
        assert!(resolve_protocol("").is_none());
        assert!(resolve_protocol("oscillator-static-v2").is_none());
        assert!(resolve_protocol("control-law-pitch-v2").is_none());
    }

    #[test]
    fn resolved_default_config_matches_direct_construction() {
        let protocol = resolve_protocol(OSCILLATOR_STATIC_V1_ID).unwrap();
        let via_registry = protocol.default_config("prophet5-v1").unwrap();
        let direct = crate::protocols::OscillatorStaticV1
            .default_config("prophet5-v1")
            .unwrap();
        assert_eq!(via_registry, direct);
        assert_eq!(via_registry.target_revision, "prophet5-v1");
    }
}
