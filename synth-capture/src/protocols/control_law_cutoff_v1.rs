use crate::{
    domain::{
        CaptureCase, CaseKind, CaseTags, MidiNote, NoteStimulus, ParameterSetting, UnitInterval,
    },
    protocols::{
        CaptureProtocol, ProtocolConfig, ProtocolDescriptor, ProtocolError, TargetCapabilities,
        base_config, role_by_index, sort_cases_by_seed,
    },
};

pub const CONTROL_LAW_CUTOFF_V1_ID: &str = "control-law-cutoff-v1";
pub const CONTROL_LAW_CUTOFF_V1_REVISION: &str = "control-law-cutoff-v1";

#[derive(Clone, Debug, Default)]
pub struct ControlLawCutoffV1;

impl ControlLawCutoffV1 {
    pub fn default_config(
        target_revision: impl Into<String>,
    ) -> Result<ProtocolConfig, ProtocolError> {
        base_config(target_revision, "control-law-cutoff-order-v1", 1.5)
    }
}

impl CaptureProtocol for ControlLawCutoffV1 {
    fn descriptor(&self) -> ProtocolDescriptor {
        ProtocolDescriptor {
            id: CONTROL_LAW_CUTOFF_V1_ID.to_string(),
            revision: CONTROL_LAW_CUTOFF_V1_REVISION.to_string(),
        }
    }

    fn validate_target(&self, capabilities: &TargetCapabilities) -> Result<(), ProtocolError> {
        if !capabilities.filter_control {
            return Err(ProtocolError::MissingCapability(
                "filter cutoff and resonance",
            ));
        }
        Ok(())
    }

    fn build_cases(&self, config: &ProtocolConfig) -> Result<Vec<CaptureCase>, ProtocolError> {
        let mut cases = Vec::with_capacity(65);
        for (index, raw) in (0u16..=128).step_by(2).enumerate() {
            let normalized = UnitInterval::try_new(f32::from(raw) / 128.0)?;
            cases.push(CaptureCase {
                id: format!("{CONTROL_LAW_CUTOFF_V1_ID}/raw-{raw:03}"),
                kind: CaseKind::Stimulated,
                settings: vec![
                    ParameterSetting::NoiseLevel(UnitInterval::try_new(0.5)?),
                    ParameterSetting::FilterCutoffNormalized(normalized),
                    ParameterSetting::FilterResonance(UnitInterval::try_new(0.85)?),
                ],
                stimulus: Some(NoteStimulus {
                    note: MidiNote::try_new(60)?,
                    velocity: config.velocity,
                }),
                settle: config.settle,
                attack_discard: config.attack_discard,
                capture: config.stimulated_capture,
                post_note: config.post_note,
                expected_fundamental_hz: None,
                permitted_pitch_error_cents: config.permitted_pitch_error_cents,
                role: role_by_index(index),
                tags: control_tags(config),
                note_off_offset: None,
                rms_floor_dbfs: Some(-70.0),
                peak_floor_dbfs: None,
            });
        }
        sort_cases_by_seed(&config.capture_order_seed, &mut cases);
        Ok(cases)
    }
}

fn control_tags(config: &ProtocolConfig) -> CaseTags {
    CaseTags {
        waveform: None,
        note: Some(MidiNote::try_new(60).expect("60 is valid")),
        pulse_width: None,
        oscillator: None,
        protocol_revision: CONTROL_LAW_CUTOFF_V1_REVISION.to_string(),
        target_revision: config.target_revision.clone(),
    }
}

#[cfg(test)]
mod tests {
    use crate::protocols::{CaptureProtocol, ControlLawCutoffV1};

    #[test]
    fn builds_dense_endpoint_inclusive_grid() {
        let config = ControlLawCutoffV1::default_config("target-v1").unwrap();
        let cases = ControlLawCutoffV1.build_cases(&config).unwrap();
        assert_eq!(cases.len(), 65);
        assert!(cases.iter().any(|case| case.id.ends_with("raw-000")));
        assert!(cases.iter().any(|case| case.id.ends_with("raw-128")));
    }
}
