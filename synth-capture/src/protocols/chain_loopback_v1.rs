use crate::{
    domain::{CaptureCase, CaseKind, CaseTags, DurationSecs, ScientificRole},
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const CHAIN_LOOPBACK_V1_ID: &str = "chain-loopback-v1";
pub const CHAIN_LOOPBACK_V1_REVISION: &str = "chain-loopback-v1";

#[derive(Clone, Debug, Default)]
pub struct ChainLoopbackV1;

impl ChainLoopbackV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "chain-loopback-order-v1", 12.0)
    }
}

impl CaptureProtocol for ChainLoopbackV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CHAIN_LOOPBACK_V1_ID.to_string(),
            revision: CHAIN_LOOPBACK_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.supports_silence {
            return Err(ProtocolError::MissingCapability("silence capture"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let tags = || CaseTags {
            waveform: None,
            note: None,
            pulse_width: None,
            oscillator: None,
            protocol_revision: CHAIN_LOOPBACK_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
        };
        Ok(vec![
            CaptureCase {
                id: format!("{CHAIN_LOOPBACK_V1_ID}/silence"),
                kind: CaseKind::Silence,
                settings: Vec::new(),
                stimulus: None,
                settle: config.settle,
                attack_discard: DurationSecs::try_new(0.0)?,
                capture: config.silence_duration,
                post_note: DurationSecs::try_new(0.0)?,
                expected_fundamental_hz: None,
                permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                role: ScientificRole::NoiseFloor,
                tags: tags(),
                note_off_offset: None,
                rms_floor_dbfs: None,
                peak_floor_dbfs: None,
            },
            external_case(config, "impulse", 2.0, None, Some(-40.0), tags())?,
            external_case(
                config,
                "log-sweep-20hz-40khz-10s",
                12.0,
                Some(-70.0),
                None,
                tags(),
            )?,
        ])
    }
}

fn external_case(
    config: &ProtocolConfig,
    slug: &str,
    seconds: f64,
    rms_floor_dbfs: Option<f32>,
    peak_floor_dbfs: Option<f32>,
    tags: CaseTags,
) -> Result<CaptureCase, ProtocolError> {
    Ok(CaptureCase {
        id: format!("{CHAIN_LOOPBACK_V1_ID}/{slug}"),
        kind: CaseKind::Stimulated,
        settings: Vec::new(),
        stimulus: None,
        settle: config.settle,
        attack_discard: DurationSecs::try_new(0.0)?,
        capture: DurationSecs::try_new(seconds)?,
        post_note: DurationSecs::try_new(0.0)?,
        expected_fundamental_hz: None,
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: ScientificRole::Training,
        tags,
        note_off_offset: None,
        rms_floor_dbfs,
        peak_floor_dbfs,
    })
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, ChainLoopbackV1};

    #[test]
    fn builds_silence_impulse_and_sweep() {
        let config = ChainLoopbackV1::default_config("target-v1").unwrap();
        let cases = ChainLoopbackV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 3);
        assert_eq!(
            cases.iter().filter(|case| case.stimulus.is_some()).count(),
            0
        );
        assert_eq!(
            cases
                .iter()
                .filter(|case| case.rms_floor_dbfs.is_some())
                .count(),
            1
        );
        let impulse = &cases[1];
        assert_eq!(impulse.rms_floor_dbfs, None);
        assert_eq!(impulse.peak_floor_dbfs, Some(-40.0));
        assert_eq!(cases[2].peak_floor_dbfs, None);
    }
}
