use crate::{
    domain::{
        BipolarUnit, CaptureCase, CaseKind, CaseTags, EnvelopeSetting, MidiNote, NoteStimulus,
        ParameterSetting, ScientificRole, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config,
    },
};

pub const FILTER_ENV_SHAPE_V1_ID: &str = "filter-env-shape-v1";
pub const FILTER_ENV_SHAPE_V1_REVISION: &str = "filter-env-shape-v1";

pub const FILTER_ENV_NOTE: u8 = 60;
pub const FILTER_ENV_DECAY_STEPS: [f32; 4] = [0.25, 0.5, 0.75, 1.0];

#[derive(Clone, Debug, Default)]
pub struct FilterEnvShapeV1;

impl CaptureProtocol for FilterEnvShapeV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: FILTER_ENV_SHAPE_V1_ID.to_string(),
            revision: FILTER_ENV_SHAPE_V1_REVISION.to_string(),
        }
    }

    fn default_config(&self, target_revision: &str) -> Result<ProtocolConfig, ProtocolError> {
        let mut config = base_config(FILTER_ENV_SHAPE_V1_REVISION, target_revision)?;
        config.stimulated_capture = crate::domain::DurationSecs::try_new(6.0)?;
        Ok(config)
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.filter_envelope_control {
            return Err(ProtocolError::MissingCapability("filter envelope control"));
        }
        if !capabilities.has_resonant_filter {
            return Err(ProtocolError::MissingCapability("resonant filter"));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::new();
        cases.push(env_case(
            config,
            "baseline",
            BipolarUnit::try_new(0.0)?,
            EnvelopeSetting {
                attack: UnitInterval::try_new(0.0)?,
                decay: UnitInterval::try_new(0.5)?,
                sustain: UnitInterval::try_new(0.0)?,
                release: UnitInterval::try_new(0.25)?,
            },
        )?);
        for &decay in &FILTER_ENV_DECAY_STEPS {
            let envelope = EnvelopeSetting {
                attack: UnitInterval::try_new(0.0)?,
                decay: UnitInterval::try_new(decay)?,
                sustain: UnitInterval::try_new(0.0)?,
                release: UnitInterval::try_new(0.25)?,
            };
            let label = format!("decay-{}", (decay * 100.0).round() as u32);
            cases.push(env_case(
                config,
                &label,
                BipolarUnit::try_new(1.0)?,
                envelope,
            )?);
        }
        Ok(cases)
    }
}

fn env_case(
    config: &ProtocolConfig,
    label: &str,
    env_amount: BipolarUnit,
    envelope: EnvelopeSetting,
) -> Result<CaptureCase, ProtocolError> {
    let note = MidiNote::try_new(FILTER_ENV_NOTE)?;
    let settings = vec![
        ParameterSetting::OscillatorLevel {
            oscillator: config.capture_oscillator,
            normalized: UnitInterval::try_new(0.0)?,
        },
        ParameterSetting::FilterResonance(UnitInterval::try_new(1.0)?),
        ParameterSetting::FilterEnvelopeAmount(env_amount),
        ParameterSetting::FilterEnvelope(envelope),
    ];
    Ok(CaptureCase {
        id: format!("{FILTER_ENV_SHAPE_V1_REVISION}/{label}"),
        kind: CaseKind::Stimulated,
        settings,
        stimulus: Some(NoteStimulus {
            note,
            velocity: config.velocity,
        }),
        settle: config.settle,
        attack_discard: crate::domain::DurationSecs::try_new(0.0)?,
        capture: config.stimulated_capture,
        release_capture: crate::domain::DurationSecs::default(),
        note_off_offset: None,
        rms_floor_dbfs: None,
        peak_floor_dbfs: None,
        post_note: config.post_note,
        expected_fundamental_hz: None,
        permitted_pitch_error_cents: config.permitted_pitch_error_cents,
        role: ScientificRole::Training,
        tags: CaseTags {
            waveform: None,
            note: None,
            pulse_width: None,
            oscillator: None,
            protocol_revision: FILTER_ENV_SHAPE_V1_REVISION.to_string(),
            target_revision: config.target_revision.clone(),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, filter_env_shape_v1::FilterEnvShapeV1};

    #[test]
    fn builds_baseline_and_decay_sweep() {
        let protocol = FilterEnvShapeV1;
        let config = protocol.default_config("pro2-v1").unwrap();
        let cases = protocol.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 1 + 4);
        assert_eq!(cases[0].id, "filter-env-shape-v1/baseline");
        assert!(cases.iter().all(|case| case.stimulus.is_some()));
    }
}
