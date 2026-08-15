use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::domain::{
    CaptureCase, DurationSecs, MidiChannel, MidiNote, MidiVelocity, OscillatorId,
    OscillatorWaveform, PitchErrorCents, SampleRateHz, UnitInterval,
};

pub mod amp_env_shape_v1;
pub mod chain_loopback_v1;
pub mod control_law_cutoff_v1;
pub mod control_law_pitch_v1;
pub mod control_law_resonance_v1;
pub mod filter_env_shape_v1;
pub mod lfo_rate_law_v1;
pub mod oscillator_pwm_static_v1;
pub mod oscillator_static_v1;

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

pub const ALL_PROTOCOL_IDS: &[&str] = &[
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
    #[serde(default = "default_capture_oscillator")]
    pub oscillator: OscillatorId,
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
}

fn default_capture_oscillator() -> OscillatorId {
    OscillatorId::Two
}

pub trait CaptureProtocol {
    fn descriptor(&self) -> ProtocolDescriptor;
    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError>;
    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError>;
}

pub fn resolve_protocol(protocol_id: &str) -> Option<Box<dyn CaptureProtocol>> {
    match protocol_id {
        OSCILLATOR_STATIC_V1_ID => Some(Box::new(OscillatorStaticV1)),
        CHAIN_LOOPBACK_V1_ID => Some(Box::new(ChainLoopbackV1)),
        CONTROL_LAW_PITCH_V1_ID => Some(Box::new(ControlLawPitchV1)),
        CONTROL_LAW_CUTOFF_V1_ID => Some(Box::new(ControlLawCutoffV1)),
        CONTROL_LAW_RESONANCE_V1_ID => Some(Box::new(ControlLawResonanceV1)),
        OSCILLATOR_PWM_STATIC_V1_ID => Some(Box::new(OscillatorPwmStaticV1)),
        AMP_ENV_SHAPE_V1_ID => Some(Box::new(AmpEnvShapeV1)),
        FILTER_ENV_SHAPE_V1_ID => Some(Box::new(FilterEnvShapeV1)),
        LFO_RATE_LAW_V1_ID => Some(Box::new(LfoRateLawV1)),
        _ => None,
    }
}

pub fn default_config_for(
    protocol_id: &str,
    target_revision: impl Into<String>,
) -> Result<ProtocolConfig, ProtocolError> {
    let revision = target_revision.into();
    match protocol_id {
        OSCILLATOR_STATIC_V1_ID => OscillatorStaticV1::default_config(revision),
        CHAIN_LOOPBACK_V1_ID => ChainLoopbackV1::default_config(revision),
        CONTROL_LAW_PITCH_V1_ID => ControlLawPitchV1::default_config(revision),
        CONTROL_LAW_CUTOFF_V1_ID => ControlLawCutoffV1::default_config(revision),
        CONTROL_LAW_RESONANCE_V1_ID => ControlLawResonanceV1::default_config(revision),
        OSCILLATOR_PWM_STATIC_V1_ID => OscillatorPwmStaticV1::default_config(revision),
        AMP_ENV_SHAPE_V1_ID => AmpEnvShapeV1::default_config(revision),
        FILTER_ENV_SHAPE_V1_ID => FilterEnvShapeV1::default_config(revision),
        LFO_RATE_LAW_V1_ID => LfoRateLawV1::default_config(revision),
        _ => Err(ProtocolError::MissingCapability("unknown protocol")),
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

pub(crate) fn role_by_index(index: usize) -> crate::domain::ScientificRole {
    match index % 4 {
        1 => crate::domain::ScientificRole::Validation,
        3 => crate::domain::ScientificRole::Test,
        _ => crate::domain::ScientificRole::Training,
    }
}

pub(crate) fn base_config(
    target_revision: impl Into<String>,
    seed: &str,
    capture_secs: f64,
) -> Result<ProtocolConfig, ProtocolError> {
    Ok(ProtocolConfig {
        capture_order_seed: seed.to_string(),
        target_revision: target_revision.into(),
        sample_rate: SampleRateHz::try_new(96_000)?,
        midi_channel: MidiChannel::try_new(1)?,
        velocity: MidiVelocity::try_new(100)?,
        settle: DurationSecs::try_new(0.250)?,
        attack_discard: DurationSecs::try_new(0.250)?,
        stimulated_capture: DurationSecs::try_new(capture_secs)?,
        post_note: DurationSecs::try_new(0.100)?,
        silence_duration: DurationSecs::try_new(5.0)?,
        permitted_pitch_error_cents: PitchErrorCents::try_new(100.0)?,
        pulse_width: UnitInterval::try_new(0.5)?,
        oscillator: OscillatorId::Two,
    })
}
